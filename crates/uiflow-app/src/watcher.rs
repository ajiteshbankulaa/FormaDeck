//! Self-write suppression table and polling filesystem watcher.
//!
//! The daemon writes config files on behalf of users; the watcher must not
//! echo those writes back as external changes. Every self-write is recorded as
//! `(normalized path, sha256, 2s TTL)` and consumed once by the next scan that
//! observes the same digest. Deletions use a sentinel digest.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use uiflow_core::sha256_hex;

/// How long a self-write entry stays valid.
pub const SELF_WRITE_TTL: Duration = Duration::from_secs(2);

/// Sentinel digest recorded when the daemon itself deletes a tracked file.
pub const DELETED_DIGEST: &str = "<deleted>";

/// Normalize a path for suppression-table keys.
///
/// Removes `.` components and resolves `..` lexically. On Windows the key is
/// lowercased with backslash separators so differently-cased spellings of the
/// same path match. The result is a lookup key only; it is never opened.
pub fn normalize_key(path: &Path) -> PathBuf {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(path))
            .unwrap_or_else(|_| path.to_path_buf())
    };
    let mut normalized = PathBuf::new();
    for component in absolute.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                normalized.pop();
            }
            other => normalized.push(other.as_os_str()),
        }
    }
    #[cfg(windows)]
    {
        let text = normalized.to_string_lossy().replace('/', "\\").to_ascii_lowercase();
        PathBuf::from(text)
    }
    #[cfg(not(windows))]
    {
        normalized
    }
}

#[derive(Debug, Clone)]
struct SuppressionEntry {
    sha256: String,
    expires_at: Instant,
}

/// Thread-safe self-write suppression table.
#[derive(Debug, Default)]
pub struct SelfWriteTable {
    entries: Mutex<HashMap<PathBuf, Vec<SuppressionEntry>>>,
    absorbed: AtomicU64,
}

impl SelfWriteTable {
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<PathBuf, Vec<SuppressionEntry>>> {
        self.entries.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Record a self-write with the default TTL starting now. Returns the content digest.
    pub fn record_write(&self, path: &Path, bytes: &[u8]) -> String {
        self.record_write_at(path, bytes, Instant::now(), SELF_WRITE_TTL)
    }

    /// Record a self-write with an explicit clock and TTL (deterministic tests).
    pub fn record_write_at(&self, path: &Path, bytes: &[u8], now: Instant, ttl: Duration) -> String {
        let digest = sha256_hex(bytes);
        self.record_digest_at(path, &digest, now, ttl);
        digest
    }

    /// Record a self-delete with the default TTL starting now.
    pub fn record_delete(&self, path: &Path) {
        self.record_delete_at(path, Instant::now(), SELF_WRITE_TTL);
    }

    /// Record a self-delete with an explicit clock and TTL.
    pub fn record_delete_at(&self, path: &Path, now: Instant, ttl: Duration) {
        self.record_digest_at(path, DELETED_DIGEST, now, ttl);
    }

    /// Record an arbitrary digest (for example a precomputed sha256) with an explicit clock.
    pub fn record_digest_at(&self, path: &Path, sha256: &str, now: Instant, ttl: Duration) {
        let key = normalize_key(path);
        let mut guard = self.lock();
        let entries = guard.entry(key).or_default();
        entries.retain(|entry| entry.expires_at > now);
        entries.push(SuppressionEntry {
            sha256: sha256.to_string(),
            expires_at: now + ttl,
        });
    }

    /// Record an arbitrary digest with the default TTL starting now.
    pub fn record_digest(&self, path: &Path, sha256: &str) {
        self.record_digest_at(path, sha256, Instant::now(), SELF_WRITE_TTL);
    }

    /// Return true and consume the entry when `(path, sha256)` is suppressed at `now`.
    pub fn check_and_consume_at(&self, path: &Path, sha256: &str, now: Instant) -> bool {
        let key = normalize_key(path);
        let mut guard = self.lock();
        let Some(entries) = guard.get_mut(&key) else {
            return false;
        };
        entries.retain(|entry| entry.expires_at > now);
        let matched = entries
            .iter()
            .position(|entry| entry.sha256 == sha256)
            .map(|index| entries.remove(index));
        let consumed = matched.is_some();
        if entries.is_empty() {
            guard.remove(&key);
        }
        if consumed {
            self.absorbed.fetch_add(1, Ordering::SeqCst);
        }
        consumed
    }

    /// Check and consume using the current clock.
    pub fn check_and_consume(&self, path: &Path, sha256: &str) -> bool {
        self.check_and_consume_at(path, sha256, Instant::now())
    }

    /// True when `(path, sha256)` is currently suppressed, without consuming it.
    pub fn is_suppressed(&self, path: &Path, sha256: &str) -> bool {
        let now = Instant::now();
        let key = normalize_key(path);
        let mut guard = self.lock();
        let Some(entries) = guard.get_mut(&key) else {
            return false;
        };
        entries.retain(|entry| entry.expires_at > now);
        let present = entries.iter().any(|entry| entry.sha256 == sha256);
        if entries.is_empty() {
            guard.remove(&key);
        }
        present
    }

    /// Drop expired entries.
    pub fn prune(&self, now: Instant) {
        let mut guard = self.lock();
        guard.retain(|_, entries| {
            entries.retain(|entry| entry.expires_at > now);
            !entries.is_empty()
        });
    }

    /// Number of live suppression entries.
    pub fn len(&self) -> usize {
        self.prune(Instant::now());
        self.lock().values().map(Vec::len).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Total number of watcher events absorbed by the table.
    pub fn absorbed(&self) -> u64 {
        self.absorbed.load(Ordering::SeqCst)
    }

    /// Forget every entry and reset the absorbed counter.
    pub fn clear(&self) {
        self.lock().clear();
        self.absorbed.store(0, Ordering::SeqCst);
    }
}

/// Kind of filesystem change observed for a tracked path.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FsChangeKind {
    Created,
    Modified,
    Deleted,
}

/// One unsuppressed filesystem change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FsChange {
    pub path: PathBuf,
    pub kind: FsChangeKind,
    pub sha256: Option<String>,
}

fn file_digest(path: &Path) -> Option<String> {
    let metadata = fs::symlink_metadata(path).ok()?;
    if !metadata.file_type().is_file() {
        return None;
    }
    fs::read(path).ok().map(|bytes| sha256_hex(&bytes))
}

/// Polling watcher over an explicit set of tracked files.
#[derive(Debug, Default)]
pub struct FsWatcher {
    baseline: BTreeMap<PathBuf, Option<String>>,
}

impl FsWatcher {
    pub fn new() -> Self {
        Self::default()
    }

    /// Track `path`, resetting its baseline to the current on-disk state.
    pub fn track(&mut self, path: impl Into<PathBuf>) {
        let path = path.into();
        let digest = file_digest(&path);
        self.baseline.insert(path, digest);
    }

    /// Track `path` only when it is not already tracked (keeps the older baseline).
    pub fn track_if_absent(&mut self, path: impl Into<PathBuf>) {
        let path = path.into();
        self.baseline.entry(path).or_insert_with_key(|p| file_digest(p));
    }

    pub fn untrack(&mut self, path: &Path) {
        self.baseline.remove(path);
    }

    pub fn is_tracked(&self, path: &Path) -> bool {
        self.baseline.contains_key(path)
    }

    pub fn tracked(&self) -> Vec<PathBuf> {
        self.baseline.keys().cloned().collect()
    }

    /// Compare every tracked path against its baseline.
    ///
    /// Changes whose digest is suppressed by `suppression` update the baseline
    /// but are not returned.
    pub fn scan(&mut self, suppression: &SelfWriteTable, now: Instant) -> Vec<FsChange> {
        suppression.prune(now);
        let mut changes = Vec::new();
        for (path, previous) in self.baseline.iter_mut() {
            let current = file_digest(path);
            if *previous == current {
                continue;
            }
            let kind = match (&*previous, &current) {
                (None, Some(_)) => FsChangeKind::Created,
                (Some(_), Some(_)) => FsChangeKind::Modified,
                (Some(_), None) => FsChangeKind::Deleted,
                (None, None) => continue,
            };
            let suppression_digest = match &current {
                Some(digest) => digest.clone(),
                None => DELETED_DIGEST.to_string(),
            };
            let suppressed = suppression.check_and_consume_at(path, &suppression_digest, now);
            *previous = current.clone();
            if !suppressed {
                changes.push(FsChange {
                    path: path.clone(),
                    kind,
                    sha256: current,
                });
            }
        }
        changes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "uiflow-watcher-test-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    #[test]
    fn suppression_entries_expire_after_ttl_and_consume_once() {
        let table = SelfWriteTable::new();
        let now = Instant::now();
        let path = Path::new("/tmp/uiflow-demo/config.toml");
        let digest = table.record_write_at(path, b"hello", now, Duration::from_secs(2));

        // Wrong digest never matches.
        assert!(!table.check_and_consume_at(path, "deadbeef", now));
        // Exact (path, digest) matches once.
        assert!(table.check_and_consume_at(path, &digest, now + Duration::from_millis(500)));
        assert!(!table.check_and_consume_at(path, &digest, now + Duration::from_millis(500)));

        // After the 2s TTL the entry no longer matches.
        let digest2 = table.record_write_at(path, b"world", now, SELF_WRITE_TTL);
        assert!(!table.check_and_consume_at(path, &digest2, now + Duration::from_millis(2001)));
        assert_eq!(table.len(), 0);
    }

    #[test]
    fn normalized_paths_match_dot_segments_and_separators() {
        let table = SelfWriteTable::new();
        let now = Instant::now();
        let a = Path::new("/tmp/./uiflow-demo/../uiflow-demo/config.toml");
        let b = Path::new("/tmp/uiflow-demo/config.toml");
        let digest = table.record_write_at(a, b"data", now, SELF_WRITE_TTL);
        assert!(table.check_and_consume_at(b, &digest, now));
        assert_eq!(table.absorbed(), 1);
    }

    #[test]
    fn watcher_emits_external_changes_and_absorbs_self_writes() {
        let dir = temp_dir("scan");
        let config = dir.join("config.toml");
        let watcher_path = dir.join("new.toml");
        let mut watcher = FsWatcher::new();
        let table = SelfWriteTable::new();
        let now = Instant::now();

        watcher.track(&config);
        watcher.track(&watcher_path);
        assert!(watcher.scan(&table, now).is_empty());

        // External create + external modification are reported.
        fs::write(&config, b"font-size = 12\n").expect("write config");
        let changes = watcher.scan(&table, now);
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].path, config);
        assert_eq!(changes[0].kind, FsChangeKind::Created);

        // Self-write is absorbed once.
        let bytes = b"font-size = 14\n";
        fs::write(&config, bytes).expect("self write");
        table.record_write_at(&config, bytes, now, SELF_WRITE_TTL);
        assert!(watcher.scan(&table, now).is_empty());
        assert_eq!(table.absorbed(), 1);

        // External modification after that is reported as Modified.
        fs::write(&config, b"font-size = 16\n").expect("external write");
        let changes = watcher.scan(&table, now);
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].kind, FsChangeKind::Modified);

        // External create of a previously missing tracked file is reported.
        fs::write(&watcher_path, b"child").expect("create watcher path");
        let changes = watcher.scan(&table, now);
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].path, watcher_path);
        assert_eq!(changes[0].kind, FsChangeKind::Created);

        // Self-delete is absorbed; external delete is reported.
        fs::remove_file(&watcher_path).expect("self delete");
        table.record_delete_at(&watcher_path, now, SELF_WRITE_TTL);
        assert!(watcher.scan(&table, now).is_empty());
        assert_eq!(table.absorbed(), 2);
        fs::write(&watcher_path, b"again").expect("recreate watcher path");
        let changes = watcher.scan(&table, now);
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].kind, FsChangeKind::Created);
        fs::remove_file(&watcher_path).expect("external delete of watcher path");
        let changes = watcher.scan(&table, now);
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].kind, FsChangeKind::Deleted);

        fs::remove_file(&config).expect("external delete");
        let changes = watcher.scan(&table, now);
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].kind, FsChangeKind::Deleted);
        assert_eq!(changes[0].sha256, None);

        let _ = fs::remove_dir_all(&dir);
    }
}
