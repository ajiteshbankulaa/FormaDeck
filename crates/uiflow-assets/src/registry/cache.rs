//! ETag index cache: in-memory and persistent on-disk implementations.

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::RwLock;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use uiflow_core::{sha256_hex, RegistryIndex};

use crate::error::AssetsResult;

/// Cache entry pairing a registry index with its HTTP validators.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CachedIndex {
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub fetched_at_unix: u64,
    pub index: RegistryIndex,
}

/// Persistent cache for `registry.v1.json` fetches keyed by registry URL.
pub trait IndexCache: Send + Sync + fmt::Debug {
    fn get(&self, key: &str) -> Option<CachedIndex>;
    fn put(&self, key: &str, entry: CachedIndex);
    fn remove(&self, key: &str);
}

/// Process-local ETag cache (default for [`StaticRegistryClient`](super::StaticRegistryClient)).
#[derive(Debug, Default)]
pub struct MemoryIndexCache {
    entries: RwLock<BTreeMap<String, CachedIndex>>,
}

impl MemoryIndexCache {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.entries.read().map(|g| g.len()).unwrap_or(0)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl IndexCache for MemoryIndexCache {
    fn get(&self, key: &str) -> Option<CachedIndex> {
        self.entries
            .read()
            .ok()
            .and_then(|guard| guard.get(key).cloned())
    }

    fn put(&self, key: &str, entry: CachedIndex) {
        if let Ok(mut guard) = self.entries.write() {
            guard.insert(key.to_string(), entry);
        }
    }

    fn remove(&self, key: &str) {
        if let Ok(mut guard) = self.entries.write() {
            guard.remove(key);
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
struct StoredIndex {
    key_sha256: String,
    etag: Option<String>,
    last_modified: Option<String>,
    fetched_at_unix: u64,
    index: RegistryIndex,
}

/// On-disk ETag cache. Each registry index is stored as
/// `<cache_dir>/<sha256(cache_key)>.json` using an atomic temp-file rename.
#[derive(Debug, Clone)]
pub struct FileIndexCache {
    dir: PathBuf,
}

impl FileIndexCache {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// File path backing `key`.
    pub fn entry_path(&self, key: &str) -> PathBuf {
        self.dir.join(format!("{}.json", sha256_hex(key.as_bytes())))
    }
}

impl IndexCache for FileIndexCache {
    fn get(&self, key: &str) -> Option<CachedIndex> {
        let path = self.entry_path(key);
        let raw = fs::read(&path).ok()?;
        let stored: StoredIndex = serde_json::from_slice(&raw).ok()?;
        if stored.key_sha256 != sha256_hex(key.as_bytes()) {
            return None;
        }
        Some(CachedIndex {
            etag: stored.etag,
            last_modified: stored.last_modified,
            fetched_at_unix: stored.fetched_at_unix,
            index: stored.index,
        })
    }

    fn put(&self, key: &str, entry: CachedIndex) {
        let _ = self.try_put(key, &entry);
    }

    fn remove(&self, key: &str) {
        let _ = fs::remove_file(self.entry_path(key));
    }
}

impl FileIndexCache {
    fn try_put(&self, key: &str, entry: &CachedIndex) -> AssetsResult<()> {
        fs::create_dir_all(&self.dir)?;
        let key_hash = sha256_hex(key.as_bytes());
        let stored = StoredIndex {
            key_sha256: key_hash.clone(),
            etag: entry.etag.clone(),
            last_modified: entry.last_modified.clone(),
            fetched_at_unix: entry.fetched_at_unix,
            index: entry.index.clone(),
        };
        let bytes = serde_json::to_vec_pretty(&stored)?;
        let target = self.dir.join(format!("{key_hash}.json"));
        let temp = self.dir.join(format!("{key_hash}.json.tmp"));
        fs::write(&temp, bytes)?;
        if fs::rename(&temp, &target).is_err() {
            let _ = fs::remove_file(&target);
            fs::rename(&temp, &target)?;
        }
        Ok(())
    }
}

pub(crate) fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}
