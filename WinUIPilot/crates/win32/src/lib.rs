//! Background Win32 automation without moving the user's pointer or activating the target.
use thiserror::Error;

#[derive(Debug, Error)]
pub enum Win32Error {
    #[error("not implemented yet")]
    NotImplemented,
    #[error("win32 error: {0}")]
    Api(String),
}

#[derive(Debug)]
pub struct RawFrame {
    pub width: u32,
    pub height: u32,
    /// Tightly packed RGBA8 pixel buffer (`width * height * 4`).
    pub rgba: Vec<u8>,
}

#[cfg(windows)]
mod capture;
#[cfg(any(windows, test))]
mod helpers;
#[cfg(windows)]
mod host;
#[cfg(windows)]
mod input;
#[cfg(windows)]
mod uia;
#[cfg(windows)]
pub use host::OffScreenHost;

#[cfg(windows)]
impl From<windows::core::Error> for Win32Error {
    fn from(error: windows::core::Error) -> Self {
        Self::Api(error.to_string())
    }
}

#[cfg(not(windows))]
mod unsupported;
#[cfg(not(windows))]
pub use unsupported::OffScreenHost;
