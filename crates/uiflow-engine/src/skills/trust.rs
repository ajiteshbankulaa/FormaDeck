//! L3 Shim Trust Store (`~/.uiflow/trust.json`).
//!
//! Every `L3_SHIM` command must be explicitly approved with its SHA-256 digest.
//! Approval is keyed by shim id and bound to the full command specification; if the
//! command changes, the digest no longer matches and the approval is auto-revoked
//! (and persisted) on the next check.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use serde::{Deserialize, Serialize};
use uiflow_core::{sha256_hex, CoreError, CoreResult, RiskLevel, ShimCommand};

use crate::patcher::atomic::atomic_write;
use crate::patcher::transaction::{DEFAULT_RENAME_BASE_DELAY_MS, DEFAULT_RENAME_RETRIES};
use crate::util::{io_context, now_rfc3339};

/// Schema version of the trust store file.
pub const TRUST_SCHEMA_VERSION: u32 = 1;

/// One approved L3 shim command.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrustEntry {
    pub shim_id: String,
    pub command: String,
    pub args: Vec<String>,
    pub sha256: String,
    pub approved_at_rfc3339: String,
    #[serde(default)]
    pub revoked: bool,
    #[serde(default)]
    pub revoked_at_rfc3339: Option<String>,
    #[serde(default)]
    pub revoked_reason: Option<String>,
}

/// Result of checking a shim against the trust store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrustStatus {
    Approved,
    NotApproved,
    Revoked { reason: String },
    AutoRevoked { previous_sha256: String },
}

/// Outcome of [`TrustStore::check`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrustCheck {
    pub approved: bool,
    /// SHA-256 digest of the command as it exists now.
    pub digest: String,
    pub status: TrustStatus,
}

impl TrustCheck {
    /// Human-readable explanation of the trust decision.
    pub fn reason(&self) -> String {
        match &self.status {
            TrustStatus::Approved => "L3 shim is approved".to_string(),
            TrustStatus::NotApproved => {
                "L3 shim has no approval in ~/.uiflow/trust.json".to_string()
            }
            TrustStatus::Revoked { reason } => format!("L3 shim approval is revoked: {reason}"),
            TrustStatus::AutoRevoked { previous_sha256 } => format!(
                "L3 shim approval was auto-revoked because the command changed (approved sha256 {previous_sha256}, current sha256 {})",
                self.digest
            ),
        }
    }
}

/// Compute the canonical SHA-256 digest that identifies an L3 shim command.
///
/// The digest covers the full command specification (command, args, working dir,
/// environment allowlist, timeout, opt-in flag, risk level, and sandbox profile) as
/// deterministic JSON, so any change to the command invalidates prior approval.
pub fn shim_command_digest(shim: &ShimCommand) -> String {
    #[derive(Serialize)]
    struct ShimDigestPayload<'a> {
        command: &'a str,
        args: &'a [String],
        working_dir: &'a Option<String>,
        env_allowlist: &'a [String],
        timeout_ms: u64,
        opt_in_required: bool,
        risk_level: RiskLevel,
        sandbox_profile: &'a str,
    }
    let payload = ShimDigestPayload {
        command: &shim.command,
        args: &shim.args,
        working_dir: &shim.working_dir,
        env_allowlist: &shim.env_allowlist,
        timeout_ms: shim.timeout_ms,
        opt_in_required: shim.opt_in_required,
        risk_level: shim.risk_level,
        sandbox_profile: &shim.sandbox_profile,
    };
    match serde_json::to_vec(&payload) {
        Ok(bytes) => sha256_hex(&bytes),
        Err(_) => sha256_hex(b"formadeck-invalid-shim"),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct TrustFile {
    #[serde(default = "default_version")]
    version: u32,
    #[serde(default)]
    approved: BTreeMap<String, TrustEntry>,
}

fn default_version() -> u32 {
    TRUST_SCHEMA_VERSION
}

/// Thread-safe handle to the L3 shim trust store.
#[derive(Clone)]
pub struct TrustStore {
    path: Option<PathBuf>,
    inner: Arc<Mutex<TrustFile>>,
    rename_retries: u32,
    rename_base_delay_ms: u64,
}

impl std::fmt::Debug for TrustStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TrustStore")
            .field("path", &self.path)
            .finish_non_exhaustive()
    }
}

impl TrustStore {
    /// Open (or lazily initialize) the trust store at `path`.
    ///
    /// A corrupt or unsupported-version trust file is an error, never silently reset.
    pub fn open(path: impl Into<PathBuf>) -> CoreResult<Self> {
        let path = path.into();
        let file = match fs::read_to_string(&path) {
            Ok(raw) => {
                let parsed: TrustFile = serde_json::from_str(&raw).map_err(|err| {
                    CoreError::Validation(format!("invalid trust store {}: {err}", path.display()))
                })?;
                if parsed.version != TRUST_SCHEMA_VERSION {
                    return Err(CoreError::Validation(format!(
                        "unsupported trust store version {} in {}",
                        parsed.version,
                        path.display()
                    )));
                }
                parsed
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => TrustFile {
                version: TRUST_SCHEMA_VERSION,
                approved: BTreeMap::new(),
            },
            Err(err) => return Err(io_context(&path, err)),
        };
        Ok(Self {
            path: Some(path),
            inner: Arc::new(Mutex::new(file)),
            rename_retries: DEFAULT_RENAME_RETRIES,
            rename_base_delay_ms: DEFAULT_RENAME_BASE_DELAY_MS,
        })
    }

    /// Open `~/.uiflow/trust.json` given the `~/.uiflow` directory.
    pub fn at_uiflow_home(uiflow_home: impl AsRef<Path>) -> CoreResult<Self> {
        Self::open(uiflow_home.as_ref().join("trust.json"))
    }

    /// In-memory trust store with no backing file (useful for tests and ephemeral runs).
    pub fn in_memory() -> Self {
        Self {
            path: None,
            inner: Arc::new(Mutex::new(TrustFile {
                version: TRUST_SCHEMA_VERSION,
                approved: BTreeMap::new(),
            })),
            rename_retries: DEFAULT_RENAME_RETRIES,
            rename_base_delay_ms: DEFAULT_RENAME_BASE_DELAY_MS,
        }
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    fn lock(&self) -> CoreResult<MutexGuard<'_, TrustFile>> {
        self.inner
            .lock()
            .map_err(|_| CoreError::Internal("trust store mutex poisoned".into()))
    }

    /// Re-read the backing file so approvals and revocations made through another
    /// handle (or by editing the file) are observed before every operation.
    fn refresh_locked(&self, guard: &mut TrustFile) -> CoreResult<()> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        match fs::read_to_string(path) {
            Ok(raw) => {
                let parsed: TrustFile = serde_json::from_str(&raw).map_err(|err| {
                    CoreError::Validation(format!("invalid trust store {}: {err}", path.display()))
                })?;
                if parsed.version != TRUST_SCHEMA_VERSION {
                    return Err(CoreError::Validation(format!(
                        "unsupported trust store version {} in {}",
                        parsed.version,
                        path.display()
                    )));
                }
                *guard = parsed;
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                *guard = TrustFile {
                    version: TRUST_SCHEMA_VERSION,
                    approved: BTreeMap::new(),
                };
            }
            Err(err) => return Err(io_context(path, err)),
        }
        Ok(())
    }

    fn persist_locked(&self, file: &TrustFile) -> CoreResult<()> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        let mut text = serde_json::to_string_pretty(file)?;
        text.push('\n');
        atomic_write(
            path,
            text.as_bytes(),
            self.rename_retries,
            self.rename_base_delay_ms,
        )
    }

    /// Approve `shim` using the current time as the approval timestamp.
    pub fn approve(&self, shim: &ShimCommand) -> CoreResult<TrustEntry> {
        self.approve_at(shim, &now_rfc3339())
    }

    /// Approve `shim` at a specific RFC 3339 timestamp.
    ///
    /// Refuses shims that do not declare `opt_in_required = true`.
    pub fn approve_at(
        &self,
        shim: &ShimCommand,
        approved_at_rfc3339: &str,
    ) -> CoreResult<TrustEntry> {
        if !shim.opt_in_required {
            return Err(CoreError::Validation(format!(
                "shim '{}' does not declare opt_in_required = true and cannot be approved",
                shim.id
            )));
        }
        let entry = TrustEntry {
            shim_id: shim.id.clone(),
            command: shim.command.clone(),
            args: shim.args.clone(),
            sha256: shim_command_digest(shim),
            approved_at_rfc3339: approved_at_rfc3339.to_string(),
            revoked: false,
            revoked_at_rfc3339: None,
            revoked_reason: None,
        };
        let mut guard = self.lock()?;
        self.refresh_locked(&mut guard)?;
        guard.approved.insert(shim.id.clone(), entry.clone());
        self.persist_locked(&guard)?;
        Ok(entry)
    }

    /// Revoke an approval by shim id. Returns `true` when an entry existed.
    pub fn revoke(&self, shim_id: &str, reason: &str) -> CoreResult<bool> {
        self.revoke_at(shim_id, reason, &now_rfc3339())
    }

    /// Revoke an approval at a specific RFC 3339 timestamp.
    pub fn revoke_at(
        &self,
        shim_id: &str,
        reason: &str,
        revoked_at_rfc3339: &str,
    ) -> CoreResult<bool> {
        let mut guard = self.lock()?;
        self.refresh_locked(&mut guard)?;
        let Some(entry) = guard.approved.get_mut(shim_id) else {
            return Ok(false);
        };
        if !entry.revoked {
            entry.revoked = true;
            entry.revoked_at_rfc3339 = Some(revoked_at_rfc3339.to_string());
            entry.revoked_reason = Some(reason.to_string());
            self.persist_locked(&guard)?;
        }
        Ok(true)
    }

    /// Check whether `shim` is currently approved.
    ///
    /// If the stored digest differs from the shim's current digest (the command
    /// changed), the entry is auto-revoked, persisted, and `AutoRevoked` is returned.
    pub fn check(&self, shim: &ShimCommand) -> CoreResult<TrustCheck> {
        self.check_at(shim, &now_rfc3339())
    }

    /// Check `shim` at a specific RFC 3339 timestamp.
    pub fn check_at(&self, shim: &ShimCommand, now_rfc3339: &str) -> CoreResult<TrustCheck> {
        let digest = shim_command_digest(shim);
        let mut guard = self.lock()?;
        self.refresh_locked(&mut guard)?;
        let Some(existing) = guard.approved.get(&shim.id).cloned() else {
            return Ok(TrustCheck {
                approved: false,
                digest,
                status: TrustStatus::NotApproved,
            });
        };
        if existing.revoked {
            return Ok(TrustCheck {
                approved: false,
                digest,
                status: TrustStatus::Revoked {
                    reason: existing
                        .revoked_reason
                        .unwrap_or_else(|| "revoked by user".to_string()),
                },
            });
        }
        if existing.sha256 != digest {
            let previous = existing.sha256.clone();
            if let Some(entry) = guard.approved.get_mut(&shim.id) {
                entry.revoked = true;
                entry.revoked_at_rfc3339 = Some(now_rfc3339.to_string());
                entry.revoked_reason = Some(format!(
                    "command changed: approved sha256 {previous} != current {digest}"
                ));
            }
            self.persist_locked(&guard)?;
            return Ok(TrustCheck {
                approved: false,
                digest,
                status: TrustStatus::AutoRevoked {
                    previous_sha256: previous,
                },
            });
        }
        Ok(TrustCheck {
            approved: true,
            digest,
            status: TrustStatus::Approved,
        })
    }

    /// Fetch a copy of one entry.
    pub fn entry(&self, shim_id: &str) -> CoreResult<Option<TrustEntry>> {
        let mut guard = self.lock()?;
        self.refresh_locked(&mut guard)?;
        Ok(guard.approved.get(shim_id).cloned())
    }

    /// Fetch all entries sorted by shim id.
    pub fn entries(&self) -> CoreResult<Vec<TrustEntry>> {
        let mut guard = self.lock()?;
        self.refresh_locked(&mut guard)?;
        Ok(guard.approved.values().cloned().collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uiflow_core::testing;

    fn temp_path(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "uiflow-trust-{name}-{}-{}",
            std::process::id(),
            crate::util::now_unix_millis()
        ));
        let _ = fs::remove_dir_all(&dir);
        dir.join("trust.json")
    }

    #[test]
    fn approve_check_and_revoke_roundtrip() {
        let shim = testing::sample_workflow().shims.remove(0);
        let path = temp_path("roundtrip");
        let store = TrustStore::open(&path).expect("open");
        assert!(!store.check(&shim).expect("check").approved);
        assert_eq!(
            store.check(&shim).expect("check").status,
            TrustStatus::NotApproved
        );

        let entry = store
            .approve_at(&shim, "2026-12-25T16:00:00Z")
            .expect("approve");
        assert_eq!(entry.sha256, shim_command_digest(&shim));
        assert!(path.is_file(), "approval must persist trust.json");
        let check = store.check(&shim).expect("check");
        assert!(check.approved);
        assert_eq!(check.status, TrustStatus::Approved);

        // Re-open from disk and verify persistence.
        let reopened = TrustStore::open(&path).expect("reopen");
        assert!(reopened.check(&shim).expect("check").approved);

        assert!(reopened
            .revoke("run-tests", "user disabled")
            .expect("revoke"));
        let after = reopened.check(&shim).expect("check");
        assert!(!after.approved);
        matches!(after.status, TrustStatus::Revoked { .. });
        let _ = fs::remove_dir_all(path.parent().expect("parent"));
    }

    #[test]
    fn changing_the_command_auto_revokes_and_persists() {
        let mut shim = testing::sample_workflow().shims.remove(0);
        let path = temp_path("auto-revoke");
        let store = TrustStore::open(&path).expect("open");
        store
            .approve_at(&shim, "2026-12-25T16:00:00Z")
            .expect("approve");

        shim.args.push("--all-features".into());
        let check = store
            .check_at(&shim, "2026-12-25T16:05:00Z")
            .expect("check changed");
        assert!(!check.approved);
        assert!(matches!(check.status, TrustStatus::AutoRevoked { .. }));

        let entry = store.entry("run-tests").expect("entry").expect("present");
        assert!(entry.revoked);
        assert!(entry
            .revoked_reason
            .unwrap_or_default()
            .contains("command changed"));
        let reopened = TrustStore::open(&path).expect("reopen");
        assert!(
            reopened
                .entry("run-tests")
                .expect("entry")
                .expect("present")
                .revoked
        );
        let after = reopened.check(&shim).expect("check");
        assert!(matches!(after.status, TrustStatus::Revoked { .. }));

        // Re-approving the new command restores approval.
        store.approve(&shim).expect("re-approve");
        assert!(store.check(&shim).expect("check").approved);
        let _ = fs::remove_dir_all(path.parent().expect("parent"));
    }

    #[test]
    fn shims_without_opt_in_cannot_be_approved() {
        let mut shim = testing::sample_workflow().shims.remove(0);
        shim.opt_in_required = false;
        let store = TrustStore::in_memory();
        assert!(store.approve(&shim).is_err());
    }

    #[test]
    fn digest_is_stable_and_sensitive_to_command_changes() {
        let shim = testing::sample_workflow().shims.remove(0);
        let a = shim_command_digest(&shim);
        assert_eq!(a, shim_command_digest(&shim));
        let mut changed = shim.clone();
        changed.command = "rm".into();
        assert_ne!(a, shim_command_digest(&changed));
        let mut changed_env = shim.clone();
        changed_env.env_allowlist.push("SECRET".into());
        assert_ne!(a, shim_command_digest(&changed_env));
    }

    #[test]
    fn separate_handles_observe_approvals_and_revocations() {
        let shim = testing::sample_workflow().shims.remove(0);
        let path = temp_path("separate-handles");
        let approver = TrustStore::open(&path).expect("open a");
        let watcher = TrustStore::open(&path).expect("open b");
        approver
            .approve_at(&shim, "2026-12-25T16:00:00Z")
            .expect("approve");
        // The second handle was opened before the approval and must still see it.
        let check = watcher.check(&shim).expect("check watcher");
        assert!(check.approved);
        assert_eq!(check.status, TrustStatus::Approved);

        let mut changed = shim.clone();
        changed.args.push("--all-features".into());
        let revoked = approver.check(&changed).expect("check changed");
        assert!(!revoked.approved);
        assert!(matches!(revoked.status, TrustStatus::AutoRevoked { .. }));

        // The revocation persisted by one handle is enforced by the other handle.
        let check = watcher.check(&shim).expect("check after revoke");
        assert!(!check.approved);
        assert!(matches!(check.status, TrustStatus::Revoked { .. }));
        let _ = fs::remove_dir_all(path.parent().expect("parent"));
    }

    #[test]
    fn corrupt_trust_file_is_an_error() {
        let path = temp_path("corrupt");
        fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
        fs::write(&path, "{ not json").expect("write");
        assert!(TrustStore::open(&path).is_err());
        let _ = fs::remove_dir_all(path.parent().expect("parent"));
    }
}
