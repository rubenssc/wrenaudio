use hmac::{Hmac, Mac};
use serde::{de::DeserializeOwned, Serialize};
use serde_json::Value;
use sha2::Sha256;
use wrenaudio_protocol::*;
use x25519_dalek::{PublicKey, StaticSecret};

fn json_roundtrip<T: Serialize + DeserializeOwned>(value: &T) -> T {
    serde_json::from_slice(&serde_json::to_vec(value).unwrap()).unwrap()
}

fn vectors() -> Value {
    serde_json::from_str(include_str!("../../../../protocol/test_vectors.json")).unwrap()
}

fn s<'a>(v: &'a Value, name: &str) -> &'a str {
    v[name].as_str().unwrap()
}

fn bytes(v: &Value, name: &str) -> Vec<u8> {
    hex::decode(s(v, name)).unwrap()
}

fn fixed<const N: usize>(v: &Value, name: &str) -> [u8; N] {
    bytes(v, name).try_into().unwrap()
}

#[test]
fn pairing_exchange() {
    let phone = IdentityKeypair::generate();
    let pc = IdentityKeypair::generate();
    let (client, init) =
        PairingHandshake::phone_start(&phone, "Phone".into(), "031415", Some(pc.public_key()))
            .unwrap();
    let (server, resp) =
        PairingHandshake::pc_respond(&pc, "PC".into(), "031415", &json_roundtrip(&init)).unwrap();
    let (pending, confirm) = client.confirm(&json_roundtrip(&resp)).unwrap();
    let (phone_pk, result) = server.finish(&json_roundtrip(&confirm)).unwrap();
    assert_eq!(phone_pk, phone.public_key());
    assert_eq!(
        pending.finish(&json_roundtrip(&result)).unwrap(),
        pc.public_key()
    );
}

#[test]
fn pairing_rejects_wrong_pin_and_invalid_signatures() {
    let phone = IdentityKeypair::generate();
    let pc = IdentityKeypair::generate();
    for (pin, corrupt) in [("999999", false), ("031415", true)] {
        let (client, init) =
            PairingHandshake::phone_start(&phone, "Phone".into(), pin, None).unwrap();
        let (_, mut resp) =
            PairingHandshake::pc_respond(&pc, "PC".into(), "031415", &init).unwrap();
        if corrupt {
            resp.pc_sig[0] ^= 1;
            assert!(matches!(
                client.confirm(&resp),
                Err(ProtocolError::InvalidSignature)
            ));
        } else {
            assert!(matches!(
                client.confirm(&resp),
                Err(ProtocolError::InvalidProof)
            ));
        }
    }
    let (client, init) =
        PairingHandshake::phone_start(&phone, "Phone".into(), "031415", None).unwrap();
    let (server, resp) = PairingHandshake::pc_respond(&pc, "PC".into(), "031415", &init).unwrap();
    let (_, mut confirm) = client.confirm(&resp).unwrap();
    confirm.phone_sig[0] ^= 1;
    assert!(matches!(
        server.finish(&confirm),
        Err(ProtocolError::InvalidSignature)
    ));
}

#[test]
fn session_exchange_and_allowlist() {
    let phone = IdentityKeypair::generate();
    let pc = IdentityKeypair::generate();
    let (client, init) = SessionHandshake::phone_start(&phone, pc.public_key());
    assert!(matches!(
        SessionHandshake::pc_respond(&pc, &init, |_| false, 48121),
        Err(ProtocolError::UnpairedDevice)
    ));
    let (server, resp) = SessionHandshake::pc_respond(
        &pc,
        &json_roundtrip(&init),
        |pk| pk == &phone.public_key(),
        48121,
    )
    .unwrap();
    let (client_keys, finish) = client.finish(&json_roundtrip(&resp)).unwrap();
    let server_keys = server.finish(&json_roundtrip(&finish)).unwrap();
    assert!(client_keys == server_keys);
}

#[test]
fn deterministic_handshake_vectors() {
    let v = vectors();
    assert_eq!(v["version"].as_u64(), Some(1));
    let phone_seed = fixed(&v, "phone_identity_seed");
    let pc_seed = fixed(&v, "pc_identity_seed");
    let phone = IdentityKeypair::from_bytes(&phone_seed);
    let pc = IdentityKeypair::from_bytes(&pc_seed);
    assert_eq!(phone.to_bytes(), phone_seed);
    assert_eq!(pc.to_bytes(), pc_seed);
    assert_eq!(phone.public_key(), fixed(&v, "phone_public_key"));
    assert_eq!(pc.public_key(), fixed(&v, "pc_public_key"));
    assert_eq!(pc.fingerprint_hex_16(), s(&v, "pc_id"));

    let x_phone = StaticSecret::from(fixed::<32>(&v, "phone_x25519_scalar"));
    let x_pc = StaticSecret::from(fixed::<32>(&v, "pc_x25519_scalar"));
    let pe = PublicKey::from(&x_phone);
    let ce = PublicKey::from(&x_pc);
    assert_eq!(pe.to_bytes(), fixed(&v, "phone_x25519_eph"));
    assert_eq!(ce.to_bytes(), fixed(&v, "pc_x25519_eph"));
    let ss = x_phone.diffie_hellman(&ce).to_bytes();
    assert_eq!(ss, fixed(&v, "shared_secret"));
    assert_eq!(ss, x_pc.diffie_hellman(&pe).to_bytes());
    let pn = fixed(&v, "phone_nonce");
    let cn = fixed(&v, "pc_nonce");
    let p = phone.public_key();
    let c = pc.public_key();
    let t = compute_pair_transcript(&p, &c, pe.as_bytes(), ce.as_bytes(), &pn, &cn);
    let h = compute_auth_transcript(&p, &c, pe.as_bytes(), ce.as_bytes(), &pn, &cn);
    assert_eq!(t, fixed(&v, "pair_transcript"));
    assert_eq!(h, fixed(&v, "auth_transcript"));
    for (id, label, digest, field) in [
        (&pc, "wrenaudio-pair-pc-v1", t, "pc_pair_signature"),
        (&phone, "wrenaudio-pair-phone-v1", t, "phone_pair_signature"),
        (&pc, "wrenaudio-auth-pc-v1", h, "pc_auth_signature"),
        (&phone, "wrenaudio-auth-phone-v1", h, "phone_auth_signature"),
    ] {
        let input = [label.as_bytes(), &digest].concat();
        let expected = fixed(&v, field);
        assert_eq!(id.sign(&input), expected);
        IdentityKeypair::verify(&id.public_key(), &input, &expected).unwrap();
    }
    for (role, field) in [("pc", "pc_pair_proof"), ("phone", "phone_pair_proof")] {
        let mut mac = Hmac::<Sha256>::new_from_slice(s(&v, "pin").as_bytes()).unwrap();
        mac.update(role.as_bytes());
        mac.update(&t);
        mac.update(&ss);
        mac.verify_slice(&bytes(&v, field)).unwrap();
    }
    let keys = SessionKeys::derive(&h, &ss);
    assert_eq!(keys.k_ctrl_c2s, fixed(&v, "k_ctrl_c2s"));
    assert_eq!(keys.k_ctrl_s2c, fixed(&v, "k_ctrl_s2c"));
    assert_eq!(keys.k_udp_mic, fixed(&v, "k_udp_mic"));
    assert_eq!(keys.k_udp_spk, fixed(&v, "k_udp_spk"));
}

#[test]
fn handshake_frame_vectors() {
    let v = vectors();
    let init = PairInit {
        phone_name: "Phone".into(),
        phone_ed25519_pk: fixed(&v, "phone_public_key"),
        phone_x25519_eph: fixed(&v, "phone_x25519_eph"),
        phone_nonce_16b: fixed(&v, "phone_nonce"),
    };
    let payload = serde_json::to_vec(&init).unwrap();
    assert_eq!(payload, s(&v, "pair_init_json").as_bytes());
    let frame = encode_handshake_frame(HandshakeFrameKind::PairInit, &payload).unwrap();
    assert_eq!(frame, bytes(&v, "pair_init_frame"));
    assert_eq!(
        decode_handshake_frame(&frame).unwrap(),
        (HandshakeFrameKind::PairInit, payload.as_slice())
    );
    assert!(matches!(
        decode_handshake_frame(&frame[..frame.len() - 1]),
        Err(ProtocolError::InvalidPacket)
    ));
}

#[test]
fn control_channel_vector_and_replay() {
    let v = vectors();
    let c2s = fixed(&v, "k_ctrl_c2s");
    let s2c = fixed(&v, "k_ctrl_s2c");
    let mut tx = ControlCipher::new(&c2s, &s2c);
    let mut rx = ControlCipher::new(&s2c, &c2s);
    let ping = ControlMessage::Ping {
        timestamp_ms: u64::MAX,
    };
    let plaintext = serde_json::to_vec(&ping).unwrap();
    assert_eq!(plaintext, s(&v, "control_json").as_bytes());
    let frame = tx.encrypt(&plaintext).unwrap();
    assert_eq!(frame, bytes(&v, "control_frame"));
    let second = tx.encrypt(&plaintext).unwrap();
    assert!(matches!(
        rx.decrypt(&second),
        Err(ProtocolError::InvalidPacket)
    ));
    let mut bad = frame.clone();
    bad[12] ^= 1;
    assert!(matches!(
        rx.decrypt(&bad),
        Err(ProtocolError::DecryptionFailed)
    ));
    assert_eq!(
        serde_json::from_slice::<ControlMessage>(&rx.decrypt(&frame).unwrap()).unwrap(),
        ping
    );
    assert!(matches!(
        rx.decrypt(&frame),
        Err(ProtocolError::ReplayDetected)
    ));
    assert_eq!(rx.decrypt(&second).unwrap(), plaintext);
}

#[test]
fn audio_quality_control_preserves_legacy_phone_state() {
    let v = vectors();
    let phone_state = |audio_quality_control| ControlMessage::PhoneState {
        mic_active: false,
        speaker_active: false,
        privacy_muted: false,
        battery_pct: 75,
        charging: false,
        route: "Speaker".into(),
        audio_quality_control,
    };
    for (key, message) in [
        (
            "audio_quality_request_json",
            ControlMessage::SetAudioQuality {
                codec: CodecPreset::Opus5ms,
            },
        ),
        (
            "audio_quality_state_json",
            ControlMessage::AudioQuality {
                codec: CodecPreset::Opus10ms,
            },
        ),
        ("legacy_phone_state_json", phone_state(false)),
        ("audio_quality_capable_phone_state_json", phone_state(true)),
    ] {
        let expected = s(&v, key);
        assert_eq!(serde_json::to_string(&message).unwrap(), expected);
        assert_eq!(
            serde_json::from_str::<ControlMessage>(expected).unwrap(),
            message
        );
    }
}

#[test]
fn udp_vector_and_replay() {
    let v = vectors();
    let key = fixed(&v, "k_udp_mic");
    let plaintext = bytes(&v, "audio_payload");
    let header = AudioPacketHeader {
        flags: AudioPacketHeader::RAW_PCM,
        stream_id: 0x1234,
        seq: 0x01020304,
        timestamp_samples: 0x89abcdef,
        session_token_low32: 0x76543210,
    };
    assert_eq!(header.encode(), fixed(&v, "audio_header"));
    assert_eq!(header.nonce(), fixed(&v, "audio_nonce"));
    let packet = seal_audio_packet(&key, header, &plaintext).unwrap();
    assert_eq!(packet, bytes(&v, "audio_datagram"));
    let mut replay = ReplayWindow::new();
    let mut altered = packet.clone();
    altered[8] ^= 1;
    assert!(matches!(
        open_audio_packet(&key, &mut replay, &altered),
        Err(ProtocolError::DecryptionFailed)
    ));
    assert_eq!(
        open_audio_packet(&key, &mut replay, &packet).unwrap(),
        (header, plaintext)
    );
    assert!(matches!(
        open_audio_packet(&key, &mut replay, &packet),
        Err(ProtocolError::ReplayDetected)
    ));
    assert!(replay.accept(u64::from(header.seq) - 63).is_ok());
    assert!(matches!(
        replay.accept(u64::from(header.seq) - 64),
        Err(ProtocolError::ReplayDetected)
    ));
}

#[test]
fn pairing_uri_round_trip() {
    let v = vectors();
    let uri = PairingUri {
        ip: "192.168.1.23".parse().unwrap(),
        port: 48120,
        pk: fixed(&v, "pc_public_key"),
        pin: s(&v, "pin").into(),
        name: "PC + caf\u{e9} & audio".into(),
    };
    assert_eq!(uri.to_string(), s(&v, "pairing_uri"));
    assert!(uri.to_string().parse::<PairingUri>().unwrap() == uri);
    assert!(uri
        .to_string()
        .replace("%C3%A9", "%FF")
        .parse::<PairingUri>()
        .is_err());
}

#[test]
fn jitter_reorders_wrap_and_reports_loss() {
    let mut jitter = AdaptiveJitterBuffer::new(5, 10, 20);
    assert_eq!(jitter.pop(), PopOutcome::Underrun);
    assert!(jitter.push(0, 0, "second"));
    assert_eq!(jitter.pop(), PopOutcome::Underrun);
    assert!(jitter.push(u32::MAX, 1, "first"));
    assert_eq!(jitter.pop(), PopOutcome::Frame("first"));
    assert_eq!(jitter.pop(), PopOutcome::Frame("second"));
    assert!(jitter.push(2, 20, "fourth"));
    assert!(jitter.push(3, 25, "fifth"));
    assert_eq!(jitter.pop(), PopOutcome::MissingForPlc);
    assert!(!jitter.push(1, 26, "late"));
    assert_eq!(jitter.pop(), PopOutcome::Frame("fourth"));
    assert_eq!(jitter.pop(), PopOutcome::Frame("fifth"));
    assert_eq!(jitter.pop(), PopOutcome::Underrun);
    let stats = jitter.stats();
    assert_eq!(stats.received, 4);
    assert_eq!(stats.missing, 1);
    assert_eq!(stats.dropped, 1);
    assert_eq!(stats.buffered_frames, 0);
    assert!(stats.target_depth_ms > 10);
}
