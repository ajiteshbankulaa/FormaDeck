//! Error type shared by the importers, validators, catalogs, and registry client.

use thiserror::Error;
use uiflow_core::CoreError;

/// Errors produced by `uiflow-assets`.
#[derive(Debug, Error)]
pub enum AssetsError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("core error: {0}")]
    Core(#[from] CoreError),

    #[error("invalid manifest: {0}")]
    InvalidManifest(String),

    #[error("unsupported format: {0}")]
    UnsupportedFormat(String),

    #[error("invalid media '{path}': {reason}")]
    InvalidMedia { path: String, reason: String },

    #[error("shader rejected '{path}': {reason}")]
    ShaderRejected { path: String, reason: String },

    #[error("limit exceeded: {0}")]
    LimitExceeded(String),

    #[error("unsafe path rejected: '{0}'")]
    UnsafePath(String),

    #[error("forbidden file '{path}': {reason}")]
    ForbiddenFile { path: String, reason: String },

    #[error("archive error: {reason}")]
    Archive { reason: String },

    #[error("digest mismatch: expected {expected}, got {actual}")]
    DigestMismatch { expected: String, actual: String },

    #[error("signature error: {0}")]
    Signature(String),

    #[error("registry error: {0}")]
    Registry(String),

    #[error("HTTP error: {0}")]
    Http(String),

    #[error("YAML error: {0}")]
    Yaml(String),

    #[error("not found: {0}")]
    NotFound(String),

    #[error("duplicate entry: {0}")]
    Duplicate(String),
}

/// Convenience alias used across this crate.
pub type AssetsResult<T> = Result<T, AssetsError>;

impl From<AssetsError> for CoreError {
    fn from(err: AssetsError) -> Self {
        match err {
            AssetsError::Io(e) => CoreError::Io(e),
            AssetsError::Json(e) => CoreError::Serialization(e),
            AssetsError::Core(e) => e,
            AssetsError::DigestMismatch { expected, actual } => {
                CoreError::DigestMismatch { expected, actual }
            }
            AssetsError::Signature(m) => CoreError::InvalidSignature(m),
            AssetsError::Registry(m) => CoreError::Registry(m),
            AssetsError::NotFound(m) => CoreError::NotFound(m),
            AssetsError::UnsupportedFormat(m) => CoreError::Unsupported(m),
            other => CoreError::Validation(other.to_string()),
        }
    }
}
