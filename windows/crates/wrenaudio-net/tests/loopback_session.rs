use serde::{de::DeserializeOwned, Serialize};
use std::{
    net::{IpAddr, Ipv4Addr},
    sync::Arc,
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpStream, UdpSocket},
    sync::watch,
    time::timeout,
};
use wrenaudio_audio::{
    create_codec, ActivityMonitorConfig, ActivityMonitorHandle, AudioBackend, AudioEndpointInfo,
    AudioError, EndpointFlow, InMemoryMockBackend, MicProcessor, MicSink, SpeakerSource,
    StreamActivityEvent,
};
use wrenaudio_net::{
    pair_verification_code, AppCommand, AppConfig, ConnectionStatus, OverrideMode, RuntimeSnapshot,
    WrenServer,
};
use wrenaudio_protocol::{
    compute_pair_transcript, decode_handshake_frame, encode_handshake_frame, open_audio_packet,
    seal_audio_packet, AudioPacketHeader, AuthResp, CodecPreset, ControlCipher, ControlMessage,
    HandshakeFrameKind as Kind, IdentityKeypair, PairResp, PairResult, PairingHandshake,
    PairingUri, ReplayWindow, SessionHandshake,
};

const WAIT: Duration = Duration::from_secs(4);

async fn send<T: Serialize>(tcp: &mut TcpStream, kind: Kind, message: &T) {
    let payload = serde_json::to_vec(message).unwrap();
    tcp.write_all(&encode_handshake_frame(kind, &payload).unwrap())
        .await
        .unwrap();
}

async fn frame<const N: usize>(tcp: &mut TcpStream) -> Vec<u8> {
    timeout(WAIT, async {
        let mut prefix = [0; N];
        tcp.read_exact(&mut prefix).await.unwrap();
        let len = u32::from_be_bytes(prefix[N - 4..].try_into().unwrap()) as usize;
        assert!(len <= 16_384);
        let mut out = prefix.to_vec();
        out.resize(N + len, 0);
        tcp.read_exact(&mut out[N..]).await.unwrap();
        out
    })
    .await
    .unwrap()
}

async fn read<T: DeserializeOwned>(tcp: &mut TcpStream, expected: Kind) -> T {
    let bytes = frame::<8>(tcp).await;
    let (kind, payload) = decode_handshake_frame(&bytes).unwrap();
    assert_eq!(kind, expected);
    serde_json::from_slice(payload).unwrap()
}

async fn read_stream_control(tcp: &mut TcpStream, cipher: &mut ControlCipher) -> ControlMessage {
    loop {
        let encrypted = frame::<12>(tcp).await;
        let message = serde_json::from_slice(&cipher.decrypt(&encrypted).unwrap()).unwrap();
        if !matches!(message, ControlMessage::SetSpeakerVolume { .. }) {
            return message;
        }
    }
}

async fn write_control(tcp: &mut TcpStream, cipher: &mut ControlCipher, message: ControlMessage) {
    let plain = serde_json::to_vec(&message).unwrap();
    tcp.write_all(&cipher.encrypt(&plain).unwrap())
        .await
        .unwrap();
}

async fn wait_until(
    state: &mut watch::Receiver<RuntimeSnapshot>,
    matches: impl Fn(&RuntimeSnapshot) -> bool,
) {
    timeout(WAIT, state.wait_for(matches))
        .await
        .unwrap()
        .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pairing_auth_and_on_demand_mic() {
    let config = AppConfig {
        tcp_port: 0,
        udp_port: 0,
        codec_preset: CodecPreset::RawPcm5ms,
        mic_render_endpoint_id: Some("mock-render".into()),
        noise_suppression: false,
        ..AppConfig::default()
    };
    let pc = IdentityKeypair::generate();
    let pc_pk = pc.public_key();
    let phone = IdentityKeypair::generate();
    let backend = Arc::new(InMemoryMockBackend::default());
    let mic = backend.microphone_frames();
    let server = WrenServer::bind(
        IpAddr::V4(Ipv4Addr::LOCALHOST),
        config,
        pc,
        Arc::clone(&backend) as Arc<_>,
    )
    .await
    .unwrap();
    let commands = server.commands();
    let mut state = server.state();

    let mut unpaired = TcpStream::connect(server.tcp_addr()).await.unwrap();
    let (_, init) = SessionHandshake::phone_start(&phone, pc_pk);
    send(&mut unpaired, Kind::AuthInit, &init).await;
    let reject: serde_json::Value = read(&mut unpaired, Kind::Error).await;
    assert_eq!(reject["error"], "Unpaired");
    drop(unpaired);

    commands.send(AppCommand::StartPairing).await.unwrap();
    wait_until(&mut state, |s| s.pairing.is_some()).await;
    let uri: PairingUri = state
        .borrow()
        .pairing
        .as_ref()
        .unwrap()
        .uri
        .parse()
        .unwrap();
    assert_eq!(uri.pk, pc_pk);

    // First pairing attempt is cancelled on PC -> must NOT trust the phone.
    let mut cancelled_pairing = TcpStream::connect(server.tcp_addr()).await.unwrap();
    let (client, init) =
        PairingHandshake::phone_start(&phone, "Loopback phone".into(), &uri.pin, Some(uri.pk))
            .unwrap();
    send(&mut cancelled_pairing, Kind::PairInit, &init).await;
    let response: PairResp = read(&mut cancelled_pairing, Kind::PairResp).await;
    let (_, confirmation) = client.confirm(&response).unwrap();
    let expected_code = pair_verification_code(&compute_pair_transcript(
        &init.phone_ed25519_pk,
        &response.pc_ed25519_pk,
        &init.phone_x25519_eph,
        &response.pc_x25519_eph,
        &init.phone_nonce_16b,
        &response.pc_nonce_16b,
    ));
    send(&mut cancelled_pairing, Kind::PairConfirm, &confirmation).await;
    wait_until(&mut state, |s| {
        s.pairing
            .as_ref()
            .and_then(|p| p.verification_code.as_deref())
            == Some(expected_code.as_str())
    })
    .await;
    // Must not silently trust before local approval.
    assert!(state.borrow().config.paired_phones.is_empty());
    commands.send(AppCommand::CancelPairing).await.unwrap();
    let cancel_err: serde_json::Value = read(&mut cancelled_pairing, Kind::Error).await;
    assert_eq!(cancel_err["error"], "PairingRejected");
    wait_until(&mut state, |s| s.pairing.is_none()).await;
    assert!(state.borrow().config.paired_phones.is_empty());
    drop(cancelled_pairing);

    // Peer disconnects while pending approval -> pending clears and no trust is persisted.
    commands.send(AppCommand::StartPairing).await.unwrap();
    wait_until(&mut state, |s| s.pairing.is_some()).await;
    let uri: PairingUri = state
        .borrow()
        .pairing
        .as_ref()
        .unwrap()
        .uri
        .parse()
        .unwrap();
    let mut dropped_pairing = TcpStream::connect(server.tcp_addr()).await.unwrap();
    let (client, init) = PairingHandshake::phone_start(
        &phone,
        "Phone\r\n\u{202E}evil".into(),
        &uri.pin,
        Some(uri.pk),
    )
    .unwrap();
    send(&mut dropped_pairing, Kind::PairInit, &init).await;
    let response: PairResp = read(&mut dropped_pairing, Kind::PairResp).await;
    let (_, confirmation) = client.confirm(&response).unwrap();
    let dropped_code = pair_verification_code(&compute_pair_transcript(
        &init.phone_ed25519_pk,
        &response.pc_ed25519_pk,
        &init.phone_x25519_eph,
        &response.pc_x25519_eph,
        &init.phone_nonce_16b,
        &response.pc_nonce_16b,
    ));
    send(&mut dropped_pairing, Kind::PairConfirm, &confirmation).await;
    wait_until(&mut state, |s| {
        s.pairing
            .as_ref()
            .and_then(|p| p.verification_code.as_deref())
            == Some(dropped_code.as_str())
    })
    .await;
    drop(dropped_pairing);
    wait_until(&mut state, |s| {
        s.pairing
            .as_ref()
            .is_some_and(|p| p.verification_code.is_none())
    })
    .await;
    commands
        .send(AppCommand::ApprovePair(dropped_code))
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(60)).await;
    assert!(state.borrow().config.paired_phones.is_empty());

    // Final pairing attempt: mismatched approval ignored, exact code approves and sanitizes peer name.
    let mut pairing = TcpStream::connect(server.tcp_addr()).await.unwrap();
    let (client, init) = PairingHandshake::phone_start(
        &phone,
        "Loopback\n\u{202E} phone".into(),
        &uri.pin,
        Some(uri.pk),
    )
    .unwrap();
    send(&mut pairing, Kind::PairInit, &init).await;
    let response: PairResp = read(&mut pairing, Kind::PairResp).await;
    let (pending, confirmation) = client.confirm(&response).unwrap();
    let expected_code = pair_verification_code(&compute_pair_transcript(
        &init.phone_ed25519_pk,
        &response.pc_ed25519_pk,
        &init.phone_x25519_eph,
        &response.pc_x25519_eph,
        &init.phone_nonce_16b,
        &response.pc_nonce_16b,
    ));
    send(&mut pairing, Kind::PairConfirm, &confirmation).await;
    wait_until(&mut state, |s| {
        s.pairing
            .as_ref()
            .and_then(|p| p.verification_code.as_deref())
            == Some(expected_code.as_str())
    })
    .await;
    assert!(state.borrow().config.paired_phones.is_empty());
    // Guaranteed-different code is ignored and leaves pending approval active.
    let wrong_code = if expected_code == "0000 0000 0000" {
        "FFFF FFFF FFFF"
    } else {
        "0000 0000 0000"
    };
    commands
        .send(AppCommand::ApprovePair(wrong_code.into()))
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(80)).await;
    assert!(state.borrow().config.paired_phones.is_empty());
    assert_eq!(
        state
            .borrow()
            .pairing
            .as_ref()
            .and_then(|p| p.verification_code.as_deref()),
        Some(expected_code.as_str())
    );
    // Exact code approves and completes pairing.
    commands
        .send(AppCommand::ApprovePair(expected_code))
        .await
        .unwrap();
    let result: PairResult = read(&mut pairing, Kind::PairResult).await;
    assert_eq!(pending.finish(&result).unwrap(), pc_pk);
    wait_until(&mut state, |s| {
        s.pairing.is_none() && s.config.paired_phones.len() == 1
    })
    .await;
    assert_eq!(
        state.borrow().config.paired_phones[0].name,
        "Loopback phone"
    );
    drop(pairing);

    let mut tcp = TcpStream::connect(server.tcp_addr()).await.unwrap();
    let (client, init) = SessionHandshake::phone_start(&phone, pc_pk);
    send(&mut tcp, Kind::AuthInit, &init).await;
    let response: AuthResp = read(&mut tcp, Kind::AuthResp).await;
    let (keys, finish) = client.finish(&response).unwrap();
    send(&mut tcp, Kind::AuthFinish, &finish).await;
    wait_until(&mut state, |s| {
        matches!(s.connection, ConnectionStatus::Connected { .. })
    })
    .await;
    assert!(!state.borrow().mic_active);

    commands
        .send(AppCommand::SetMicOverride(OverrideMode::ForceOn))
        .await
        .unwrap();
    let mut cipher = ControlCipher::new(&keys.k_ctrl_c2s, &keys.k_ctrl_s2c);
    let stream_id = match read_stream_control(&mut tcp, &mut cipher).await {
        ControlMessage::StartMic {
            stream_id, codec, ..
        } => {
            assert_eq!(codec, CodecPreset::RawPcm5ms);
            stream_id
        }
        other => panic!("unexpected control message: {other:?}"),
    };
    wait_until(&mut state, |s| s.mic_active).await;
    let udp = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let pcm = vec![10_000_i16; 240];
    let mut expected_mic = pcm.clone();
    let mut processor = MicProcessor::new(0.0, -55.0, false);
    let payload: Vec<_> = pcm.iter().flat_map(|v| v.to_le_bytes()).collect();
    let mic_bind = AudioPacketHeader {
        flags: AudioPacketHeader::RAW_PCM | AudioPacketHeader::BIND,
        stream_id,
        seq: 0,
        timestamp_samples: 0,
        session_token_low32: response.session_token_u64 as u32,
    };
    let bind_packet = seal_audio_packet(&keys.k_udp_mic, mic_bind, &[]).unwrap();
    udp.send_to(&bind_packet, server.udp_addr()).await.unwrap();
    for seq in 0..8 {
        let header = AudioPacketHeader {
            flags: AudioPacketHeader::RAW_PCM,
            stream_id,
            seq: seq + 1,
            timestamp_samples: seq * 240,
            session_token_low32: response.session_token_u64 as u32,
        };
        let packet = seal_audio_packet(&keys.k_udp_mic, header, &payload).unwrap();
        udp.send_to(&packet, server.udp_addr()).await.unwrap();
    }
    tokio::task::spawn_blocking(move || {
        for _ in 0..8 {
            processor.process(&mut expected_mic);
            assert_eq!(mic.recv_timeout(WAIT).unwrap(), expected_mic);
            expected_mic.copy_from_slice(&pcm);
        }
    })
    .await
    .unwrap();

    commands
        .send(AppCommand::SetMicOverride(OverrideMode::Muted))
        .await
        .unwrap();
    assert_eq!(
        read_stream_control(&mut tcp, &mut cipher).await,
        ControlMessage::StopMic { stream_id }
    );
    wait_until(&mut state, |s| {
        !s.mic_active && s.config.mic_override == OverrideMode::Muted
    })
    .await;

    write_control(
        &mut tcp,
        &mut cipher,
        ControlMessage::PhoneState {
            mic_active: false,
            speaker_active: false,
            privacy_muted: false,
            battery_pct: 75,
            charging: false,
            route: "Speaker".into(),
            audio_quality_control: true,
        },
    )
    .await;
    assert_eq!(
        read_stream_control(&mut tcp, &mut cipher).await,
        ControlMessage::AudioQuality {
            codec: CodecPreset::RawPcm5ms
        }
    );

    // Verify Speaker-only UDP_BIND (with SPEAKER flag set, matching Android StandbyService) delivers downlink audio.
    let speaker_udp = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    commands
        .send(AppCommand::SetSpeakerOverride(OverrideMode::ForceOn))
        .await
        .unwrap();
    let spk_id = match read_stream_control(&mut tcp, &mut cipher).await {
        ControlMessage::StartSpeaker {
            stream_id, codec, ..
        } => {
            assert_eq!(codec, CodecPreset::RawPcm5ms);
            stream_id
        }
        other => panic!("unexpected control message: {other:?}"),
    };
    wait_until(&mut state, |s| s.speaker_active).await;
    let bind_header = AudioPacketHeader {
        flags: AudioPacketHeader::SPEAKER | AudioPacketHeader::RAW_PCM | AudioPacketHeader::BIND,
        stream_id: spk_id,
        seq: 0,
        timestamp_samples: 0,
        session_token_low32: response.session_token_u64 as u32,
    };
    let bind_packet = seal_audio_packet(&keys.k_udp_mic, bind_header, &[]).unwrap();
    speaker_udp
        .send_to(&bind_packet, server.udp_addr())
        .await
        .unwrap();
    let stereo_pcm = vec![4242_i16; 480];
    let mut rx_buf = [0_u8; 2048];
    let mut capture = tokio::time::interval(Duration::from_millis(5));
    let (count, _) = timeout(WAIT, async {
        loop {
            tokio::select! {
                packet = speaker_udp.recv_from(&mut rx_buf) => break packet,
                _ = capture.tick() => backend.queue_speaker_frame(stereo_pcm.clone()).unwrap(),
            }
        }
    })
    .await
    .unwrap()
    .unwrap();
    let mut spk_replay = ReplayWindow::new();
    let (hdr, raw) = open_audio_packet(&keys.k_udp_spk, &mut spk_replay, &rx_buf[..count]).unwrap();
    assert_eq!(hdr.stream_id, spk_id);
    assert_ne!(hdr.flags & AudioPacketHeader::SPEAKER, 0);
    let expected: Vec<u8> = stereo_pcm.iter().flat_map(|v| v.to_le_bytes()).collect();
    assert_eq!(raw, expected);

    let codec = CodecPreset::Opus10ms;
    write_control(
        &mut tcp,
        &mut cipher,
        ControlMessage::SetAudioQuality { codec },
    )
    .await;
    assert_eq!(
        read_stream_control(&mut tcp, &mut cipher).await,
        ControlMessage::StopSpeaker { stream_id: spk_id }
    );
    assert_eq!(
        read_stream_control(&mut tcp, &mut cipher).await,
        ControlMessage::AudioQuality { codec }
    );
    let next_spk_id = match read_stream_control(&mut tcp, &mut cipher).await {
        ControlMessage::StartSpeaker {
            stream_id,
            codec: new_codec,
            ..
        } => {
            assert_eq!(new_codec, codec);
            assert_ne!(stream_id, spk_id);
            stream_id
        }
        other => panic!("unexpected control message: {other:?}"),
    };
    wait_until(&mut state, |s| {
        s.speaker_active && s.config.codec_preset == codec
    })
    .await;

    commands
        .send(AppCommand::SetSpeakerOverride(OverrideMode::Muted))
        .await
        .unwrap();
    assert_eq!(
        read_stream_control(&mut tcp, &mut cipher).await,
        ControlMessage::StopSpeaker {
            stream_id: next_spk_id
        }
    );
    wait_until(&mut state, |s| {
        !s.speaker_active && s.config.speaker_override == OverrideMode::Muted
    })
    .await;
    let mut next = state.borrow().config.clone();
    next.codec_preset = CodecPreset::Opus5ms;
    commands
        .send(AppCommand::ApplyConfig(Box::new(next)))
        .await
        .unwrap();
    assert_eq!(
        read_stream_control(&mut tcp, &mut cipher).await,
        ControlMessage::AudioQuality {
            codec: CodecPreset::Opus5ms
        }
    );
    server.shutdown().await;
}

struct DuplexMockBackend(InMemoryMockBackend);

impl AudioBackend for DuplexMockBackend {
    fn list_endpoints(&self) -> Result<Vec<AudioEndpointInfo>, AudioError> {
        let mut endpoints = self.0.list_endpoints()?;
        endpoints.push(AudioEndpointInfo {
            id: "mock-speaker-render".into(),
            name: "mock-speaker-render".into(),
            flow: EndpointFlow::Render,
            sample_rate: 48_000,
            channels: 2,
            is_virtual_hint: false,
            is_default: true,
        });
        Ok(endpoints)
    }

    fn open_mic_sink(&self, endpoint_id: &str) -> Result<Box<dyn MicSink>, AudioError> {
        self.0.open_mic_sink(endpoint_id)
    }

    fn open_speaker_source(&self, endpoint_id: &str) -> Result<Box<dyn SpeakerSource>, AudioError> {
        let mapped = if endpoint_id == "mock-speaker-render" {
            "mock-render"
        } else {
            endpoint_id
        };
        self.0.open_speaker_source(mapped)
    }

    fn start_activity_monitor(
        &self,
        config: ActivityMonitorConfig,
        events: crossbeam_channel::Sender<StreamActivityEvent>,
    ) -> Result<ActivityMonitorHandle, AudioError> {
        self.0.start_activity_monitor(config, events)
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn duplex_speaker_bind_gate_and_stale_peer_reset_on_codec_switch() {
    let config = AppConfig {
        tcp_port: 0,
        udp_port: 0,
        codec_preset: CodecPreset::RawPcm5ms,
        mic_render_endpoint_id: Some("mock-render".into()),
        speaker_render_endpoint_id: Some("mock-speaker-render".into()),
        speaker_capture_endpoint_id: Some("mock-speaker-render".into()),
        noise_suppression: false,
        ..AppConfig::default()
    };
    let pc = IdentityKeypair::generate();
    let pc_pk = pc.public_key();
    let phone = IdentityKeypair::generate();
    let backend = Arc::new(DuplexMockBackend(InMemoryMockBackend::default()));
    let mic_rx = backend.0.microphone_frames();
    let server = WrenServer::bind(
        IpAddr::V4(Ipv4Addr::LOCALHOST),
        config,
        pc,
        Arc::clone(&backend) as Arc<_>,
    )
    .await
    .unwrap();
    let commands = server.commands();
    let mut state = server.state();

    // Pair and authenticate.
    commands.send(AppCommand::StartPairing).await.unwrap();
    wait_until(&mut state, |s| s.pairing.is_some()).await;
    let uri: PairingUri = state
        .borrow()
        .pairing
        .as_ref()
        .unwrap()
        .uri
        .parse()
        .unwrap();
    let mut pairing = TcpStream::connect(server.tcp_addr()).await.unwrap();
    let (client, init) =
        PairingHandshake::phone_start(&phone, "Duplex phone".into(), &uri.pin, Some(uri.pk))
            .unwrap();
    send(&mut pairing, Kind::PairInit, &init).await;
    let response: PairResp = read(&mut pairing, Kind::PairResp).await;
    let (pending, confirmation) = client.confirm(&response).unwrap();
    let code = pair_verification_code(&compute_pair_transcript(
        &init.phone_ed25519_pk,
        &response.pc_ed25519_pk,
        &init.phone_x25519_eph,
        &response.pc_x25519_eph,
        &init.phone_nonce_16b,
        &response.pc_nonce_16b,
    ));
    send(&mut pairing, Kind::PairConfirm, &confirmation).await;
    wait_until(&mut state, |s| {
        s.pairing
            .as_ref()
            .and_then(|p| p.verification_code.as_deref())
            == Some(code.as_str())
    })
    .await;
    commands.send(AppCommand::ApprovePair(code)).await.unwrap();
    let result: PairResult = read(&mut pairing, Kind::PairResult).await;
    assert_eq!(pending.finish(&result).unwrap(), pc_pk);
    wait_until(&mut state, |s| s.config.paired_phones.len() == 1).await;
    drop(pairing);

    let mut tcp = TcpStream::connect(server.tcp_addr()).await.unwrap();
    let (client, init) = SessionHandshake::phone_start(&phone, pc_pk);
    send(&mut tcp, Kind::AuthInit, &init).await;
    let response: AuthResp = read(&mut tcp, Kind::AuthResp).await;
    let token = response.session_token_u64 as u32;
    let (keys, finish) = client.finish(&response).unwrap();
    send(&mut tcp, Kind::AuthFinish, &finish).await;
    wait_until(&mut state, |s| {
        matches!(s.connection, ConnectionStatus::Connected { .. })
    })
    .await;
    let mut cipher = ControlCipher::new(&keys.k_ctrl_c2s, &keys.k_ctrl_s2c);

    // 1. Start mic and bind peer on udp1.
    commands
        .send(AppCommand::SetMicOverride(OverrideMode::ForceOn))
        .await
        .unwrap();
    let mic_id = match read_stream_control(&mut tcp, &mut cipher).await {
        ControlMessage::StartMic { stream_id, .. } => stream_id,
        other => panic!("unexpected control message: {other:?}"),
    };
    let udp1 = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let mic_bind = seal_audio_packet(
        &keys.k_udp_mic,
        AudioPacketHeader {
            flags: AudioPacketHeader::RAW_PCM | AudioPacketHeader::BIND,
            stream_id: mic_id,
            seq: 0,
            timestamp_samples: 0,
            session_token_low32: token,
        },
        &[],
    )
    .unwrap();
    udp1.send_to(&mic_bind, server.udp_addr()).await.unwrap();
    tokio::time::sleep(Duration::from_millis(20)).await;

    // 2. Add speaker while mic is already bound on udp1. Queue >40 ms without SPEAKER|BIND.
    commands
        .send(AppCommand::SetSpeakerOverride(OverrideMode::ForceOn))
        .await
        .unwrap();
    let spk_id = match read_stream_control(&mut tcp, &mut cipher).await {
        ControlMessage::StartSpeaker { stream_id, .. } => stream_id,
        other => panic!("unexpected control message: {other:?}"),
    };
    wait_until(&mut state, |s| s.mic_active && s.speaker_active).await;
    for i in 1..=12_i16 {
        backend.0.queue_speaker_frame(vec![i; 480]).unwrap();
    }
    let mut rx_buf = [0_u8; 2048];
    assert!(
        timeout(Duration::from_millis(60), udp1.recv_from(&mut rx_buf))
            .await
            .is_err(),
        "speaker must not transmit before its own authenticated SPEAKER|BIND"
    );

    // 3. Send SPEAKER|BIND on udp1: first received speaker packet must start at seq 0.
    let spk_bind = seal_audio_packet(
        &keys.k_udp_mic,
        AudioPacketHeader {
            flags: AudioPacketHeader::SPEAKER
                | AudioPacketHeader::RAW_PCM
                | AudioPacketHeader::BIND,
            stream_id: spk_id,
            seq: 0,
            timestamp_samples: 0,
            session_token_low32: token,
        },
        &[],
    )
    .unwrap();
    udp1.send_to(&spk_bind, server.udp_addr()).await.unwrap();
    let (count, _) = timeout(WAIT, async {
        let mut capture = tokio::time::interval(Duration::from_millis(5));
        loop {
            tokio::select! {
                packet = udp1.recv_from(&mut rx_buf) => break packet,
                _ = capture.tick() => {
                    let _ = backend.0.queue_speaker_frame(vec![99_i16; 480]);
                }
            }
        }
    })
    .await
    .unwrap()
    .unwrap();
    let mut spk_replay = ReplayWindow::new();
    let (hdr, _) = open_audio_packet(&keys.k_udp_spk, &mut spk_replay, &rx_buf[..count]).unwrap();
    assert_eq!(hdr.stream_id, spk_id);
    assert_eq!(hdr.seq, 0);

    // 4. Switch codec (StopMic + StopSpeaker -> StartMic + StartSpeaker on retained UdpPlane).
    // Stale udp1 peer must reset so a brand-new UDP port udp2 works on its first non-BIND mic frame.
    let mut next_cfg = state.borrow().config.clone();
    next_cfg.codec_preset = CodecPreset::Opus5ms;
    commands
        .send(AppCommand::ApplyConfig(Box::new(next_cfg)))
        .await
        .unwrap();
    assert_eq!(
        read_stream_control(&mut tcp, &mut cipher).await,
        ControlMessage::StopMic { stream_id: mic_id }
    );
    assert_eq!(
        read_stream_control(&mut tcp, &mut cipher).await,
        ControlMessage::StopSpeaker { stream_id: spk_id }
    );
    let next_mic_id = match read_stream_control(&mut tcp, &mut cipher).await {
        ControlMessage::StartMic {
            stream_id, codec, ..
        } => {
            assert_eq!(codec, CodecPreset::Opus5ms);
            stream_id
        }
        other => panic!("unexpected control message: {other:?}"),
    };
    let next_spk_id = match read_stream_control(&mut tcp, &mut cipher).await {
        ControlMessage::StartSpeaker {
            stream_id, codec, ..
        } => {
            assert_eq!(codec, CodecPreset::Opus5ms);
            stream_id
        }
        other => panic!("unexpected control message: {other:?}"),
    };
    wait_until(&mut state, |s| {
        s.mic_active && s.speaker_active && s.config.codec_preset == CodecPreset::Opus5ms
    })
    .await;

    let udp2 = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    assert_ne!(udp1.local_addr().unwrap(), udp2.local_addr().unwrap());
    let mut opus_enc = create_codec(CodecPreset::Opus5ms, 1).unwrap();
    let mic_pcm = vec![6000_i16; 240];
    let encoded = opus_enc.encode_i16(&mic_pcm).unwrap();
    for seq in 0..8_u32 {
        let pkt = seal_audio_packet(
            &keys.k_udp_mic,
            AudioPacketHeader {
                flags: 0,
                stream_id: next_mic_id,
                seq,
                timestamp_samples: seq * 240,
                session_token_low32: token,
            },
            &encoded,
        )
        .unwrap();
        udp2.send_to(&pkt, server.udp_addr()).await.unwrap();
    }
    let received_mic = tokio::task::spawn_blocking(move || mic_rx.recv_timeout(WAIT).unwrap())
        .await
        .unwrap();
    assert_eq!(received_mic.len(), 240);

    // New speaker stream must also start at seq 0 only after its own SPEAKER|BIND on udp2.
    let next_spk_bind = seal_audio_packet(
        &keys.k_udp_mic,
        AudioPacketHeader {
            flags: AudioPacketHeader::SPEAKER | AudioPacketHeader::BIND,
            stream_id: next_spk_id,
            seq: 1,
            timestamp_samples: 0,
            session_token_low32: token,
        },
        &[],
    )
    .unwrap();
    udp2.send_to(&next_spk_bind, server.udp_addr())
        .await
        .unwrap();
    let (count, _) = timeout(WAIT, async {
        let mut capture = tokio::time::interval(Duration::from_millis(5));
        loop {
            tokio::select! {
                packet = udp2.recv_from(&mut rx_buf) => break packet,
                _ = capture.tick() => {
                    let _ = backend.0.queue_speaker_frame(vec![1234_i16; 480]);
                }
            }
        }
    })
    .await
    .unwrap()
    .unwrap();
    let mut next_spk_replay = ReplayWindow::new();
    let (hdr, _) =
        open_audio_packet(&keys.k_udp_spk, &mut next_spk_replay, &rx_buf[..count]).unwrap();
    assert_eq!(hdr.stream_id, next_spk_id);
    assert_eq!(hdr.seq, 0);

    server.shutdown().await;
}
