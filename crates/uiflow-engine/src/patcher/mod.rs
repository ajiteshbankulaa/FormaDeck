//! Configuration patching engine for FormaDeck.
//!
//! * [`ConfigPatcher`] — two-phase WAL transactions with content-addressed backups,
//!   atomic writes, unified diff previews, and byte-identical rollback/undo.
//! * [`JsoncPatcher`] — surgical byte-range JSONC edits.
//! * [`TomlPatcher`] — lossless TOML AST edits.
//! * [`MarkerBlock`] — idempotent `# >>> uiflow >>>` / `-- >>> uiflow >>>` blocks.
//! * [`ManagedFile`] — managed-file writer with `uiflow:managed sha256=...` headers.

pub mod atomic;
pub mod diff;
pub mod format;
pub mod jsonc;
pub mod managed;
pub mod markers;
pub mod toml;
pub mod transaction;

pub use atomic::atomic_write;
pub use diff::unified_diff;
pub use format::FormatPatcher;
pub use jsonc::JsoncPatcher;
pub use managed::{HeaderStyle, ManagedFile, ManagedInspection, ManagedPlan};
pub use markers::{KvEntry, KvValue, MarkerBlock, MarkerStyle};
pub use toml::TomlPatcher;
pub use transaction::{
    ConfigPatcher, FileOperation, JournalEntry, JournalRecord, ManagedWriteOutcome,
    RollbackOutcome, TransactionReceipt, TransactionSummary, TxStatus,
    DEFAULT_RENAME_BASE_DELAY_MS, DEFAULT_RENAME_RETRIES,
};
