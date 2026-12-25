//! Advisory path-prefix lease manager with TTL and conflict detection.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use uiflow_core::{CoreError, CoreResult};

use crate::util::{now_rfc3339, now_unix, random_hex, unix_to_rfc3339};

/// An advisory lease over one or more path prefixes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PathLease {
    pub lease_id: String,
    pub agent_id: String,
    pub paths: Vec<String>,
    pub reason: Option<String>,
    pub acquired_at_rfc3339: String,
    pub expires_at_rfc3339: String,
}

/// A conflict between a requested path and another agent's lease.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeaseConflict {
    pub lease_id: String,
    pub agent_id: String,
    pub requested_path: String,
    pub conflicting_path: String,
    pub expires_at_rfc3339: String,
}

/// Result of an advisory lease request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeaseOutcome {
    pub granted: bool,
    pub lease: Option<PathLease>,
    pub conflicts: Vec<LeaseConflict>,
}

#[derive(Debug)]
struct LeaseEntry {
    lease: PathLease,
    expires_at: Instant,
}

/// Advisory path-prefix conflict detector with TTL expiry.
#[derive(Debug, Default)]
pub struct PathLeaseManager {
    leases: Mutex<HashMap<String, LeaseEntry>>,
}

impl PathLeaseManager {
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, LeaseEntry>> {
        self.leases.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Request a lease at the current instant.
    pub fn lease_paths(
        &self,
        agent_id: &str,
        paths: &[String],
        ttl_secs: u64,
        reason: Option<String>,
    ) -> CoreResult<LeaseOutcome> {
        self.lease_paths_at(agent_id, paths, ttl_secs, reason, Instant::now())
    }

    /// Deterministic lease request at a caller-supplied instant.
    pub fn lease_paths_at(
        &self,
        agent_id: &str,
        paths: &[String],
        ttl_secs: u64,
        reason: Option<String>,
        now: Instant,
    ) -> CoreResult<LeaseOutcome> {
        let agent_id = agent_id.trim();
        if agent_id.is_empty() {
            return Err(CoreError::Validation("agent_id must not be empty".into()));
        }
        if paths.is_empty() {
            return Err(CoreError::Validation("paths must contain at least one path".into()));
        }
        if paths.len() > 64 {
            return Err(CoreError::Validation("paths may contain at most 64 entries".into()));
        }
        if !(1..=3600).contains(&ttl_secs) {
            return Err(CoreError::Validation("ttl_secs must be between 1 and 3600".into()));
        }
        let mut normalized = Vec::with_capacity(paths.len());
        for raw in paths {
            let path = normalize_path(raw)?;
            if !normalized.contains(&path) {
                normalized.push(path);
            }
        }

        let mut guard = self.lock();
        guard.retain(|_, entry| entry.expires_at > now);

        let mut conflicts = Vec::new();
        for existing in guard.values() {
            if existing.lease.agent_id == agent_id {
                continue;
            }
            for requested in &normalized {
                let requested_key = comparison_key(requested);
                for held in &existing.lease.paths {
                    let held_key = comparison_key(held);
                    if paths_overlap(&requested_key, &held_key) {
                        conflicts.push(LeaseConflict {
                            lease_id: existing.lease.lease_id.clone(),
                            agent_id: existing.lease.agent_id.clone(),
                            requested_path: requested.clone(),
                            conflicting_path: held.clone(),
                            expires_at_rfc3339: existing.lease.expires_at_rfc3339.clone(),
                        });
                    }
                }
            }
        }
        conflicts.sort_by(|a, b| {
            a.lease_id
                .cmp(&b.lease_id)
                .then_with(|| a.requested_path.cmp(&b.requested_path))
                .then_with(|| a.conflicting_path.cmp(&b.conflicting_path))
        });
        conflicts.dedup_by(|a, b| {
            a.lease_id == b.lease_id
                && a.requested_path == b.requested_path
                && a.conflicting_path == b.conflicting_path
        });
        if !conflicts.is_empty() {
            return Ok(LeaseOutcome {
                granted: false,
                lease: None,
                conflicts,
            });
        }

        let lease_id = format!("lease-{}", random_hex(8));
        let lease = PathLease {
            lease_id: lease_id.clone(),
            agent_id: agent_id.to_string(),
            paths: normalized,
            reason,
            acquired_at_rfc3339: now_rfc3339(),
            expires_at_rfc3339: unix_to_rfc3339(now_unix() + ttl_secs),
        };
        guard.insert(
            lease_id,
            LeaseEntry {
                lease: lease.clone(),
                expires_at: now + Duration::from_secs(ttl_secs),
            },
        );
        Ok(LeaseOutcome {
            granted: true,
            lease: Some(lease),
            conflicts: Vec::new(),
        })
    }

    /// Release leases owned by `agent_id`. With `lease_id`, release only that
    /// lease; with `paths`, release leases overlapping those paths; with both
    /// absent, release every lease owned by the agent.
    pub fn release_paths(
        &self,
        agent_id: &str,
        lease_id: Option<&str>,
        paths: Option<&[String]>,
    ) -> usize {
        let normalized_filter: Option<Vec<String>> = paths.map(|items| {
            items
                .iter()
                .filter_map(|raw| normalize_path(raw).ok())
                .collect()
        });
        let mut guard = self.lock();
        let to_remove: Vec<String> = guard
            .iter()
            .filter(|(_, entry)| {
                if entry.lease.agent_id != agent_id {
                    return false;
                }
                if let Some(id) = lease_id {
                    if entry.lease.lease_id != id {
                        return false;
                    }
                }
                if let Some(filter) = &normalized_filter {
                    if filter.is_empty() {
                        return false;
                    }
                    return entry.lease.paths.iter().any(|held| {
                        let held_key = comparison_key(held);
                        filter.iter().any(|requested| {
                            paths_overlap(&held_key, &comparison_key(requested))
                        })
                    });
                }
                true
            })
            .map(|(id, _)| id.clone())
            .collect();
        let count = to_remove.len();
        for id in to_remove {
            guard.remove(&id);
        }
        count
    }

    /// Active leases at the current instant (expired leases are pruned).
    pub fn active_leases(&self) -> Vec<PathLease> {
        self.active_leases_at(Instant::now())
    }

    /// Active leases at a caller-supplied instant.
    pub fn active_leases_at(&self, now: Instant) -> Vec<PathLease> {
        let mut guard = self.lock();
        guard.retain(|_, entry| entry.expires_at > now);
        let mut leases: Vec<PathLease> = guard.values().map(|entry| entry.lease.clone()).collect();
        leases.sort_by(|a, b| a.lease_id.cmp(&b.lease_id));
        leases
    }

    /// Active leases owned by one agent.
    pub fn leases_for_agent(&self, agent_id: &str) -> Vec<PathLease> {
        self.active_leases()
            .into_iter()
            .filter(|lease| lease.agent_id == agent_id)
            .collect()
    }
}

/// Normalize a path for advisory prefix comparison.
pub fn normalize_path(raw: &str) -> CoreResult<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(CoreError::Validation("lease path must not be empty".into()));
    }
    if trimmed.len() > 512 {
        return Err(CoreError::Validation(
            "lease path is too long (max 512 characters)".into(),
        ));
    }
    let unified = trimmed.replace('\\', "/");
    let absolute = unified.starts_with('/');
    let mut parts: Vec<String> = Vec::new();
    for part in unified.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                return Err(CoreError::Validation(format!(
                    "lease path must not contain '..': {raw}"
                )))
            }
            other => parts.push(other.to_string()),
        }
    }
    if parts.is_empty() {
        return Err(CoreError::Validation(format!(
            "lease path resolves to an empty path: {raw}"
        )));
    }
    if let Some(first) = parts.first_mut() {
        let bytes = first.as_bytes();
        if bytes.len() == 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic() {
            *first = first.to_ascii_lowercase();
        }
    }
    Ok(if absolute {
        format!("/{}", parts.join("/"))
    } else {
        parts.join("/")
    })
}

fn comparison_key(normalized: &str) -> String {
    normalized.to_ascii_lowercase()
}

fn paths_overlap(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    a.strip_prefix(b).is_some_and(|rest| rest.starts_with('/'))
        || b.strip_prefix(a).is_some_and(|rest| rest.starts_with('/'))
}
