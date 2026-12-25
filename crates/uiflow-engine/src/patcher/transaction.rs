//! Two-phase WAL transaction engine for configuration files.
//!
//! State layout under the uiflow root (`~/.uiflow` by default):
//! * `state/journal.jsonl` — append-only write-ahead log
//! * `backups/<tx-id>/<sha256>.bak` — content-addressed backup blobs
//!
//! Phase 1 (prepare): snapshot every target, write content-addressed backups, stage
//! new content to fsynced temp files next to each target, then append a durable
//! `begin` record to the journal.
//! Phase 2 (commit): rename staged files over their targets (deleting for delete
//! operations), with retry/backoff for Windows share locks, then append `commit`.
//! If any step in phase 2 fails, already-applied entries are compensated from backups
//! and an `abort` record is written.

use std::collections::{HashMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use uiflow_core::{sha256_hex, CoreError, CoreResult};

use super::atomic::{
    fsync_parent_dir, remove_with_retry, rename_with_retry, unique_temp_path, write_staged_file,
};
use super::diff::unified_diff;
use super::managed::{ManagedFile, ManagedPlan};
use crate::util::{default_uiflow_root, io_context, now_rfc3339, now_unix_millis};

/// Default number of retry attempts for rename/remove operations.
pub const DEFAULT_RENAME_RETRIES: u32 = 8;
/// Default base delay (milliseconds) for exponential retry backoff.
pub const DEFAULT_RENAME_BASE_DELAY_MS: u64 = 10;

static TX_SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// A file-level mutation in a transaction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileOperation {
    /// Create or replace a file with these exact bytes.
    Write { path: PathBuf, content: Vec<u8> },
    /// Delete a file (backed up first so rollback can restore it).
    Delete { path: PathBuf },
}

impl FileOperation {
    pub fn write(path: impl Into<PathBuf>, content: impl Into<Vec<u8>>) -> Self {
        Self::Write {
            path: path.into(),
            content: content.into(),
        }
    }

    pub fn write_text(path: impl Into<PathBuf>, text: &str) -> Self {
        Self::Write {
            path: path.into(),
            content: text.as_bytes().to_vec(),
        }
    }

    pub fn delete(path: impl Into<PathBuf>) -> Self {
        Self::Delete { path: path.into() }
    }

    pub fn path(&self) -> &Path {
        match self {
            Self::Write { path, .. } | Self::Delete { path } => path,
        }
    }
}

/// One prepared file entry recorded in the journal's `begin` record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JournalEntry {
    pub target_path: PathBuf,
    pub existed_before: bool,
    pub original_sha256: Option<String>,
    /// Content-addressed backup blob path (inside `backups/<tx-id>/`).
    pub backup_path: Option<PathBuf>,
    /// SHA-256 of the new content, or `None` for a delete operation.
    pub new_sha256: Option<String>,
    /// Fsynced temp file waiting to be renamed over the target (`None` for delete).
    pub staged_path: Option<PathBuf>,
}

/// Append-only journal record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "phase", rename_all = "snake_case")]
pub enum JournalRecord {
    Begin {
        tx_id: String,
        timestamp_rfc3339: String,
        entries: Vec<JournalEntry>,
    },
    Commit {
        tx_id: String,
        timestamp_rfc3339: String,
    },
    Abort {
        tx_id: String,
        timestamp_rfc3339: String,
        reason: String,
    },
    Rollback {
        tx_id: String,
        timestamp_rfc3339: String,
    },
}

/// Result of a successfully committed transaction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransactionReceipt {
    pub tx_id: String,
    pub backup_dir: PathBuf,
    pub files: Vec<PathBuf>,
    pub committed_at_rfc3339: String,
}

/// Lifecycle state of a transaction as reconstructed from the journal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TxStatus {
    Prepared,
    Committed,
    Aborted,
    RolledBack,
}

/// Summary of one transaction for listing/undo UIs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransactionSummary {
    pub tx_id: String,
    pub status: TxStatus,
    pub started_at_rfc3339: String,
    pub target_count: usize,
}

/// Result of rolling a transaction back.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RollbackOutcome {
    pub tx_id: String,
    /// Targets that existed before the transaction and were restored from backups.
    pub restored: Vec<PathBuf>,
    /// Targets that did not exist before the transaction and were removed.
    pub removed: Vec<PathBuf>,
    /// True when the transaction had already been rolled back (no-op).
    pub already_rolled_back: bool,
}

/// Result of writing a managed file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ManagedWriteOutcome {
    /// File already had the exact desired managed content.
    Unchanged { path: PathBuf },
    /// File was created or replaced inside a WAL transaction.
    Written {
        path: PathBuf,
        tx_id: String,
        backup_dir: PathBuf,
        previous_sha256: Option<String>,
    },
}

#[derive(Debug, Default, Clone)]
struct TxHistory {
    entries: Vec<JournalEntry>,
    begin: bool,
    committed: bool,
    aborted: bool,
    rolled_back: bool,
    started_at: Option<String>,
}

impl TxHistory {
    fn status(&self) -> TxStatus {
        if self.rolled_back {
            TxStatus::RolledBack
        } else if self.aborted {
            TxStatus::Aborted
        } else if self.committed {
            TxStatus::Committed
        } else {
            TxStatus::Prepared
        }
    }
}

/// Transactional configuration patcher with durable WAL journal and backups.
#[derive(Debug, Clone)]
pub struct ConfigPatcher {
    root: PathBuf,
    tx_lock: Arc<Mutex<()>>,
    rename_retries: u32,
    rename_base_delay_ms: u64,
}

impl ConfigPatcher {
    /// Create a patcher rooted at `root` (for example `~/.uiflow`).
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            tx_lock: Arc::new(Mutex::new(())),
            rename_retries: DEFAULT_RENAME_RETRIES,
            rename_base_delay_ms: DEFAULT_RENAME_BASE_DELAY_MS,
        }
    }

    /// Create a patcher using `$UIFLOW_HOME` or `~/.uiflow`.
    pub fn default_home() -> CoreResult<Self> {
        Ok(Self::new(default_uiflow_root()?))
    }

    /// Override the rename retry count and base backoff delay.
    pub fn with_retry_policy(mut self, retries: u32, base_delay: Duration) -> Self {
        self.rename_retries = retries;
        self.rename_base_delay_ms = u64::try_from(base_delay.as_millis()).unwrap_or(u64::MAX);
        self
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn state_dir(&self) -> PathBuf {
        self.root.join("state")
    }

    pub fn journal_path(&self) -> PathBuf {
        self.state_dir().join("journal.jsonl")
    }

    pub fn backups_dir(&self) -> PathBuf {
        self.root.join("backups")
    }

    pub fn backup_dir(&self, tx_id: &str) -> PathBuf {
        self.backups_dir().join(tx_id)
    }

    fn lock(&self) -> CoreResult<MutexGuard<'_, ()>> {
        self.tx_lock
            .lock()
            .map_err(|_| CoreError::Internal("patcher transaction lock poisoned".into()))
    }

    /// Render a unified diff preview for a proposed file change.
    pub fn preview_diff(&self, path_label: &str, before: &str, after: &str) -> String {
        unified_diff(path_label, before, after)
    }

    /// Execute `ops` as a single two-phase WAL transaction.
    ///
    /// On success every target is updated and the journal contains a `commit`
    /// record. If phase 2 fails, applied files are restored from their backups and the
    /// transaction is marked `abort` before the error is returned.
    pub fn apply_transaction(&self, ops: &[FileOperation]) -> CoreResult<TransactionReceipt> {
        if ops.is_empty() {
            return Err(CoreError::Validation(
                "transaction must contain at least one file operation".into(),
            ));
        }
        let mut seen: HashSet<&Path> = HashSet::new();
        for op in ops {
            let path = op.path();
            if !seen.insert(path) {
                return Err(CoreError::Validation(format!(
                    "duplicate target path in transaction: {}",
                    path.display()
                )));
            }
            if matches!(op, FileOperation::Write { .. }) && path.is_dir() {
                return Err(CoreError::Validation(format!(
                    "target path is a directory: {}",
                    path.display()
                )));
            }
        }

        let _guard = self.lock()?;
        let tx_id = self.next_tx_id();
        let backup_dir = self.backup_dir(&tx_id);
        fs::create_dir_all(&backup_dir).map_err(|e| io_context(&backup_dir, e))?;

        // ---- Phase 1: prepare backups and staged temp files ----
        let mut entries: Vec<JournalEntry> = Vec::with_capacity(ops.len());
        let prepare_result: CoreResult<()> = (|| {
            for op in ops {
                match op {
                    FileOperation::Write { path, content } => {
                        let original = match fs::read(path) {
                            Ok(bytes) => Some(bytes),
                            Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
                            Err(err) => return Err(io_context(path, err)),
                        };
                        let backup_path = match &original {
                            Some(bytes) => Some(self.store_backup(&backup_dir, bytes)?),
                            None => None,
                        };
                        let staged = unique_temp_path(path);
                        write_staged_file(&staged, content)?;
                        entries.push(JournalEntry {
                            target_path: path.clone(),
                            existed_before: original.is_some(),
                            original_sha256: original.as_deref().map(sha256_hex),
                            backup_path,
                            new_sha256: Some(sha256_hex(content)),
                            staged_path: Some(staged),
                        });
                    }
                    FileOperation::Delete { path } => match fs::read(path) {
                        Ok(bytes) => {
                            let backup_path = Some(self.store_backup(&backup_dir, &bytes)?);
                            entries.push(JournalEntry {
                                target_path: path.clone(),
                                existed_before: true,
                                original_sha256: Some(sha256_hex(&bytes)),
                                backup_path,
                                new_sha256: None,
                                staged_path: None,
                            });
                        }
                        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                            entries.push(JournalEntry {
                                target_path: path.clone(),
                                existed_before: false,
                                original_sha256: None,
                                backup_path: None,
                                new_sha256: None,
                                staged_path: None,
                            });
                        }
                        Err(err) => return Err(io_context(path, err)),
                    },
                }
            }
            Ok(())
        })();
        if let Err(err) = prepare_result {
            cleanup_staged(&entries);
            return Err(err);
        }

        let begin_record = JournalRecord::Begin {
            tx_id: tx_id.clone(),
            timestamp_rfc3339: now_rfc3339(),
            entries: entries.clone(),
        };
        if let Err(err) = self.append_record_locked(&begin_record) {
            cleanup_staged(&entries);
            return Err(err);
        }

        // ---- Phase 2: apply staged files to targets ----
        let mut applied: Vec<&JournalEntry> = Vec::with_capacity(entries.len());
        for entry in &entries {
            let step_result: CoreResult<()> = if let Some(staged) = entry.staged_path.as_deref() {
                match rename_with_retry(
                    staged,
                    &entry.target_path,
                    self.rename_retries,
                    self.rename_base_delay_ms,
                ) {
                    Ok(()) => {
                        fsync_parent_dir(&entry.target_path);
                        Ok(())
                    }
                    Err(err) => Err(err),
                }
            } else if entry.new_sha256.is_none() {
                remove_with_retry(
                    &entry.target_path,
                    self.rename_retries,
                    self.rename_base_delay_ms,
                )
                .map(|()| fsync_parent_dir(&entry.target_path))
            } else {
                Err(CoreError::Internal(format!(
                    "journal entry for {} is missing a staged file",
                    entry.target_path.display()
                )))
            };

            if let Err(err) = step_result {
                let mut compensation_errors = Vec::new();
                for done in applied.iter().rev() {
                    if let Err(comp_err) = self.restore_entry(done) {
                        compensation_errors.push(comp_err.to_string());
                    }
                }
                cleanup_staged(&entries);
                let reason = if compensation_errors.is_empty() {
                    format!("commit step failed: {err}")
                } else {
                    format!(
                        "commit step failed: {err}; compensation errors: {}",
                        compensation_errors.join("; ")
                    )
                };
                let _ = self.append_record_locked(&JournalRecord::Abort {
                    tx_id: tx_id.clone(),
                    timestamp_rfc3339: now_rfc3339(),
                    reason: reason.clone(),
                });
                return Err(CoreError::Internal(format!(
                    "transaction {tx_id} aborted and compensated: {reason}"
                )));
            }
            applied.push(entry);
        }

        let committed_at_rfc3339 = now_rfc3339();
        if let Err(err) = self.append_record_locked(&JournalRecord::Commit {
            tx_id: tx_id.clone(),
            timestamp_rfc3339: committed_at_rfc3339.clone(),
        }) {
            let mut compensation_errors = Vec::new();
            for entry in entries.iter().rev() {
                if let Err(comp_err) = self.restore_entry(entry) {
                    compensation_errors.push(comp_err.to_string());
                }
            }
            cleanup_staged(&entries);
            let reason = format!("failed to append commit record: {err}");
            let _ = self.append_record_locked(&JournalRecord::Abort {
                tx_id: tx_id.clone(),
                timestamp_rfc3339: now_rfc3339(),
                reason: reason.clone(),
            });
            let mut message =
                format!("transaction {tx_id} aborted after commit record failure: {reason}");
            if !compensation_errors.is_empty() {
                message.push_str("; compensation errors: ");
                message.push_str(&compensation_errors.join("; "));
            }
            return Err(CoreError::Internal(message));
        }

        Ok(TransactionReceipt {
            tx_id,
            backup_dir,
            files: entries.iter().map(|e| e.target_path.clone()).collect(),
            committed_at_rfc3339,
        })
    }

    /// Roll back `tx_id` byte-identically: restore every pre-existing file from its
    /// content-addressed backup, remove files that did not exist before, and append a
    /// `rollback` record. Calling it again for the same transaction is a safe no-op.
    pub fn rollback(&self, tx_id: &str) -> CoreResult<RollbackOutcome> {
        let _guard = self.lock()?;
        self.rollback_locked(tx_id)
    }

    /// Alias for [`ConfigPatcher::rollback`].
    pub fn undo(&self, tx_id: &str) -> CoreResult<RollbackOutcome> {
        self.rollback(tx_id)
    }

    /// Roll back the most recent committed transaction that has not been undone yet.
    pub fn undo_last(&self) -> CoreResult<RollbackOutcome> {
        let _guard = self.lock()?;
        let records = self.read_journal()?;
        let target = collect_histories(&records)
            .into_iter()
            .rev()
            .find(|(_, history)| history.begin && history.committed && !history.rolled_back)
            .map(|(tx_id, _)| tx_id);
        match target {
            Some(tx_id) => self.rollback_locked(&tx_id),
            None => Err(CoreError::NotFound(
                "no committed transaction is available to undo".into(),
            )),
        }
    }

    /// Return a copy of all journal records currently on disk.
    pub fn journal_records(&self) -> CoreResult<Vec<JournalRecord>> {
        let _guard = self.lock()?;
        self.read_journal()
    }

    /// List transactions in the order they first appeared in the journal.
    pub fn list_transactions(&self) -> CoreResult<Vec<TransactionSummary>> {
        let _guard = self.lock()?;
        let records = self.read_journal()?;
        Ok(collect_histories(&records)
            .into_iter()
            .filter(|(_, history)| history.begin)
            .map(|(tx_id, history)| TransactionSummary {
                tx_id,
                status: history.status(),
                started_at_rfc3339: history.started_at.unwrap_or_default(),
                target_count: history.entries.len(),
            })
            .collect())
    }

    /// Recover transactions that were interrupted after phase 1 (`begin` recorded)
    /// before they reached `commit` or `abort`. Each interrupted transaction is
    /// compensated from its backups, staged temp files are removed, and an `abort`
    /// record is appended.
    pub fn recover_incomplete(&self) -> CoreResult<Vec<String>> {
        let _guard = self.lock()?;
        let records = self.read_journal()?;
        let histories = collect_histories(&records);
        let mut recovered = Vec::new();
        for (tx_id, history) in histories {
            if history.begin && !history.committed && !history.aborted && !history.rolled_back {
                for entry in history.entries.iter().rev() {
                    self.restore_entry(entry)?;
                }
                cleanup_staged(&history.entries);
                self.append_record_locked(&JournalRecord::Abort {
                    tx_id: tx_id.clone(),
                    timestamp_rfc3339: now_rfc3339(),
                    reason: "recovered incomplete transaction after interruption".into(),
                })?;
                recovered.push(tx_id);
            }
        }
        Ok(recovered)
    }

    /// Write a managed file (with `uiflow:managed sha256=...` header) transactionally.
    ///
    /// Refuses to overwrite user-owned files (no managed header). Modified managed
    /// files are also refused unless `allow_modified_overwrite` is true.
    pub fn write_managed_file(
        &self,
        path: impl AsRef<Path>,
        payload: &str,
        allow_modified_overwrite: bool,
    ) -> CoreResult<ManagedWriteOutcome> {
        let path = path.as_ref();
        let existing = match fs::read_to_string(path) {
            Ok(text) => Some(text),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
            Err(err) if err.kind() == std::io::ErrorKind::InvalidData => {
                return Err(CoreError::PolicyDenied(format!(
                    "refusing to overwrite non-UTF-8 file without a uiflow managed header: {}",
                    path.display()
                )));
            }
            Err(err) => return Err(io_context(path, err)),
        };
        let desired = ManagedFile::for_path(payload, path);
        let plan =
            ManagedFile::plan_write(existing.as_deref(), &desired, allow_modified_overwrite)?;
        match plan {
            ManagedPlan::Unchanged { .. } => Ok(ManagedWriteOutcome::Unchanged {
                path: path.to_path_buf(),
            }),
            ManagedPlan::Create { content } => {
                let receipt = self.apply_transaction(&[FileOperation::write(path, content)])?;
                Ok(ManagedWriteOutcome::Written {
                    path: path.to_path_buf(),
                    tx_id: receipt.tx_id,
                    backup_dir: receipt.backup_dir,
                    previous_sha256: None,
                })
            }
            ManagedPlan::Update {
                content,
                previous_sha256,
            } => {
                let receipt = self.apply_transaction(&[FileOperation::write(path, content)])?;
                Ok(ManagedWriteOutcome::Written {
                    path: path.to_path_buf(),
                    tx_id: receipt.tx_id,
                    backup_dir: receipt.backup_dir,
                    previous_sha256: Some(previous_sha256),
                })
            }
        }
    }

    // ---- internal helpers ----

    fn next_tx_id(&self) -> String {
        let pid = std::process::id();
        loop {
            let seq = TX_SEQUENCE.fetch_add(1, Ordering::Relaxed);
            let tx_id = format!("tx-{}-{pid}-{seq}", now_unix_millis());
            if !self.backup_dir(&tx_id).exists() {
                return tx_id;
            }
        }
    }

    fn store_backup(&self, backup_dir: &Path, bytes: &[u8]) -> CoreResult<PathBuf> {
        let digest = sha256_hex(bytes);
        let backup_path = backup_dir.join(format!("{digest}.bak"));
        if !backup_path.exists() {
            write_staged_file(&backup_path, bytes)?;
        }
        Ok(backup_path)
    }

    fn append_record_locked(&self, record: &JournalRecord) -> CoreResult<()> {
        let state_dir = self.state_dir();
        fs::create_dir_all(&state_dir).map_err(|e| io_context(&state_dir, e))?;
        let journal = self.journal_path();
        // Repair a torn trailing line left by a crash during an earlier append so
        // that new records always start on a fresh, parseable line.
        if let Ok(raw) = fs::read(&journal) {
            if !raw.is_empty() && raw.last() != Some(&b'\n') {
                let keep = raw
                    .iter()
                    .rposition(|byte| *byte == b'\n')
                    .map(|idx| idx + 1)
                    .unwrap_or(0);
                let repair = OpenOptions::new()
                    .write(true)
                    .open(&journal)
                    .map_err(|e| io_context(&journal, e))?;
                repair
                    .set_len(keep as u64)
                    .map_err(|e| io_context(&journal, e))?;
                repair.sync_all().map_err(|e| io_context(&journal, e))?;
            }
        }
        let mut line = serde_json::to_string(record)?;
        line.push('\n');
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&journal)
            .map_err(|e| io_context(&journal, e))?;
        file.write_all(line.as_bytes())
            .map_err(|e| io_context(&journal, e))?;
        file.sync_all().map_err(|e| io_context(&journal, e))?;
        Ok(())
    }

    fn read_journal(&self) -> CoreResult<Vec<JournalRecord>> {
        let journal = self.journal_path();
        let raw = match fs::read_to_string(&journal) {
            Ok(text) => text,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(err) => return Err(io_context(&journal, err)),
        };
        let lines: Vec<&str> = raw.lines().filter(|l| !l.trim().is_empty()).collect();
        let mut records = Vec::with_capacity(lines.len());
        for (idx, line) in lines.iter().enumerate() {
            match serde_json::from_str::<JournalRecord>(line) {
                Ok(record) => records.push(record),
                Err(err) => {
                    // A torn final line can happen after a crash mid-append; ignore it.
                    if idx + 1 == lines.len() {
                        break;
                    }
                    return Err(CoreError::Internal(format!(
                        "corrupt journal at line {}: {err}",
                        idx + 1
                    )));
                }
            }
        }
        Ok(records)
    }

    fn rollback_locked(&self, tx_id: &str) -> CoreResult<RollbackOutcome> {
        let records = self.read_journal()?;
        let histories = collect_histories(&records);
        let position = histories
            .iter()
            .position(|(id, _)| id == tx_id)
            .ok_or_else(|| {
                CoreError::NotFound(format!(
                    "transaction '{tx_id}' was not found in the journal"
                ))
            })?;
        let history = &histories[position].1;
        if history.rolled_back {
            return Ok(RollbackOutcome {
                tx_id: tx_id.to_string(),
                restored: Vec::new(),
                removed: Vec::new(),
                already_rolled_back: true,
            });
        }
        if !history.begin {
            return Err(CoreError::NotFound(format!(
                "transaction '{tx_id}' has no begin record"
            )));
        }
        if history.aborted && !history.committed {
            return Err(CoreError::Validation(format!(
                "transaction '{tx_id}' was aborted and compensated; nothing to roll back"
            )));
        }

        // Refuse to clobber newer committed transactions that touched the same paths.
        let target_paths: HashSet<&Path> = history
            .entries
            .iter()
            .map(|entry| entry.target_path.as_path())
            .collect();
        let mut later_conflicts: Vec<PathBuf> = Vec::new();
        for (other_id, other) in histories.iter().skip(position + 1) {
            if other_id == tx_id || !other.begin || !other.committed || other.rolled_back {
                continue;
            }
            for entry in &other.entries {
                if target_paths.contains(entry.target_path.as_path())
                    && !later_conflicts.contains(&entry.target_path)
                {
                    later_conflicts.push(entry.target_path.clone());
                }
            }
        }
        if !later_conflicts.is_empty() {
            let paths = later_conflicts
                .iter()
                .map(|path| path.display().to_string())
                .collect::<Vec<_>>()
                .join(", ");
            return Err(CoreError::Validation(format!(
                "cannot roll back transaction '{tx_id}': newer committed transaction(s) touched {paths}; undo newer transactions first"
            )));
        }

        // For committed transactions, refuse to overwrite files that changed since.
        if history.committed {
            for entry in &history.entries {
                let current = match fs::read(&entry.target_path) {
                    Ok(bytes) => Some(bytes),
                    Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
                    Err(err) => return Err(io_context(&entry.target_path, err)),
                };
                let conflict = match (&entry.new_sha256, current) {
                    (Some(expected), Some(bytes)) => sha256_hex(&bytes) != *expected,
                    (Some(_), None) => true,
                    (None, Some(_)) => true,
                    (None, None) => false,
                };
                if conflict {
                    return Err(CoreError::Validation(format!(
                        "cannot roll back transaction '{tx_id}': {} was modified after the transaction",
                        entry.target_path.display()
                    )));
                }
            }
        }

        let mut outcome = RollbackOutcome {
            tx_id: tx_id.to_string(),
            ..RollbackOutcome::default()
        };
        for entry in history.entries.iter().rev() {
            self.restore_entry(entry)?;
            if entry.existed_before {
                outcome.restored.push(entry.target_path.clone());
            } else if entry.new_sha256.is_some() {
                // Only write operations that created a file need removal; a delete
                // of a missing file is a recorded no-op.
                outcome.removed.push(entry.target_path.clone());
            }
        }
        self.append_record_locked(&JournalRecord::Rollback {
            tx_id: tx_id.to_string(),
            timestamp_rfc3339: now_rfc3339(),
        })?;
        Ok(outcome)
    }

    /// Restore one journal entry to its pre-transaction state, verifying the backup's
    /// SHA-256 before writing it back.
    fn restore_entry(&self, entry: &JournalEntry) -> CoreResult<()> {
        if entry.existed_before {
            let backup_path = entry.backup_path.as_ref().ok_or_else(|| {
                CoreError::Internal(format!(
                    "missing backup path for {}",
                    entry.target_path.display()
                ))
            })?;
            let expected = entry.original_sha256.as_ref().ok_or_else(|| {
                CoreError::Internal(format!(
                    "missing original digest for {}",
                    entry.target_path.display()
                ))
            })?;
            let bytes = fs::read(backup_path).map_err(|e| io_context(backup_path, e))?;
            let actual = sha256_hex(&bytes);
            if &actual != expected {
                return Err(CoreError::DigestMismatch {
                    expected: expected.clone(),
                    actual,
                });
            }
            super::atomic::atomic_write(
                &entry.target_path,
                &bytes,
                self.rename_retries,
                self.rename_base_delay_ms,
            )?;
        } else if entry.new_sha256.is_some() {
            // The transaction created this file; remove it to restore absence.
            remove_with_retry(
                &entry.target_path,
                self.rename_retries,
                self.rename_base_delay_ms,
            )?;
            fsync_parent_dir(&entry.target_path);
        }
        // A delete of a file that did not exist before has nothing to restore.
        if let Some(staged) = &entry.staged_path {
            let _ = fs::remove_file(staged);
        }
        Ok(())
    }
}

fn cleanup_staged(entries: &[JournalEntry]) {
    for entry in entries {
        if let Some(staged) = &entry.staged_path {
            let _ = fs::remove_file(staged);
        }
    }
}

fn collect_histories(records: &[JournalRecord]) -> Vec<(String, TxHistory)> {
    let mut order: Vec<String> = Vec::new();
    let mut map: HashMap<String, TxHistory> = HashMap::new();
    for record in records {
        match record {
            JournalRecord::Begin {
                tx_id,
                timestamp_rfc3339,
                entries,
            } => {
                let history = map.entry(tx_id.clone()).or_insert_with(|| {
                    order.push(tx_id.clone());
                    TxHistory::default()
                });
                history.entries = entries.clone();
                history.begin = true;
                if history.started_at.is_none() {
                    history.started_at = Some(timestamp_rfc3339.clone());
                }
            }
            JournalRecord::Commit { tx_id, .. } => {
                if let Some(history) = map.get_mut(tx_id) {
                    history.committed = true;
                }
            }
            JournalRecord::Abort { tx_id, .. } => {
                if let Some(history) = map.get_mut(tx_id) {
                    history.aborted = true;
                }
            }
            JournalRecord::Rollback { tx_id, .. } => {
                if let Some(history) = map.get_mut(tx_id) {
                    history.rolled_back = true;
                }
            }
        }
    }
    order
        .into_iter()
        .filter_map(|tx_id| map.remove(&tx_id).map(|history| (tx_id, history)))
        .collect()
}
