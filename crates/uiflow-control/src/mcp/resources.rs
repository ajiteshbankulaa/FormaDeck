//! MCP resource URIs and definitions.

use serde_json::{json, Value};

pub const RESOURCE_WORKSPACE_CONTEXT: &str = "uiflow://workspace/context";
pub const RESOURCE_SWARM_TOPOLOGY: &str = "uiflow://swarm/topology";
pub const RESOURCE_SKILLS_INSTALLED: &str = "uiflow://skills/installed";
pub const RESOURCE_POLICY_ACTIVE: &str = "uiflow://policy/active";

/// Every resource URI served by `resources/read`.
pub const RESOURCE_URIS: &[&str] = &[
    RESOURCE_WORKSPACE_CONTEXT,
    RESOURCE_SWARM_TOPOLOGY,
    RESOURCE_SKILLS_INSTALLED,
    RESOURCE_POLICY_ACTIVE,
];

/// MCP `resources/list` entries.
pub fn resource_definitions() -> Vec<Value> {
    vec![
        json!({
            "uri": RESOURCE_WORKSPACE_CONTEXT,
            "name": "workspace-context",
            "description": "Workspace root, active policy summary, swarm counts, active leases, equipped skills count, visual signal, and audit head hash.",
            "mimeType": "application/json"
        }),
        json!({
            "uri": RESOURCE_SWARM_TOPOLOGY,
            "name": "swarm-topology",
            "description": "Registered agents, heartbeat liveness, capabilities, and parent links.",
            "mimeType": "application/json"
        }),
        json!({
            "uri": RESOURCE_SKILLS_INSTALLED,
            "name": "skills-installed",
            "description": "Skills equipped by agents, including tier, digest, and execution restrictions.",
            "mimeType": "application/json"
        }),
        json!({
            "uri": RESOURCE_POLICY_ACTIVE,
            "name": "policy-active",
            "description": "Active Ed25519-verified org policy (read-only). Agents can never modify or override org policy.",
            "mimeType": "application/json"
        }),
    ]
}
