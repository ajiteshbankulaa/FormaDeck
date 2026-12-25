use thiserror::Error;

/// Unified error type returned by frozen `uiflow-core` contracts.
#[derive(Debug, Error)]
pub enum CoreError {
    #[error("validation error: {0}")]
    Validation(String),

    #[error("serialization error: {0}")]
    Serialization(#[from] serde_json::Error),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("cryptography error: {0}")]
    Crypto(String),

    #[error("invalid signature: {0}")]
    InvalidSignature(String),

    #[error("digest mismatch: expected {expected}, got {actual}")]
    DigestMismatch { expected: String, actual: String },

    #[error("audit chain integrity error: {0}")]
    AuditChainBroken(String),

    #[error("policy denied: {0}")]
    PolicyDenied(String),

    #[error("escalation required: {0}")]
    EscalationRequired(String),

    #[error("not found: {0}")]
    NotFound(String),

    #[error("unsupported operation: {0}")]
    Unsupported(String),

    #[error("adapter error ({adapter}): {message}")]
    Adapter { adapter: String, message: String },

    #[error("registry error: {0}")]
    Registry(String),

    #[error("sync error: {0}")]
    Sync(String),

    #[error("internal error: {0}")]
    Internal(String),
}

pub type CoreResult<T> = Result<T, CoreError>;
