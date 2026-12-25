//! Safe ZIP archive validation and extraction for verified registry packages.
//!
//! All entries are validated before any file is written: zip-slip traversal,
//! absolute paths, backslashes, symlinks, special file types, encrypted entries,
//! duplicate names, executable/script extensions, and expansion limits are rejected.

use std::collections::BTreeSet;
use std::fs::{self, OpenOptions};
use std::io::{self, Cursor, Read, Write};
use std::path::{Path, PathBuf};

use zip::ZipArchive;

use crate::error::{AssetsError, AssetsResult};
use crate::importers::media::MAX_PACK_BYTES;
use crate::paths::ensure_safe_relative_path;

/// Maximum number of entries accepted in a single package archive.
pub const MAX_ARCHIVE_ENTRIES: usize = 512;

/// File extensions rejected anywhere in an archive (case-insensitive).
/// Covers executable scripts, native libraries, bytecode, and shortcut formats.
pub const FORBIDDEN_EXTENSIONS: &[&str] = &[
    "sh", "bash", "zsh", "fish", "ksh", "csh", "ps1", "psm1", "psd1", "bat", "exe", "dll",
    "so", "dylib", "sys", "drv", "ocx", "elf", "js", "mjs", "cjs", "py", "pyc", "pyo", "pyd",
    "rb", "pl", "pm", "php", "phar", "lua", "tcl", "wasm", "cmd", "com", "scr", "msi", "msc",
    "cpl", "vbs", "vbe", "jse", "wsf", "hta", "pif", "scf", "reg", "inf", "jar", "war", "class",
    "node", "jsp", "cgi", "lnk", "url", "desktop", "appimage", "apk", "deb", "rpm", "dmg", "pkg",
    "action", "command", "workflow", "scpt", "applescript",
];

fn archive_error(reason: impl Into<String>) -> AssetsError {
    AssetsError::Archive {
        reason: reason.into(),
    }
}

/// Limits applied to package archives and their extracted payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchiveLimits {
    /// Maximum compressed archive size in bytes (default 15 MiB).
    pub max_archive_bytes: u64,
    /// Maximum number of entries (files plus directories).
    pub max_entries: usize,
    /// Maximum total uncompressed bytes across all files (default 15 MiB).
    pub max_total_uncompressed_bytes: u64,
    /// Maximum uncompressed bytes for a single file (default 15 MiB).
    pub max_entry_bytes: u64,
}

impl Default for ArchiveLimits {
    fn default() -> Self {
        Self {
            max_archive_bytes: MAX_PACK_BYTES,
            max_entries: MAX_ARCHIVE_ENTRIES,
            max_total_uncompressed_bytes: MAX_PACK_BYTES,
            max_entry_bytes: MAX_PACK_BYTES,
        }
    }
}

impl ArchiveLimits {
    pub fn standard() -> Self {
        Self::default()
    }
}

/// One entry written during extraction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtractedEntry {
    /// Normalized forward-slash path relative to the destination directory.
    pub path: String,
    /// Uncompressed byte count (0 for directories).
    pub bytes: u64,
    pub is_dir: bool,
}

/// Summary of a completed extraction.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ExtractionReport {
    pub entries: Vec<ExtractedEntry>,
    pub total_bytes: u64,
    pub files: usize,
    pub directories: usize,
}

/// True when the final path component carries a forbidden executable/script extension.
///
/// Also rejects versioned shared objects such as `libevil.so.1`.
pub fn has_forbidden_extension(name: &str) -> bool {
    let final_component = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let lower = final_component.to_ascii_lowercase();
    let trimmed = lower.trim_end_matches('.');
    if let Some((_, ext)) = trimmed.rsplit_once('.') {
        if !ext.is_empty() && FORBIDDEN_EXTENSIONS.contains(&ext) {
            return true;
        }
    }
    if let Some((stem, version)) = trimmed.rsplit_once(".so.") {
        if !stem.is_empty()
            && !version.is_empty()
            && version
                .split('.')
                .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
        {
            return true;
        }
    }
    false
}

/// True when the leading bytes identify an executable binary or script shebang.
pub(crate) fn has_forbidden_magic(prefix: &[u8]) -> bool {
    prefix.starts_with(b"#!")
        || prefix.starts_with(b"MZ")
        || prefix.starts_with(b"\x7fELF")
        || prefix.starts_with(b"\0asm")
        || matches!(
            prefix,
            [0xfe, 0xed, 0xfa, 0xce]
                | [0xce, 0xfa, 0xed, 0xfe]
                | [0xfe, 0xed, 0xfa, 0xcf]
                | [0xcf, 0xfa, 0xed, 0xfe]
                | [0xca, 0xfe, 0xba, 0xbe]
        )
}

fn validate_entry_path(name: &str, is_dir: bool) -> AssetsResult<PathBuf> {
    let trimmed = if is_dir {
        name.strip_suffix('/').unwrap_or(name)
    } else {
        name
    };
    if trimmed.is_empty() {
        return Err(AssetsError::UnsafePath(name.to_string()));
    }
    ensure_safe_relative_path(trimmed)
}

struct ValidatedEntry {
    index: usize,
    path: PathBuf,
    display: String,
    is_dir: bool,
    size: u64,
}

fn validate_destination(dest_dir: &Path) -> AssetsResult<()> {
    if dest_dir.exists() {
        if !dest_dir.is_dir() {
            return Err(archive_error(format!(
                "destination '{}' exists and is not a directory",
                dest_dir.display()
            )));
        }
        let mut entries = fs::read_dir(dest_dir)?;
        if entries.next().is_some() {
            return Err(archive_error(format!(
                "destination '{}' must be empty before extraction",
                dest_dir.display()
            )));
        }
    }
    Ok(())
}

/// Validate every entry of a ZIP archive without writing anything to disk.
fn validate_archive(
    archive: &mut ZipArchive<Cursor<&[u8]>>,
    limits: &ArchiveLimits,
) -> AssetsResult<Vec<ValidatedEntry>> {
    let len = archive.len();
    if len == 0 {
        return Err(archive_error("ZIP archive contains no entries"));
    }
    if len > limits.max_entries {
        return Err(AssetsError::LimitExceeded(format!(
            "archive has {len} entries, above the {} entry limit",
            limits.max_entries
        )));
    }
    let mut validated: Vec<ValidatedEntry> = Vec::with_capacity(len);
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut declared_total: u64 = 0;
    for index in 0..len {
        let file = archive
            .by_index(index)
            .map_err(|e| archive_error(format!("cannot read ZIP entry {index}: {e}")))?;
        let raw_name = file.name().to_string();
        let is_dir = file.is_dir();
        let mut file = file;
        if file.encrypted() {
            return Err(AssetsError::ForbiddenFile {
                path: raw_name,
                reason: "encrypted archive entries are not allowed".to_string(),
            });
        }
        if file.is_symlink() {
            return Err(AssetsError::ForbiddenFile {
                path: raw_name,
                reason: "symlinks are not allowed in packages".to_string(),
            });
        }
        if let Some(mode) = file.unix_mode() {
            let file_type = mode & 0o170000;
            if file_type == 0o120000 {
                return Err(AssetsError::ForbiddenFile {
                    path: raw_name,
                    reason: "symlinks are not allowed in packages".to_string(),
                });
            }
            if file_type != 0 && file_type != 0o100000 && file_type != 0o040000 {
                return Err(AssetsError::ForbiddenFile {
                    path: raw_name,
                    reason: "special file types (devices, sockets, FIFOs) are not allowed".to_string(),
                });
            }
            if !is_dir && mode & 0o111 != 0 {
                return Err(AssetsError::ForbiddenFile {
                    path: raw_name,
                    reason: "executable file permissions are not allowed in packages".to_string(),
                });
            }
        }
        let path = validate_entry_path(&raw_name, is_dir)?;
        let display = path
            .iter()
            .map(|part| part.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("/");
        if !is_dir && has_forbidden_extension(&display) {
            return Err(AssetsError::ForbiddenFile {
                path: display,
                reason: "executable and script file extensions are not allowed in packages".to_string(),
            });
        }
        if !is_dir {
            let mut prefix = [0u8; 4];
            let mut read = 0usize;
            while read < prefix.len() {
                let n = file.read(&mut prefix[read..]).map_err(|e| {
                    archive_error(format!("cannot read ZIP entry '{display}': {e}"))
                })?;
                if n == 0 {
                    break;
                }
                read += n;
            }
            if has_forbidden_magic(&prefix[..read]) {
                return Err(AssetsError::ForbiddenFile {
                    path: display,
                    reason: "executable binaries and script shebang files are not allowed in packages"
                        .to_string(),
                });
            }
        }
        let size = file.size();
        if !is_dir {
            if size > limits.max_entry_bytes {
                return Err(AssetsError::LimitExceeded(format!(
                    "archive entry '{display}' declares {size} bytes, above the {} byte entry limit",
                    limits.max_entry_bytes
                )));
            }
            declared_total = declared_total
                .checked_add(size)
                .ok_or_else(|| AssetsError::LimitExceeded("archive uncompressed size overflow".to_string()))?;
            if declared_total > limits.max_total_uncompressed_bytes {
                return Err(AssetsError::LimitExceeded(format!(
                    "archive uncompressed payload of {declared_total} bytes exceeds the {} byte (15 MB) limit",
                    limits.max_total_uncompressed_bytes
                )));
            }
        }
        let dedupe_key = display.to_ascii_lowercase();
        if !seen.insert(dedupe_key) {
            return Err(archive_error(format!(
                "archive contains duplicate entry '{display}'"
            )));
        }
        validated.push(ValidatedEntry {
            index,
            path,
            display,
            is_dir,
            size,
        });
    }

    // Reject entries nested beneath another entry that is a regular file.
    let file_paths: BTreeSet<String> = validated
        .iter()
        .filter(|entry| !entry.is_dir)
        .map(|entry| entry.display.to_ascii_lowercase())
        .collect();
    for entry in &validated {
        let lower = entry.display.to_ascii_lowercase();
        let parts: Vec<&str> = lower.split('/').collect();
        for depth in 1..parts.len() {
            let ancestor = parts[..depth].join("/");
            if file_paths.contains(&ancestor) {
                return Err(archive_error(format!(
                    "archive entry '{}' is nested under file '{ancestor}'",
                    entry.display
                )));
            }
        }
    }
    Ok(validated)
}

fn extract_validated(
    archive: &mut ZipArchive<Cursor<&[u8]>>,
    validated: &[ValidatedEntry],
    dest_dir: &Path,
    limits: &ArchiveLimits,
) -> AssetsResult<ExtractionReport> {
    fs::create_dir_all(dest_dir)?;
    let mut report = ExtractionReport::default();
    let mut written_total: u64 = 0;
    for entry in validated {
        let target = dest_dir.join(&entry.path);
        if entry.is_dir {
            fs::create_dir_all(&target)?;
            report.directories += 1;
            report.entries.push(ExtractedEntry {
                path: entry.display.clone(),
                bytes: 0,
                is_dir: true,
            });
            continue;
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut out = OpenOptions::new().write(true).create_new(true).open(&target)?;
        let file = archive
            .by_index(entry.index)
            .map_err(|e| archive_error(format!("cannot read ZIP entry '{}': {e}", entry.display)))?;
        let remaining = limits.max_total_uncompressed_bytes.saturating_sub(written_total);
        let mut limited = file.take(remaining + 1);
        let copied = io::copy(&mut limited, &mut out)
            .map_err(|e| archive_error(format!("failed writing '{}': {e}", entry.display)))?;
        out.flush()?;
        if copied > remaining {
            return Err(AssetsError::LimitExceeded(format!(
                "archive entry '{}' expanded past the {} byte (15 MB) limit",
                entry.display, limits.max_total_uncompressed_bytes
            )));
        }
        if copied != entry.size {
            return Err(archive_error(format!(
                "archive entry '{}' size mismatch (declared {} bytes, read {copied})",
                entry.display, entry.size
            )));
        }
        written_total += copied;
        report.total_bytes += copied;
        report.files += 1;
        report.entries.push(ExtractedEntry {
            path: entry.display.clone(),
            bytes: copied,
            is_dir: false,
        });
    }
    Ok(report)
}

/// Validate and extract a ZIP archive into an empty or non-existent `dest_dir`.
///
/// Validation of every entry finishes before the first byte is written. On any
/// extraction error the destination directory is removed (best effort).
pub fn extract_zip(
    bytes: &[u8],
    dest_dir: &Path,
    limits: &ArchiveLimits,
) -> AssetsResult<ExtractionReport> {
    if bytes.is_empty() {
        return Err(archive_error("archive is empty"));
    }
    if bytes.len() as u64 > limits.max_archive_bytes {
        return Err(AssetsError::LimitExceeded(format!(
            "archive is {} bytes, above the {} byte (15 MB) limit",
            bytes.len(),
            limits.max_archive_bytes
        )));
    }
    validate_destination(dest_dir)?;
    let mut archive = ZipArchive::new(Cursor::new(bytes))
        .map_err(|e| archive_error(format!("invalid ZIP archive: {e}")))?;
    let validated = validate_archive(&mut archive, limits)?;
    let result = extract_validated(&mut archive, &validated, dest_dir, limits);
    match &result {
        Ok(report) => tracing::debug!(
            entries = report.entries.len(),
            total_bytes = report.total_bytes,
            dest = %dest_dir.display(),
            "verified package extracted"
        ),
        Err(err) => tracing::warn!(
            dest = %dest_dir.display(),
            error = %err,
            "package extraction failed; removing partial output"
        ),
    }
    if result.is_err() {
        let _ = fs::remove_dir_all(dest_dir);
    }
    result
}
