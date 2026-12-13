use crate::{
    server::{pair_verification_code, Internal, PairOffer, PendingSession, PAIR_APPROVAL_TIMEOUT},
    NetError, PairedPhone,
};
use serde::{de::DeserializeOwned, Serialize};
use std::{net::SocketAddr, sync::Arc, time::Duration};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    net::TcpStream,
    sync::{mpsc, oneshot},
};
use wrenaudio_protocol::{
    compute_pair_transcript, decode_handshake_frame, encode_handshake_frame, AuthFinish, AuthInit,
    ControlCipher, ControlMessage, HandshakeFrameKind as Kind, IdentityKeypair, PairConfirm,
    PairInit, PairingHandshake, ProtocolError, SessionHandshake,
};

const MAX_FRAME: usize = 16_384;
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(12);

async fn read_frame<R: AsyncRead + Unpin, const N: usize>(
    reader: &mut R,
    len_offset: usize,
) -> Result<Vec<u8>, NetError> {
    let mut header = [0; N];
    reader.read_exact(&mut header).await?;
    let size = u32::from_be_bytes(header[len_offset..][..4].try_into().unwrap()) as usize;
    if size > MAX_FRAME {
        return Err(ProtocolError::InvalidPacket.into());
    }
    let mut frame = Vec::with_capacity(N + size);
    frame.extend_from_slice(&header);
    frame.resize(N + size, 0);
    reader.read_exact(&mut frame[N..]).await?;
    Ok(frame)
}

async fn send<W: AsyncWrite + Unpin, T: Serialize>(
    stream: &mut W,
    kind: Kind,
    payload: &T,
) -> Result<(), NetError> {
    let payload = serde_json::to_vec(payload)?;
    let frame = encode_handshake_frame(kind, &payload)?;
    stream.write_all(&frame).await?;
    Ok(())
}

async fn read<T: DeserializeOwned>(stream: &mut TcpStream, expected: Kind) -> Result<T, NetError> {
    let frame = read_frame::<_, 8>(stream, 4).await?;
    let (kind, body) = decode_handshake_frame(&frame)?;
    if kind != expected {
        return Err(ProtocolError::InvalidPacket.into());
    }
    Ok(serde_json::from_slice(body)?)
}

async fn query<T>(
    bus: &mpsc::Sender<Internal>,
    make: impl FnOnce(oneshot::Sender<T>) -> Internal,
) -> Result<T, NetError> {
    let (answer, response) = oneshot::channel();
    bus.send(make(answer)).await.map_err(|_| NetError::Closed)?;
    response.await.map_err(|_| NetError::Closed)
}

fn sanitize_peer_name(raw: &str) -> String {
    let clean: String = raw
        .chars()
        .filter(|&c| {
            !c.is_control()
                && !matches!(
                    c,
                    '\u{061C}'
                        | '\u{200E}'
                        | '\u{200F}'
                        | '\u{2028}'
                        | '\u{2029}'
                        | '\u{202A}'..='\u{202E}'
                        | '\u{2066}'..='\u{2069}'
                        | '\u{FEFF}'
                )
        })
        .collect();
    let trimmed = clean.trim();
    if trimmed.is_empty() {
        "Phone".into()
    } else {
        trimmed.chars().take(64).collect()
    }
}

async fn pair(
    stream: &mut TcpStream,
    body: &[u8],
    identity: &IdentityKeypair,
    bus: &mpsc::Sender<Internal>,
    deadline: tokio::time::Instant,
) -> Result<(), NetError> {
    let (nonce, phone, verification_code, result) = tokio::time::timeout_at(deadline, async {
        let init: PairInit = serde_json::from_slice(body)?;
        let Some(PairOffer { nonce, pin, name }) = query(bus, Internal::PairOffer).await? else {
            send(
                stream,
                Kind::Error,
                &serde_json::json!({ "error": "PairingUnavailable" }),
            )
            .await?;
            return Err(NetError::PairingUnavailable);
        };
        let (state, response) = PairingHandshake::pc_respond(identity, name, &pin, &init)?;
        send(stream, Kind::PairResp, &response).await?;
        let confirm: PairConfirm = read(stream, Kind::PairConfirm).await?;
        let (phone_key, result) = state.finish(&confirm)?;
        let transcript = compute_pair_transcript(
            &init.phone_ed25519_pk,
            &identity.public_key(),
            &init.phone_x25519_eph,
            &response.pc_x25519_eph,
            &init.phone_nonce_16b,
            &response.pc_nonce_16b,
        );
        let verification_code = pair_verification_code(&transcript);
        let phone = PairedPhone::from_key(phone_key, sanitize_peer_name(&init.phone_name));
        Ok::<_, NetError>((nonce, phone, verification_code, result))
    })
    .await
    .map_err(|_| NetError::Timeout)??;

    let (reply, mut response) = oneshot::channel();
    bus.send(Internal::CommitPair {
        nonce,
        phone,
        verification_code,
        reply,
    })
    .await
    .map_err(|_| NetError::Closed)?;

    let mut peek = [0_u8; 1];
    let approved = tokio::time::timeout(PAIR_APPROVAL_TIMEOUT, async {
        tokio::select! {
            decision = &mut response => match decision {
                Ok(outcome) => outcome,
                Err(_) => Err(NetError::PairingUnavailable),
            },
            _ = stream.read(&mut peek) => Err(NetError::Closed),
        }
    })
    .await;

    match approved {
        Ok(Ok(())) => {
            tokio::time::timeout(HANDSHAKE_TIMEOUT, send(stream, Kind::PairResult, &result))
                .await
                .map_err(|_| NetError::Timeout)?
        }
        Ok(Err(NetError::Closed)) => Err(NetError::Closed),
        Ok(Err(error)) => {
            let _ = tokio::time::timeout(
                Duration::from_secs(2),
                send(
                    stream,
                    Kind::Error,
                    &serde_json::json!({ "error": "PairingRejected" }),
                ),
            )
            .await;
            Err(error)
        }
        Err(_) => {
            let _ = tokio::time::timeout(
                Duration::from_secs(2),
                send(
                    stream,
                    Kind::Error,
                    &serde_json::json!({ "error": "PairingTimeout" }),
                ),
            )
            .await;
            Err(NetError::Timeout)
        }
    }
}

pub(crate) async fn serve(
    mut stream: TcpStream,
    remote: SocketAddr,
    identity: Arc<IdentityKeypair>,
    udp_port: u16,
    bus: mpsc::Sender<Internal>,
) {
    let deadline = tokio::time::Instant::now() + HANDSHAKE_TIMEOUT;
    let initial = tokio::time::timeout_at(deadline, async {
        // Without a direct socket2 dependency, idle liveness is checked by the
        // actor's 45-second Ping; authenticated reconnects replace stale sockets.
        stream.set_nodelay(true)?;
        let frame = read_frame::<_, 8>(&mut stream, 4).await?;
        Ok::<_, NetError>(frame)
    })
    .await;
    let result = match initial {
        Err(_) => Err(NetError::Timeout),
        Ok(Err(error)) => Err(error),
        Ok(Ok(frame)) => match decode_handshake_frame(&frame) {
            Err(error) => Err(error.into()),
            Ok((Kind::PairInit, body)) => pair(&mut stream, body, &identity, &bus, deadline).await,
            Ok((Kind::AuthInit, body)) => tokio::time::timeout_at(deadline, async {
                let init: AuthInit = serde_json::from_slice(body)?;
                let allowed =
                    query(&bus, |reply| Internal::Lookup(init.phone_ed25519_pk, reply)).await?;
                if !allowed {
                    send(
                        &mut stream,
                        Kind::Error,
                        &serde_json::json!({ "error": "Unpaired" }),
                    )
                    .await?;
                    return Err(ProtocolError::UnpairedDevice.into());
                }
                let (state, response) =
                    SessionHandshake::pc_respond(&identity, &init, |_| allowed, udp_port)?;
                send(&mut stream, Kind::AuthResp, &response).await?;
                let finish: AuthFinish = read(&mut stream, Kind::AuthFinish).await?;
                let keys = state.finish(&finish)?;
                bus.send(Internal::Connected(Box::new(PendingSession {
                    stream,
                    remote,
                    phone_key: init.phone_ed25519_pk,
                    token: response.session_token_u64 as u32,
                    keys,
                })))
                .await
                .map_err(|_| NetError::Closed)
            })
            .await
            .unwrap_or(Err(NetError::Timeout)),
            Ok(_) => Err(ProtocolError::InvalidPacket.into()),
        },
    };
    match result {
        Ok(()) => {}
        Err(NetError::Timeout) => tracing::debug!(%remote, "handshake timed out"),
        Err(error) => tracing::debug!(%error, %remote, "handshake ended"),
    }
}

pub(crate) async fn read_control<R: AsyncRead + Unpin>(
    stream: &mut R,
    cipher: &mut ControlCipher,
) -> Result<ControlMessage, NetError> {
    let frame = read_frame::<_, 12>(stream, 8).await?;
    Ok(serde_json::from_slice(&cipher.decrypt(&frame)?)?)
}

pub(crate) async fn write_control<W: AsyncWrite + Unpin>(
    stream: &mut W,
    cipher: &mut ControlCipher,
    message: &ControlMessage,
) -> Result<(), NetError> {
    let frame = cipher.encrypt(&serde_json::to_vec(message)?)?;
    tokio::time::timeout(Duration::from_secs(2), stream.write_all(&frame))
        .await
        .map_err(|_| NetError::Timeout)??;
    Ok(())
}
