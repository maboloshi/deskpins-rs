//! Unified error type.

use std::fmt;

/// All errors that can occur in DeskPins.
#[derive(Debug)]
pub enum Error {
    /// A Win32 API call failed.
    Win32(windows::core::Error),
    /// A generic I/O or system error.
    Io(std::io::Error),
    /// JSON serialisation or deserialisation failure.
    Json(serde_json::Error),
    /// A specific DeskPins logic error with a message.
    App(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Win32(e) => write!(f, "Win32 error: {}", e),
            Error::Io(e) => write!(f, "I/O error: {}", e),
            Error::Json(e) => write!(f, "JSON error: {}", e),
            Error::App(s) => write!(f, "{}", s),
        }
    }
}

impl std::error::Error for Error {}

impl From<windows::core::Error> for Error {
    fn from(e: windows::core::Error) -> Self {
        Error::Win32(e)
    }
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}

impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Error::Json(e)
    }
}

/// Convenience result type.
pub type Result<T> = std::result::Result<T, Error>;
