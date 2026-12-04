mod backend;
mod codec;
mod dsp;
mod error;
#[cfg(windows)]
mod wasapi_backend;

pub use backend::*;
pub use codec::*;
pub use dsp::*;
pub use error::AudioError;
#[cfg(windows)]
pub use wasapi_backend::WasapiBackend;
#[cfg(windows)]
#[doc(hidden)]
pub use wasapi_backend::HighResTimer;

// windows-rs 0.58's COM implementation macro targets ::windows_core directly.
#[cfg(windows)]
extern crate self as windows_core;
#[cfg(windows)]
#[doc(hidden)]
pub use windows::core::*;
