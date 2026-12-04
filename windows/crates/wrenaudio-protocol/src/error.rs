#[derive(Debug, thiserror::Error)]
pub enum ProtocolError {
    #[error("invalid magic")]
    InvalidMagic,
    #[error("unsupported protocol version")]
    UnsupportedVersion,
    #[error("invalid identity signature or key")]
    InvalidSignature,
    #[error("invalid pairing proof or PIN")]
    InvalidProof,
    #[error("unpaired device")]
    UnpairedDevice,
    #[error("replayed or stale packet")]
    ReplayDetected,
    #[error("packet authentication failed")]
    DecryptionFailed,
    #[error("invalid packet")]
    InvalidPacket,
    #[error("invalid pairing URI")]
    InvalidPairingUri,
    #[error("invalid JSON: {0}")]
    Serialization(#[from] serde_json::Error),
}
