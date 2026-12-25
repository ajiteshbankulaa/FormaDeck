//! In-process swarm registry: agent registration, heartbeats, and topology.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use uiflow_core::{CoreError, CoreResult};

use crate::util::{now_rfc3339, random_hex};

/// Default interval at which agents are asked to send heartbeats.
pub const DEFAULT_HEARTBEAT_INTERVAL_MS: u64 = 10_000;
/// Agents that miss heartbeats for this long are reported as not alive.
pub const DEFAULT_HEARTBEAT_TTL_MS: u64 = 30_000;

/// Registration details supplied by `swarm_register`.
#[derive(Debug, Clone, Default)]
pub struct RegisterSpec {
    pub agent_id: String,
    pub role: Option<String>,
    pub capabilities: Vec<String>,
    pub parent_id: Option<String>,
    pub pid: Option<u32>,
}

/// Public view of a registered agent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentRegistration {
    pub agent_id: String,
    pub role: Option<String>,
    pub capabilities: Vec<String>,
    pub parent_id: Option<String>,
    pub pid: Option<u32>,
    pub session_id: String,
    pub registered_at_rfc3339: String,
    pub last_heartbeat_rfc3339: String,
    pub heartbeat_interval_ms: u64,
    pub heartbeat_ttl_ms: u64,
    pub alive: bool,
}

/// Swarm topology snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SwarmTopology {
    pub agents: Vec<AgentRegistration>,
    pub total: usize,
    pub alive: usize,
    pub generated_at_rfc3339: String,
}

#[derive(Debug, Clone)]
struct AgentEntry {
    registration: AgentRegistration,
    last_seen: Instant,
}

/// In-process swarm registry.
#[derive(Debug)]
pub struct SwarmRegistry {
    agents: Mutex<HashMap<String, AgentEntry>>,
    heartbeat_ttl_ms: u64,
}

impl Default for SwarmRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl SwarmRegistry {
    pub fn new() -> Self {
        Self {
            agents: Mutex::new(HashMap::new()),
            heartbeat_ttl_ms: DEFAULT_HEARTBEAT_TTL_MS,
        }
    }

    pub fn with_heartbeat_ttl_ms(heartbeat_ttl_ms: u64) -> Self {
        Self {
            agents: Mutex::new(HashMap::new()),
            heartbeat_ttl_ms: heartbeat_ttl_ms.max(1),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, AgentEntry>> {
        self.agents.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Register (or re-register) an agent with a fresh session id.
    pub fn register(&self, spec: RegisterSpec) -> CoreResult<AgentRegistration> {
        validate_agent_id(&spec.agent_id)?;
        if spec.capabilities.len() > 32 {
            return Err(CoreError::Validation(
                "capabilities may contain at most 32 entries".into(),
            ));
        }
        for capability in &spec.capabilities {
            if capability.trim().is_empty() || capability.len() > 64 {
                return Err(CoreError::Validation(
                    "capability entries must be 1..=64 characters".into(),
                ));
            }
        }
        if let Some(role) = &spec.role {
            if role.len() > 64 {
                return Err(CoreError::Validation("role exceeds 64 characters".into()));
            }
        }
        if let Some(parent_id) = &spec.parent_id {
            validate_agent_id(parent_id)?;
        }

        let now = Instant::now();
        let timestamp = now_rfc3339();
        let mut guard = self.lock();
        let registered_at = guard
            .get(&spec.agent_id)
            .map(|entry| entry.registration.registered_at_rfc3339.clone())
            .unwrap_or_else(|| timestamp.clone());
        let registration = AgentRegistration {
            agent_id: spec.agent_id.clone(),
            role: spec.role,
            capabilities: spec.capabilities,
            parent_id: spec.parent_id,
            pid: spec.pid,
            session_id: format!("swarm-{}", random_hex(8)),
            registered_at_rfc3339: registered_at,
            last_heartbeat_rfc3339: timestamp,
            heartbeat_interval_ms: DEFAULT_HEARTBEAT_INTERVAL_MS,
            heartbeat_ttl_ms: self.heartbeat_ttl_ms,
            alive: true,
        };
        guard.insert(
            spec.agent_id,
            AgentEntry {
                registration: registration.clone(),
                last_seen: now,
            },
        );
        Ok(registration)
    }

    /// Record a heartbeat for a registered agent.
    pub fn heartbeat(&self, agent_id: &str) -> CoreResult<AgentRegistration> {
        self.heartbeat_at(agent_id, Instant::now())
    }

    /// Deterministic heartbeat at a caller-supplied instant.
    pub fn heartbeat_at(&self, agent_id: &str, now: Instant) -> CoreResult<AgentRegistration> {
        let mut guard = self.lock();
        let entry = guard
            .get_mut(agent_id)
            .ok_or_else(|| CoreError::NotFound(format!("agent '{agent_id}' is not registered")))?;
        entry.last_seen = now;
        entry.registration.last_heartbeat_rfc3339 = now_rfc3339();
        entry.registration.alive = true;
        Ok(entry.registration.clone())
    }

    /// Remove an agent from the registry.
    pub fn unregister(&self, agent_id: &str) -> bool {
        self.lock().remove(agent_id).is_some()
    }

    /// Current registration for an agent, with liveness evaluated now.
    pub fn get(&self, agent_id: &str) -> Option<AgentRegistration> {
        self.get_at(agent_id, Instant::now())
    }

    pub fn get_at(&self, agent_id: &str, now: Instant) -> Option<AgentRegistration> {
        let guard = self.lock();
        guard.get(agent_id).map(|entry| self.view(entry, now))
    }

    /// Swarm topology snapshot at the current instant.
    pub fn topology(&self) -> SwarmTopology {
        self.topology_at(Instant::now())
    }

    /// Swarm topology snapshot at a caller-supplied instant.
    pub fn topology_at(&self, now: Instant) -> SwarmTopology {
        let guard = self.lock();
        let mut agents: Vec<AgentRegistration> = guard
            .values()
            .map(|entry| self.view(entry, now))
            .collect();
        agents.sort_by(|a, b| a.agent_id.cmp(&b.agent_id));
        let alive = agents.iter().filter(|agent| agent.alive).count();
        SwarmTopology {
            total: agents.len(),
            alive,
            agents,
            generated_at_rfc3339: now_rfc3339(),
        }
    }

    fn view(&self, entry: &AgentEntry, now: Instant) -> AgentRegistration {
        let mut registration = entry.registration.clone();
        let ttl = Duration::from_millis(self.heartbeat_ttl_ms);
        registration.alive = now.saturating_duration_since(entry.last_seen) <= ttl;
        registration
    }
}

fn validate_agent_id(agent_id: &str) -> CoreResult<()> {
    let trimmed = agent_id.trim();
    if trimmed.is_empty() || trimmed.len() > 64 {
        return Err(CoreError::Validation(
            "agent_id must be 1..=64 characters".into(),
        ));
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | ':'))
    {
        return Err(CoreError::Validation(
            "agent_id may only contain letters, digits, '.', '_', '-', ':'".into(),
        ));
    }
    Ok(())
}
