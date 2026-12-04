mod config;
mod discovery;
mod handshake;
mod server;
mod udp;

pub use config::*;
pub use discovery::DiscoveryAdvertiser;
pub use server::*;

#[derive(Debug, thiserror::Error)]
pub enum NetError {
    #[error("I/O: {0}")]
    Io(#[from] std::io::Error),
    #[error("protocol: {0}")]
    Protocol(#[from] wrenaudio_protocol::ProtocolError),
    #[error("audio: {0}")]
    Audio(#[from] wrenaudio_audio::AudioError),
    #[error("TOML: {0}")]
    TomlRead(#[from] toml::de::Error),
    #[error("TOML: {0}")]
    TomlWrite(#[from] toml::ser::Error),
    #[error("JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("configuration: {0}")]
    Config(&'static str),
    #[error("discovery: {0}")]
    Discovery(#[from] mdns_sd::Error),
    #[error("pairing mode is unavailable or expired")]
    PairingUnavailable,
    #[error("server is stopping")]
    Closed,
    #[error("handshake timed out")]
    Timeout,
}
