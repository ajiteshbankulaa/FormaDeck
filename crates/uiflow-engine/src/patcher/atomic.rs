//! Durable file primitives: staged temp-file writes, fsync, and cross-OS rename
//! with Windows share-lock retry backoff.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use uiflow_core::CoreResult;

use crate::util::{io_context, now_unix_millis};

static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// Maximum exponential-backoff delay for a single retry attempt.
const MAX_BACKOFF_MS: u64 = 1_000;

/// Build a unique temporary path next to `target` so the final rename stays on the
/// same filesystem.
pub(crate) fn unique_temp_path(target: &Path) -> PathBuf {
    let parent = target.parent().unwrap_or_else(|| Path::new("."));
    let file_name = target
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("file");
    let seq = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    parent.join(format!(
        ".{file_name}.uiflow-{pid}-{}-{seq}.tmp",
        now_unix_millis()
    ))
}

/// Best-effort fsync of the parent directory (no-op on platforms where opening a
/// directory for sync is unsupported).
pub(crate) fn fsync_parent_dir(path: &Path) {
    #[cfg(unix)]
    {
        if let Some(parent) = path.parent() {
            if let Ok(dir) = fs::File::open(parent) {
                let _ = dir.sync_all();
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
}

/// Create a new file at `path` with `bytes`, fsync its contents, and return.
///
/// The file must not already exist (`create_new`). On failure any partially created
/// file is removed.
pub(crate) fn write_staged_file(path: &Path, bytes: &[u8]) -> CoreResult<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| io_context(parent, e))?;
        }
    }
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|e| io_context(path, e))?;
    if let Err(err) = file.write_all(bytes).and_then(|()| file.sync_all()) {
        drop(file);
        let _ = fs::remove_file(path);
        return Err(io_context(path, err));
    }
    Ok(())
}

/// Exponential backoff delay for a retry attempt (`attempt` starts at 0).
pub(crate) fn backoff_delay(base_delay_ms: u64, attempt: u32) -> Duration {
    let shift = attempt.min(7);
    let delay_ms = base_delay_ms
        .saturating_mul(1u64 << shift)
        .min(MAX_BACKOFF_MS);
    Duration::from_millis(delay_ms)
}

/// Decide whether an OS error from a rename/remove can be transient (for example a
/// Windows sharing violation while another process holds the file open).
fn is_retryable_fs_error(err: &std::io::Error) -> bool {
    if err.kind() == std::io::ErrorKind::Interrupted {
        return true;
    }
    #[cfg(windows)]
    {
        // ERROR_ACCESS_DENIED (5), ERROR_SHARING_VIOLATION (32), ERROR_LOCK_VIOLATION (33)
        if matches!(err.raw_os_error(), Some(5 | 32 | 33)) {
            return true;
        }
    }
    false
}

/// Rename `from` over `to` with retry + exponential backoff on transient OS errors.
pub(crate) fn rename_with_retry(
    from: &Path,
    to: &Path,
    retries: u32,
    base_delay_ms: u64,
) -> CoreResult<()> {
    let mut attempt = 0u32;
    loop {
        match fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(err) if attempt < retries && is_retryable_fs_error(&err) => {
                std::thread::sleep(backoff_delay(base_delay_ms, attempt));
                attempt += 1;
            }
            Err(err) => return Err(io_context(to, err)),
        }
    }
}

/// Remove a file with the same retry policy as [`rename_with_retry`]. A missing file
/// is treated as success.
pub(crate) fn remove_with_retry(path: &Path, retries: u32, base_delay_ms: u64) -> CoreResult<()> {
    let mut attempt = 0u32;
    loop {
        match fs::remove_file(path) {
            Ok(()) => return Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(err) if attempt < retries && is_retryable_fs_error(&err) => {
                std::thread::sleep(backoff_delay(base_delay_ms, attempt));
                attempt += 1;
            }
            Err(err) => return Err(io_context(path, err)),
        }
    }
}

/// Atomically replace `path` with `bytes`: stage a temp file in the same directory,
/// fsync it, rename it over the target (retrying transient share-lock errors), then
/// fsync the parent directory.
pub fn atomic_write(path: &Path, bytes: &[u8], retries: u32, base_delay_ms: u64) -> CoreResult<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| io_context(parent, e))?;
        }
    }
    let staged = unique_temp_path(path);
    write_staged_file(&staged, bytes)?;
    match rename_with_retry(&staged, path, retries, base_delay_ms) {
        Ok(()) => {
            fsync_parent_dir(path);
            Ok(())
        }
        Err(err) => {
            let _ = fs::remove_file(&staged);
            Err(err)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_grows_and_caps() {
        let a = backoff_delay(10, 0);
        let b = backoff_delay(10, 1);
        let c = backoff_delay(10, 2);
        assert_eq!(a, Duration::from_millis(10));
        assert_eq!(b, Duration::from_millis(20));
        assert_eq!(c, Duration::from_millis(40));
        assert!(backoff_delay(10, 20) <= Duration::from_millis(MAX_BACKOFF_MS));
    }

    #[test]
    fn atomic_write_creates_and_replaces_files() {
        let dir = std::env::temp_dir().join(format!(
            "uiflow-atomic-test-{}-{}",
            std::process::id(),
            now_unix_millis()
        ));
        let target = dir.join("nested").join("file.txt");
        atomic_write(&target, b"first", 1, 1).expect("first write");
        assert_eq!(fs::read(&target).expect("read"), b"first");
        atomic_write(&target, b"second", 1, 1).expect("second write");
        assert_eq!(fs::read(&target).expect("read"), b"second");
        let leftovers: Vec<_> = fs::read_dir(target.parent().expect("parent"))
            .expect("list")
            .filter_map(Result::ok)
            .filter(|e| e.file_name().to_string_lossy().contains(".uiflow-"))
            .collect();
        assert!(leftovers.is_empty(), "temp files must be cleaned up");
        let _ = fs::remove_dir_all(&dir);
    }
}
