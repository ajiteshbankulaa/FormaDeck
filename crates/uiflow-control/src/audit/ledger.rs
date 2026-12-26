//! Append-only SHA-256 hash-chained `ledger.jsonl` implementation.

use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

/// Process-wide serialization lock so multiple `HashChainedLedger` instances
/// pointing at the same file never interleave sequence numbers or hashes.
fn process_append_lock() -> &'static Mutex<()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
}

use serde::{Deserialize, Serialize};
use uiflow_core::{
    verify_audit_chain, AuditEntry, AuditSink, BoxFuture, CoreError, CoreResult, GENESIS_HASH,
};

/// Verification summary for a ledger file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChainStatus {
    pub entries: u64,
    pub head_hash: String,
}

#[derive(Debug)]
struct LedgerHead {
    next_seq: u64,
    last_hash: String,
}

/// File-backed hash-chained audit sink. Each appended entry includes the
/// previous entry hash, forming a tamper-evident chain.
#[derive(Debug)]
pub struct HashChainedLedger {
    path: PathBuf,
    head: Mutex<LedgerHead>,
}

impl HashChainedLedger {
    /// Open (or create) a ledger file. An existing chain is verified before
    /// any append is accepted, so a corrupted file cannot be extended.
    pub fn open(path: impl Into<PathBuf>) -> CoreResult<Self> {
        let path = path.into();
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }
        let entries = read_entries(&path)?;
        verify_audit_chain(&entries)?;
        let head = LedgerHead {
            next_seq: entries.len() as u64,
            last_hash: entries
                .last()
                .map(|entry| entry.entry_hash.clone())
                .unwrap_or_else(|| GENESIS_HASH.to_string()),
        };
        Ok(Self {
            path,
            head: Mutex::new(head),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Append an entry, assigning sequence number, `prev_hash`, and `entry_hash`.
    ///
    /// Synchronizes against other `HashChainedLedger` handles in the same
    /// process by checking the on-disk tail under a process-wide mutex.
    pub fn append_entry(&self, mut entry: AuditEntry) -> CoreResult<AuditEntry> {
        let _global_guard = process_append_lock()
            .lock()
            .map_err(|_| CoreError::Internal("global ledger mutex poisoned".into()))?;
        let mut head = self
            .head
            .lock()
            .map_err(|_| CoreError::Internal("ledger mutex poisoned".into()))?;
        let existing = read_entries(&self.path)?;
        if existing.len() as u64 > head.next_seq {
            verify_audit_chain(&existing)?;
            head.next_seq = existing.len() as u64;
            head.last_hash = existing
                .last()
                .map(|item| item.entry_hash.clone())
                .unwrap_or_else(|| GENESIS_HASH.to_string());
        }
        entry.finalize(head.next_seq, head.last_hash.clone())?;
        let mut file = OpenOptions::new().create(true).append(true).open(&self.path)?;
        let line = serde_json::to_string(&entry)?;
        writeln!(file, "{line}")?;
        file.flush()?;
        file.sync_data()?;
        head.next_seq += 1;
        head.last_hash = entry.entry_hash.clone();
        Ok(entry)
    }

    pub fn latest_hash(&self) -> CoreResult<String> {
        let head = self
            .head
            .lock()
            .map_err(|_| CoreError::Internal("ledger mutex poisoned".into()))?;
        Ok(head.last_hash.clone())
    }

    /// Read every entry currently stored in the ledger.
    pub fn entries(&self) -> CoreResult<Vec<AuditEntry>> {
        read_entries(&self.path)
    }

    /// Re-read the ledger from disk and verify the full hash chain.
    pub fn verify_chain(&self) -> CoreResult<ChainStatus> {
        verify_chain(&self.path)
    }
}

impl AuditSink for HashChainedLedger {
    fn append(&self, entry: AuditEntry) -> BoxFuture<'_, CoreResult<AuditEntry>> {
        Box::pin(async move { HashChainedLedger::append_entry(self, entry) })
    }

    fn latest_hash(&self) -> BoxFuture<'_, CoreResult<String>> {
        Box::pin(async move { HashChainedLedger::latest_hash(self) })
    }

    fn verify_integrity(&self) -> BoxFuture<'_, CoreResult<()>> {
        Box::pin(async move { self.verify_chain().map(|_| ()) })
    }
}

fn read_entries(path: &Path) -> CoreResult<Vec<AuditEntry>> {
    if !path.exists() {
        return Ok(Vec::new());
    }
    let file = File::open(path)?;
    let reader = BufReader::new(file);
    let mut entries = Vec::new();
    for (index, line) in reader.lines().enumerate() {
        let line = line?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let entry: AuditEntry = serde_json::from_str(trimmed).map_err(|err| {
            CoreError::AuditChainBroken(format!("ledger line {} is not a valid audit entry: {err}", index + 1))
        })?;
        entries.push(entry);
    }
    Ok(entries)
}

/// Verify a `ledger.jsonl` file from genesis. An absent file is an empty,
/// valid chain. Any modified, reordered, or malformed line fails verification.
pub fn verify_chain(path: impl AsRef<Path>) -> CoreResult<ChainStatus> {
    let entries = read_entries(path.as_ref())?;
    verify_audit_chain(&entries)?;
    let head_hash = entries
        .last()
        .map(|entry| entry.entry_hash.clone())
        .unwrap_or_else(|| GENESIS_HASH.to_string());
    Ok(ChainStatus {
        entries: entries.len() as u64,
        head_hash,
    })
}
