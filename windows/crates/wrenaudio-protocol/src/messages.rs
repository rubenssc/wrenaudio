use crate::ProtocolError as E;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, fmt, net::IpAddr, str::FromStr};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CodecPreset {
    Opus5ms,
    Opus10ms,
    RawPcm5ms,
}

impl CodecPreset {
    pub const fn sample_rate(self) -> u32 {
        48_000
    }

    pub const fn frame_samples(self) -> u16 {
        match self {
            Self::Opus10ms => 480,
            _ => 240,
        }
    }

    pub const fn channels(self, speaker: bool) -> u8 {
        if speaker {
            2
        } else {
            1
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum HandshakeFrameKind {
    PairInit = 1,
    PairResp = 2,
    PairConfirm = 3,
    PairResult = 4,
    AuthInit = 0x11,
    AuthResp = 0x12,
    AuthFinish = 0x13,
    Error = 0xff,
}

impl TryFrom<u8> for HandshakeFrameKind {
    type Error = E;

    fn try_from(value: u8) -> Result<Self, E> {
        use HandshakeFrameKind::*;
        Ok(match value {
            1 => PairInit,
            2 => PairResp,
            3 => PairConfirm,
            4 => PairResult,
            0x11 => AuthInit,
            0x12 => AuthResp,
            0x13 => AuthFinish,
            0xff => HandshakeFrameKind::Error,
            _ => return Err(E::InvalidPacket),
        })
    }
}

pub fn encode_handshake_frame(kind: HandshakeFrameKind, payload: &[u8]) -> Result<Vec<u8>, E> {
    let len = u32::try_from(payload.len()).map_err(|_| E::InvalidPacket)?;
    let mut frame = vec![b'W', b'A', 1, kind as u8];
    frame.extend(len.to_be_bytes());
    frame.extend(payload);
    Ok(frame)
}

pub fn decode_handshake_frame(frame: &[u8]) -> Result<(HandshakeFrameKind, &[u8]), E> {
    if frame.len() < 8 {
        return Err(E::InvalidPacket);
    }
    if &frame[..2] != b"WA" {
        return Err(E::InvalidMagic);
    }
    if frame[2] != 1 {
        return Err(E::UnsupportedVersion);
    }
    let payload = &frame[8..];
    if u32::from_be_bytes(frame[4..8].try_into().unwrap()) as usize != payload.len() {
        return Err(E::InvalidPacket);
    }
    Ok((frame[3].try_into()?, payload))
}

// The spec leaves the JSON byte-string representation and discriminator name open.
// Use base64url without padding for fixed-size byte fields and "type" for controls.
mod bytes {
    use super::*;
    use serde::{de::Error, Deserializer, Serializer};

    pub fn serialize<const N: usize, S: Serializer>(
        value: &[u8; N],
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&URL_SAFE_NO_PAD.encode(value))
    }

    pub fn deserialize<'de, const N: usize, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<[u8; N], D::Error> {
        URL_SAFE_NO_PAD
            .decode(String::deserialize(deserializer)?)
            .map_err(D::Error::custom)?
            .try_into()
            .map_err(|_| D::Error::custom("incorrect byte field length"))
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PairInit {
    pub phone_name: String,
    #[serde(with = "bytes")]
    pub phone_ed25519_pk: [u8; 32],
    #[serde(with = "bytes")]
    pub phone_x25519_eph: [u8; 32],
    #[serde(with = "bytes")]
    pub phone_nonce_16b: [u8; 16],
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PairResp {
    pub pc_name: String,
    #[serde(with = "bytes")]
    pub pc_ed25519_pk: [u8; 32],
    #[serde(with = "bytes")]
    pub pc_x25519_eph: [u8; 32],
    #[serde(with = "bytes")]
    pub pc_nonce_16b: [u8; 16],
    #[serde(with = "bytes")]
    pub pc_proof: [u8; 32],
    #[serde(with = "bytes")]
    pub pc_sig: [u8; 64],
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PairConfirm {
    #[serde(with = "bytes")]
    pub phone_proof: [u8; 32],
    #[serde(with = "bytes")]
    pub phone_sig: [u8; 64],
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PairResult {
    pub ok: bool,
    pub pc_id: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AuthInit {
    #[serde(with = "bytes")]
    pub phone_ed25519_pk: [u8; 32],
    #[serde(with = "bytes")]
    pub phone_x25519_eph: [u8; 32],
    #[serde(with = "bytes")]
    pub phone_nonce_16b: [u8; 16],
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AuthResp {
    #[serde(with = "bytes")]
    pub pc_ed25519_pk: [u8; 32],
    #[serde(with = "bytes")]
    pub pc_x25519_eph: [u8; 32],
    #[serde(with = "bytes")]
    pub pc_nonce_16b: [u8; 16],
    #[serde(with = "bytes")]
    pub pc_sig: [u8; 64],
    pub udp_port: u16,
    pub session_token_u64: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AuthFinish {
    #[serde(with = "bytes")]
    pub phone_sig: [u8; 64],
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum ControlMessage {
    Ping {
        timestamp_ms: u64,
    },
    Pong {
        timestamp_ms: u64,
    },
    StartMic {
        stream_id: u16,
        codec: CodecPreset,
        noise_suppression: bool,
        gain_db: f32,
    },
    StopMic {
        stream_id: u16,
    },
    StartSpeaker {
        stream_id: u16,
        codec: CodecPreset,
        volume: f32,
        muted: bool,
    },
    StopSpeaker {
        stream_id: u16,
    },
    SetSpeakerVolume {
        volume: f32,
        muted: bool,
    },
    SetMicConfig {
        gain_db: f32,
        noise_suppression: bool,
        noise_gate_db: f32,
    },
    SetAudioQuality {
        codec: CodecPreset,
    },
    AudioQuality {
        codec: CodecPreset,
    },
    PhoneState {
        mic_active: bool,
        speaker_active: bool,
        privacy_muted: bool,
        battery_pct: u8,
        charging: bool,
        route: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        audio_quality_control: bool,
    },
}

#[derive(Clone, PartialEq, Eq)]
pub struct PairingUri {
    pub ip: IpAddr,
    pub port: u16,
    pub pk: [u8; 32],
    pub pin: String,
    pub name: String,
}

pub(crate) fn valid_pin(pin: &str) -> bool {
    pin.len() == 6 && pin.bytes().all(|b| b.is_ascii_digit())
}

fn percent_encode(s: &str) -> String {
    use fmt::Write;
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(char::from(b));
        } else {
            write!(&mut out, "%{b:02X}").unwrap();
        }
    }
    out
}

fn percent_decode(s: &str) -> Result<String, E> {
    let mut iter = s.bytes();
    let mut out = Vec::new();
    while let Some(b) = iter.next() {
        if b == b'%' {
            let mut digit = || {
                iter.next()
                    .and_then(|d| char::from(d).to_digit(16))
                    .ok_or(E::InvalidPairingUri)
            };
            out.push((digit()? * 16 + digit()?) as u8);
        } else {
            out.push(b);
        }
    }
    String::from_utf8(out).map_err(|_| E::InvalidPairingUri)
}

impl fmt::Display for PairingUri {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "wrenaudio://pair?v=1&ip={}&port={}&pk={}&pin={}&name={}",
            self.ip,
            self.port,
            URL_SAFE_NO_PAD.encode(self.pk),
            self.pin,
            percent_encode(&self.name)
        )
    }
}

impl FromStr for PairingUri {
    type Err = E;

    fn from_str(uri: &str) -> Result<Self, E> {
        let query = uri
            .strip_prefix("wrenaudio://pair?")
            .ok_or(E::InvalidPairingUri)?;
        if query.contains('#') {
            return Err(E::InvalidPairingUri);
        }
        let mut fields = HashMap::new();
        for item in query.split('&') {
            let (key, value) = item.split_once('=').ok_or(E::InvalidPairingUri)?;
            if fields.insert(key, value).is_some() {
                return Err(E::InvalidPairingUri);
            }
        }
        let get = |k| fields.get(k).copied().ok_or(E::InvalidPairingUri);
        if fields.len() != 6 {
            return Err(E::InvalidPairingUri);
        }
        if get("v")? != "1" {
            return Err(E::UnsupportedVersion);
        }
        let port_text = get("port")?;
        let port = port_text.parse().map_err(|_| E::InvalidPairingUri)?;
        let pin = get("pin")?;
        if port == 0 || !port_text.bytes().all(|b| b.is_ascii_digit()) || !valid_pin(pin) {
            return Err(E::InvalidPairingUri);
        }
        Ok(Self {
            ip: get("ip")?.parse().map_err(|_| E::InvalidPairingUri)?,
            port,
            pk: URL_SAFE_NO_PAD
                .decode(get("pk")?)
                .map_err(|_| E::InvalidPairingUri)?
                .try_into()
                .map_err(|_| E::InvalidPairingUri)?,
            pin: pin.to_owned(),
            name: percent_decode(get("name")?)?,
        })
    }
}
