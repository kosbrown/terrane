//! Error type of the colour library. Owner: E8.

use std::path::PathBuf;

/// Every fallible operation of `terrane-color` returns this error.
#[derive(Debug, thiserror::Error)]
pub enum ColorError {
    /// A colour string is not `#RGB`, `#RRGGBB` or `#RRGGBBAA`.
    #[error("bad hex colour '{0}': expected #RGB, #RRGGBB or #RRGGBBAA")]
    BadHex(String),
    /// A value is out of its allowed range or not finite.
    #[error("invalid value: {0}")]
    Invalid(String),
    /// A `.tpal.json` document is well-formed JSON but not a palette file this version reads.
    #[error("palette file: {0}")]
    Format(String),
    /// JSON syntax or shape error.
    #[error("palette json: {0}")]
    Json(#[from] serde_json::Error),
    /// File system error with the path involved.
    #[error("{path}: {source}")]
    Io {
        /// File that failed.
        path: PathBuf,
        /// Underlying error.
        source: std::io::Error,
    },
    /// A palette id is already in the library or the file.
    #[error("duplicate palette id '{0}'")]
    DuplicateId(String),
    /// Extraction or generation was asked for something impossible (no samples, k = 0, index out of range).
    #[error("{0}")]
    Empty(String),
}

/// Result alias of this crate.
pub type Result<T> = std::result::Result<T, ColorError>;
