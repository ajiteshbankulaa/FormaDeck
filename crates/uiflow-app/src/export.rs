//! Encrypted profile/workspace export (`uiflow export --encrypted`).
//!
//! The export bundles canonical user state (skills, commands, installed packs,
//! themes, workflows, avatars, trust store, signed org policy, and active
//! pack/workspace/apply state) into one JSON payload encrypted with
//! ChaCha20-Poly1305 using a key derived from a passphrase and a random salt.
//!
//! Secrets and private runtime state are never included: bearer tokens, daemon
//! metadata, audit ledgers, backups, staging, exports, and offline event queues
//! stay local.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use uiflow_control::util::{now_rfc3339, random_bytes_32};
use uiflow_core::{
    derive_key_from_passphrase, hex_decode, hex_encode, sha256_hex, CoreError, CoreResult,
    LocalE2eCipher,
};

use crate::paths::AppPaths;

pub const EXPORT_FORMAT: &str = "uiflow.export.v1";
pub const EXPORT_KDF: &str = "pbkdf2-hmac-sha256";
pub const ENV_EXPORT_PASSPHRASE: &str = "UIFLOW_EXPORT_PASSPHRASE";

/// Maximum size of one exported file.
pub const MAX_EXPORT_FILE_BYTES: usize = 1024 * 1024;
/// Maximum total raw bytes across all exported files.
pub const MAX_EXPORT_TOTAL_BYTES: usize = 16 * 1024 * 1024;
/// Maximum size of an encrypted export file on disk.
pub const MAX_EXPORT_ENVELOPE_BYTES: u64 = 128 * 1024 * 1024;

const TREE_DIRS: [&str; 6] = ["skills", "commands", "packs", "themes", "workflows", "avatars"];
const SINGLE_FILES: [&str; 3] = [
    "trust.json",
    "state/active-pack.json",
    "state/workspace.json",
];

/// One exported file (hex-encoded bytes + digest).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportFile {
    pub path: String,
    pub sha256: String,
    pub bytes_hex: String,
}

/// Plaintext export payload (only ever stored encrypted on disk).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportPayload {
    pub format: String,
    pub created_at_rfc3339: String,
    pub app_version: String,
    pub files: Vec<ExportFile>,
}

/// Encrypted envelope written to `<uiflow_home>/exports/`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EncryptedExportEnvelope {
    pub format: String,
    pub algorithm: String,
    pub kdf: String,
    pub salt_hex: String,
    pub nonce_hex: String,
    pub ciphertext_hex: String,
    pub aad: String,
    pub created_at_rfc3339: String,
    pub file_count: usize,
    pub plaintext_sha256: String,
}

fn push_file(
    full_path: &Path,
    label: String,
    files: &mut Vec<ExportFile>,
    total: &mut usize,
) -> CoreResult<()> {
    let metadata = fs::symlink_metadata(full_path)?;
    if !metadata.file_type().is_file() {
        return Err(CoreError::Validation(format!(
            "export source '{}' is not a regular file",
            label
        )));
    }
    let max_len = MAX_EXPORT_FILE_BYTES.min(MAX_EXPORT_TOTAL_BYTES.saturating_sub(*total));
    if metadata.len() > max_len as u64 {
        return Err(CoreError::Validation(format!(
            "export source '{label}' is {} bytes, above the {max_len} byte remaining limit",
            metadata.len()
        )));
    }
    let bytes = fs::read(full_path)?;
    if bytes.len() > max_len {
        return Err(CoreError::Validation(format!(
            "export source '{label}' grew above the limit while reading"
        )));
    }
    *total += bytes.len();
    files.push(ExportFile {
        path: label,
        sha256: sha256_hex(&bytes),
        bytes_hex: hex_encode(&bytes),
    });
    Ok(())
}

fn collect_tree(
    dir: &Path,
    prefix: &str,
    files: &mut Vec<ExportFile>,
    total: &mut usize,
    depth: usize,
) -> CoreResult<()> {
    if depth > 12 || !dir.is_dir() {
        return Ok(());
    }
    let mut entries: Vec<_> = fs::read_dir(dir)?.collect::<Result<Vec<_>, _>>()?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let path = entry.path();
        let Some(name) = entry.file_name().to_str().map(str::to_string) else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        let label = format!("{prefix}/{name}");
        let metadata = fs::symlink_metadata(&path)?;
        if metadata.file_type().is_symlink() {
            continue;
        }
        if metadata.file_type().is_dir() {
            collect_tree(&path, &label, files, total, depth + 1)?;
        } else if metadata.file_type().is_file() {
            push_file(&path, label, files, total)?;
        }
    }
    Ok(())
}

/// Collect the exportable files under `<uiflow_home>` as `(relative path, bytes)`.
pub fn collect_export_files(paths: &AppPaths) -> CoreResult<Vec<(String, Vec<u8>)>> {
    let home = paths.uiflow_home();
    let mut exported = Vec::new();
    let mut total = 0usize;
    for dir in TREE_DIRS {
        collect_tree(&home.join(dir), dir, &mut exported, &mut total, 0)?;
    }
    for rel in SINGLE_FILES {
        let full = home.join(rel);
        if full.is_file() {
            push_file(&full, rel.to_string(), &mut exported, &mut total)?;
        }
    }
    let applies_dir = paths.applies_dir();
    if applies_dir.is_dir() {
        let mut entries: Vec<_> = fs::read_dir(&applies_dir)?.collect::<Result<Vec<_>, _>>()?;
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            let path = entry.path();
            let Some(name) = entry.file_name().to_str().map(str::to_string) else {
                continue;
            };
            if !name.ends_with(".json") || entry.file_type()?.is_symlink() {
                continue;
            }
            if entry.file_type()?.is_file() {
                push_file(&path, format!("state/applies/{name}"), &mut exported, &mut total)?;
            }
        }
    }
    exported.sort_by(|a, b| a.path.cmp(&b.path));
    exported
        .into_iter()
        .map(|file| {
            let bytes = hex_decode(&file.bytes_hex)?;
            if sha256_hex(&bytes) != file.sha256 {
                return Err(CoreError::DigestMismatch {
                    expected: file.sha256,
                    actual: sha256_hex(&bytes),
                });
            }
            Ok((file.path, bytes))
        })
        .collect()
}

fn aad_for(format: &str) -> String {
    format!("{format}:{}", env!("CARGO_PKG_VERSION"))
}

/// Encrypt the export payload, write it under `<uiflow_home>/exports/`, and return
/// the envelope plus output path.
pub fn create_encrypted_export(
    paths: &AppPaths,
    passphrase: &str,
) -> CoreResult<(PathBuf, EncryptedExportEnvelope)> {
    if passphrase.is_empty() {
        return Err(CoreError::Validation(
            "export passphrase must not be empty".into(),
        ));
    }
    let raw_files = collect_export_files(paths)?;
    let payload = ExportPayload {
        format: EXPORT_FORMAT.to_string(),
        created_at_rfc3339: now_rfc3339(),
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        files: raw_files
            .into_iter()
            .map(|(path, bytes)| ExportFile {
                path,
                sha256: sha256_hex(&bytes),
                bytes_hex: hex_encode(&bytes),
            })
            .collect(),
    };
    let plaintext = serde_json::to_vec(&payload)?;
    let salt: [u8; 16] = random_bytes_32()[..16]
        .try_into()
        .map_err(|_| CoreError::Internal("salt derivation failed".into()))?;
    let key = derive_key_from_passphrase(passphrase, &salt);
    let aad = aad_for(EXPORT_FORMAT);
    let blob = LocalE2eCipher::encrypt(&key, &plaintext, aad.as_bytes())?;
    let envelope = EncryptedExportEnvelope {
        format: EXPORT_FORMAT.to_string(),
        algorithm: blob.algorithm.clone(),
        kdf: EXPORT_KDF.to_string(),
        salt_hex: hex_encode(&salt),
        nonce_hex: blob.nonce_hex,
        ciphertext_hex: blob.ciphertext_hex,
        aad,
        created_at_rfc3339: payload.created_at_rfc3339.clone(),
        file_count: payload.files.len(),
        plaintext_sha256: sha256_hex(&plaintext),
    };
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    let output = paths
        .exports_dir()
        .join(format!("uiflow-export-{stamp}-{}.json", &envelope.salt_hex[..8]));
    let mut bytes = serde_json::to_vec_pretty(&envelope)?;
    bytes.push(b'\n');
    uiflow_engine::atomic_write(&output, &bytes, 8, 15)?;
    Ok((output, envelope))
}

/// Decrypt an encrypted export envelope (from parsed JSON) and verify every digest.
pub fn decrypt_export(envelope: &EncryptedExportEnvelope, passphrase: &str) -> CoreResult<ExportPayload> {
    if passphrase.is_empty() {
        return Err(CoreError::Validation(
            "export passphrase must not be empty".into(),
        ));
    }
    if envelope.format != EXPORT_FORMAT {
        return Err(CoreError::Validation(format!(
            "unsupported export format '{}'",
            envelope.format
        )));
    }
    let salt_bytes = hex_decode(&envelope.salt_hex)?;
    if salt_bytes.len() != 16 {
        return Err(CoreError::Validation(
            "export salt must be 16 bytes".into(),
        ));
    }
    let key = derive_key_from_passphrase(passphrase, &salt_bytes);
    let blob = uiflow_core::EncryptedBlob {
        algorithm: envelope.algorithm.clone(),
        nonce_hex: envelope.nonce_hex.clone(),
        ciphertext_hex: envelope.ciphertext_hex.clone(),
    };
    let plaintext = LocalE2eCipher::decrypt(&key, &blob, envelope.aad.as_bytes()).map_err(|err| {
        CoreError::Crypto(format!("export decryption failed (wrong passphrase or tampered file): {err}"))
    })?;
    let actual = sha256_hex(&plaintext);
    if actual != envelope.plaintext_sha256 {
        return Err(CoreError::DigestMismatch {
            expected: envelope.plaintext_sha256.clone(),
            actual,
        });
    }
    let payload: ExportPayload = serde_json::from_slice(&plaintext)?;
    if payload.format != EXPORT_FORMAT {
        return Err(CoreError::Validation(format!(
            "payload format '{}' does not match envelope format",
            payload.format
        )));
    }
    for file in &payload.files {
        let bytes = hex_decode(&file.bytes_hex)?;
        let digest = sha256_hex(&bytes);
        if digest != file.sha256 {
            return Err(CoreError::DigestMismatch {
                expected: file.sha256.clone(),
                actual: digest,
            });
        }
        if !is_safe_export_path(&file.path) {
            return Err(CoreError::Validation(format!(
                "export contains an unsafe path '{}'",
                file.path
            )));
        }
    }
    Ok(payload)
}

/// Read and decrypt an export file from disk.
pub fn read_encrypted_export(path: &Path, passphrase: &str) -> CoreResult<ExportPayload> {
    let metadata = fs::metadata(path)?;
    if metadata.len() > MAX_EXPORT_ENVELOPE_BYTES {
        return Err(CoreError::Validation(format!(
            "export file '{}' is {} bytes, above the {MAX_EXPORT_ENVELOPE_BYTES} byte limit",
            path.display(),
            metadata.len()
        )));
    }
    let bytes = fs::read(path)?;
    let envelope: EncryptedExportEnvelope = serde_json::from_slice(&bytes).map_err(|err| {
        CoreError::Validation(format!("invalid export file '{}': {err}", path.display()))
    })?;
    decrypt_export(&envelope, passphrase)
}

fn is_safe_export_path(path: &str) -> bool {
    if path.is_empty() || path.starts_with('/') || path.contains('\\') || path.contains(':') {
        return false;
    }
    !path
        .split('/')
        .any(|segment| segment.is_empty() || segment == "." || segment == "..")
}

/// Summary for CLI output (never includes plaintext).
pub fn export_summary(output: &Path, envelope: &EncryptedExportEnvelope, payload: &ExportPayload) -> Value {
    json!({
        "output": output.display().to_string(),
        "format": envelope.format,
        "algorithm": envelope.algorithm,
        "kdf": envelope.kdf,
        "created_at_rfc3339": envelope.created_at_rfc3339,
        "file_count": envelope.file_count,
        "files": payload.files.iter().map(|file| file.path.clone()).collect::<Vec<_>>(),
        "plaintext_sha256": envelope.plaintext_sha256,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(label: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "uiflow-export-test-{label}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).expect("create temp root");
        dir
    }

    #[test]
    fn encrypted_export_round_trips_and_excludes_secrets() {
        let root = temp_root("roundtrip");
        let paths = AppPaths::new(root.join(".uiflow"), root.join("home"));
        fs::create_dir_all(paths.uiflow_home().join("skills").join("focus")).expect("skills dir");
        fs::write(
            paths.uiflow_home().join("skills/focus/SKILL.md"),
            b"---\nname: focus\n---\nFocus mode.\n",
        )
        .expect("write skill");
        fs::create_dir_all(paths.uiflow_home().join("state").join("applies")).expect("applies dir");
        fs::write(paths.active_pack_file(), b"{\"pack_id\":\"minimal-ink\"}").expect("write state");
        fs::write(paths.state_dir().join("applies").join("tx-1.json"), b"{}").expect("write record");
        // Secrets and runtime files that must never be exported.
        fs::write(paths.token_path(), b"secret-token").expect("write token");
        fs::write(paths.admin_token_path(), b"secret-admin").expect("write admin token");
        fs::write(paths.daemon_state_file(), b"{}").expect("write daemon state");
        fs::write(paths.offline_events_file(), b"{}\n").expect("write events");
        fs::create_dir_all(paths.audit_dir()).expect("audit dir");
        fs::write(paths.audit_ledger(), b"{}\n").expect("write ledger");
        fs::write(paths.state_dir().join("token-backup"), b"nope").expect("write other state");

        let (output, envelope) =
            create_encrypted_export(&paths, "correct horse battery staple").expect("export");
        assert!(output.is_file());
        assert_eq!(envelope.algorithm, "chacha20poly1305");

        let payload = read_encrypted_export(&output, "correct horse battery staple")
            .expect("decrypt export");
        let names: Vec<&str> = payload.files.iter().map(|file| file.path.as_str()).collect();
        assert!(names.contains(&"skills/focus/SKILL.md"));
        assert!(names.contains(&"state/active-pack.json"));
        assert!(names.contains(&"state/applies/tx-1.json"));
        assert!(!names.iter().any(|name| name.contains("token")));
        assert!(!names.iter().any(|name| name.contains("events") || name.contains("audit") || name.contains("daemon")));

        // Wrong passphrase and tampering both fail.
        assert!(read_encrypted_export(&output, "wrong passphrase").is_err());
        let mut tampered = envelope.clone();
        let mut ciphertext = tampered.ciphertext_hex.clone().into_bytes();
        let last = ciphertext.len() - 1;
        ciphertext[last] = if ciphertext[last] == b'0' { b'1' } else { b'0' };
        tampered.ciphertext_hex = String::from_utf8(ciphertext).expect("hex ascii");
        assert!(decrypt_export(&tampered, "correct horse battery staple").is_err());

        // On-disk envelope never contains plaintext markers.
        let disk = fs::read_to_string(&output).expect("read export file");
        assert!(!disk.contains("skills/focus"));
        assert!(!disk.contains("secret-token"));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn empty_passphrase_is_rejected() {
        let root = temp_root("empty");
        let paths = AppPaths::new(root.join(".uiflow"), root.join("home"));
        assert!(create_encrypted_export(&paths, "").is_err());
        let _ = fs::remove_dir_all(&root);
    }
}
