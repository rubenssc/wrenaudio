#[derive(Debug, thiserror::Error)]
pub enum AudioError {
    #[error("COM initialization failed: {0}")]
    Com(String),
    #[error("WASAPI: {0}")]
    Wasapi(String),
    #[error("audio device not found: {0}")]
    DeviceNotFound(String),
    #[error("unsupported audio format: {0}")]
    InvalidFormat(String),
    #[error("codec: {0}")]
    Codec(String),
    #[error("audio channel closed")]
    ChannelClosed,
}

#[cfg(windows)]
impl From<windows::core::Error> for AudioError {
    fn from(value: windows::core::Error) -> Self {
        Self::Wasapi(value.to_string())
    }
}
