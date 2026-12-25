//! Agent-first MCP tools. INVARIANT: an MCP agent can never self-approve an
//! L3 shim or override an active org policy. There is no approval or
//! policy-mutation tool, approval-like arguments are rejected, and
//! `request_escalation` only returns what the human/broker decides.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde_json::{json, Map, Value};
use uiflow_core::{
    sha256_hex, AuditActor, AuditActorKind, AuditDecision, AvatarState, CapabilityTier, Event,
    EventSeverity, PolicyEffect,
};

use crate::audit::pending_entry;
use crate::escalation::select_escalation_channel;
use crate::mcp::skills::SkillSpec;
use crate::mcp::state::{ControlPlane, VisualSignal};
use crate::mcp::swarm::RegisterSpec;
use crate::policy::PolicyVerdict;
use crate::util::{
    now_rfc3339, parse_severity, parse_tier, random_hex, severity_str,
};

/// Tool names exposed via `tools/list`.
pub const TOOL_NAMES: &[&str] = &[
    "swarm_register",
    "swarm_heartbeat",
    "lease_paths",
    "release_paths",
    "equip_skills",
    "request_escalation",
    "set_visual_signal",
];

const FORBIDDEN_ARG_KEYS: &[&str] = &[
    "approved",
    "approve",
    "approval",
    "decision",
    "resolution",
    "resolve",
    "self_approve",
    "override_policy",
    "policy_override",
    "set_policy",
    "force_allow",
    "override",
];

const FORBIDDEN_TOOL_NAMES: &[&str] = &[
    "approve_escalation",
    "resolve_escalation",
    "self_approve",
    "override_policy",
    "set_policy",
    "update_policy",
    "grant_l3",
    "force_allow",
];

/// Outcome of a tool invocation before MCP content wrapping.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolResult {
    pub is_error: bool,
    pub value: Value,
}

impl ToolResult {
    pub fn ok(value: Value) -> Self {
        Self {
            is_error: false,
            value,
        }
    }

    pub fn err(message: impl Into<String>) -> Self {
        Self {
            is_error: true,
            value: json!({ "error": message.into() }),
        }
    }
}

/// True when a tool name attempts approval or policy mutation.
pub fn is_forbidden_tool_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    FORBIDDEN_TOOL_NAMES.contains(&lower.as_str())
        || lower.contains("approve")
        || lower.contains("policy")
        || lower.contains("override")
}

/// Recursively detect approval/override-style argument keys.
pub fn find_forbidden_arg(args: &Value) -> Option<String> {
    match args {
        Value::Object(map) => {
            for (key, value) in map {
                let lower = key.to_ascii_lowercase();
                if FORBIDDEN_ARG_KEYS.iter().any(|forbidden| {
                    lower == *forbidden || lower.ends_with(&format!("_{forbidden}"))
                }) {
                    return Some(key.clone());
                }
                if let Some(found) = find_forbidden_arg(value) {
                    return Some(found);
                }
            }
            None
        }
        Value::Array(items) => items.iter().find_map(find_forbidden_arg),
        _ => None,
    }
}

/// MCP `tools/list` definitions.
pub fn tool_definitions() -> Vec<Value> {
    vec![
        json!({
            "name": "swarm_register",
            "description": "Register this agent with the local swarm registry and receive a session id and heartbeat cadence.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "agent_id": { "type": "string", "minLength": 1, "maxLength": 64 },
                    "role": { "type": "string", "maxLength": 64 },
                    "capabilities": { "type": "array", "items": { "type": "string", "maxLength": 64 }, "maxItems": 32 },
                    "parent_id": { "type": "string", "maxLength": 64 },
                    "pid": { "type": "integer", "minimum": 0 }
                },
                "required": ["agent_id"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "swarm_heartbeat",
            "description": "Refresh liveness for a registered agent and return swarm counts.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "agent_id": { "type": "string", "minLength": 1, "maxLength": 64 }
                },
                "required": ["agent_id"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "lease_paths",
            "description": "Advisory path-prefix lease with TTL. Grants all requested paths or reports conflicting leases from other agents.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "agent_id": { "type": "string", "minLength": 1, "maxLength": 64 },
                    "paths": { "type": "array", "items": { "type": "string" }, "minItems": 1, "maxItems": 64 },
                    "ttl_secs": { "type": "integer", "minimum": 1, "maximum": 3600, "default": 60 },
                    "reason": { "type": "string", "maxLength": 256 }
                },
                "required": ["agent_id", "paths"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "release_paths",
            "description": "Release advisory leases owned by this agent, optionally filtered by lease_id or paths.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "agent_id": { "type": "string", "minLength": 1, "maxLength": 64 },
                    "lease_id": { "type": "string" },
                    "paths": { "type": "array", "items": { "type": "string" } }
                },
                "required": ["agent_id"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "equip_skills",
            "description": "Record skills available to this agent. Skills are stored as metadata with a SHA-256 digest and are never executed by the MCP server; L3_SHIM skills are marked non-executable.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "agent_id": { "type": "string", "minLength": 1, "maxLength": 64 },
                    "skills": {
                        "type": "array",
                        "minItems": 1,
                        "maxItems": 64,
                        "items": {
                            "type": "object",
                            "properties": {
                                "id": { "type": "string", "minLength": 1, "maxLength": 64 },
                                "name": { "type": "string", "minLength": 1, "maxLength": 120 },
                                "description": { "type": "string", "maxLength": 1000 },
                                "version": { "type": "string", "maxLength": 32 },
                                "capability_tier": { "type": "string", "enum": ["L1_THEME", "L2_WORKFLOW", "L3_SHIM"] },
                                "content": { "type": "string", "maxLength": 65536 }
                            },
                            "required": ["id", "name"],
                            "additionalProperties": false
                        }
                    }
                },
                "required": ["agent_id", "skills"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "request_escalation",
            "description": "Request human approval for an L3_SHIM action. The call awaits the human decision (local UI or signed webhook) and falls back to the policy-defined effect on timeout. Agents cannot approve their own request.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "agent_id": { "type": "string", "minLength": 1, "maxLength": 64 },
                    "action": { "type": "string", "minLength": 1, "maxLength": 200 },
                    "target": { "type": "string", "minLength": 1, "maxLength": 200 },
                    "reason": { "type": "string", "minLength": 1, "maxLength": 2000 },
                    "capability_tier": { "type": "string", "enum": ["L3_SHIM"], "default": "L3_SHIM" },
                    "severity": { "type": "string", "enum": ["debug", "info", "warn", "error", "critical"], "default": "warn" },
                    "timeout_secs": { "type": "integer", "minimum": 1, "maximum": 86400 },
                    "metadata": { "type": "object" }
                },
                "required": ["agent_id", "action", "target", "reason"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "set_visual_signal",
            "description": "Set the companion overlay visual state (avatar animation hint). This never changes policy, approvals, or audit state.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "agent_id": { "type": "string", "minLength": 1, "maxLength": 64 },
                    "state": {
                        "type": "string",
                        "enum": ["idle", "thinking", "working", "success", "warning", "error", "waiting_approval", "sleeping"]
                    },
                    "label": { "type": "string", "maxLength": 120 }
                },
                "required": ["agent_id", "state"],
                "additionalProperties": false
            }
        }),
    ]
}

fn require_object(args: &Value) -> Result<&Map<String, Value>, String> {
    args.as_object()
        .ok_or_else(|| "arguments must be a JSON object".to_string())
}

fn opt_str(args: &Map<String, Value>, key: &str) -> Result<Option<String>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(value)) => Ok(Some(value.clone())),
        Some(_) => Err(format!("'{key}' must be a string")),
    }
}

fn req_str(args: &Map<String, Value>, key: &str) -> Result<String, String> {
    match opt_str(args, key)? {
        Some(value) if !value.trim().is_empty() => Ok(value),
        _ => Err(format!("'{key}' is required and must be a non-empty string")),
    }
}

fn opt_u64(args: &Map<String, Value>, key: &str) -> Result<Option<u64>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => value
            .as_u64()
            .map(Some)
            .ok_or_else(|| format!("'{key}' must be a non-negative integer")),
    }
}

fn opt_string_array(args: &Map<String, Value>, key: &str) -> Result<Vec<String>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(items)) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                let text = item
                    .as_str()
                    .ok_or_else(|| format!("'{key}' must be an array of strings"))?;
                out.push(text.to_string());
            }
            Ok(out)
        }
        Some(_) => Err(format!("'{key}' must be an array of strings")),
    }
}

fn publish_control_event(plane: &ControlPlane, kind: &str, severity: EventSeverity, payload: Value) {
    let event = Event {
        id: format!("evt-{}", random_hex(8)),
        kind: kind.to_string(),
        source: "control-plane".to_string(),
        severity,
        timestamp_rfc3339: now_rfc3339(),
        payload,
    };
    plane.event_bus.publish(event);
}

/// Append a control-plane audit entry attributed to an agent.
#[allow(clippy::too_many_arguments)]
async fn audit_agent_action(
    plane: &ControlPlane,
    agent_id: &str,
    action: &str,
    target: &str,
    tier: CapabilityTier,
    decision: AuditDecision,
    policy_id: Option<String>,
    reason: String,
    metadata: Map<String, Value>,
) {
    let entry = pending_entry(
        AuditActor {
            kind: AuditActorKind::Agent,
            id: agent_id.to_string(),
            session_id: None,
        },
        action,
        target,
        tier,
        decision,
        policy_id,
        reason,
        metadata,
    );
    if let Err(err) = plane.audit.record(entry).await {
        tracing::warn!("failed to record audit entry: {err}");
    }
}

/// Execute an MCP tool call and audit the outcome.
pub async fn call_tool(plane: &Arc<ControlPlane>, name: &str, arguments: Value) -> ToolResult {
    let args = if arguments.is_null() {
        json!({})
    } else {
        arguments
    };
    let actor_id = args
        .get("agent_id")
        .and_then(Value::as_str)
        .unwrap_or("mcp-client")
        .to_string();
    let target_for_audit = args
        .get("target")
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty())
        .unwrap_or(&actor_id)
        .to_string();
    let tier_for_audit = args
        .get("capability_tier")
        .or_else(|| args.get("tier"))
        .and_then(Value::as_str)
        .and_then(parse_tier)
        .unwrap_or(CapabilityTier::L2Workflow);

    let mut audit_meta = Map::new();
    audit_meta.insert("tool".to_string(), json!(name));
    let serialized_args = serde_json::to_string(&args).unwrap_or_default();
    audit_meta.insert(
        "arguments_sha256".to_string(),
        json!(sha256_hex(serialized_args.as_bytes())),
    );
    if let Some(keys) = args.as_object() {
        let mut keys: Vec<&String> = keys.keys().collect();
        keys.sort();
        audit_meta.insert("argument_keys".to_string(), json!(keys));
    }

    // INVARIANT: no self-approval of L3 shims or org-policy overrides via MCP.
    if is_forbidden_tool_name(name) {
        let reason = format!(
            "forbidden: MCP agents cannot approve escalations or override org policy (tool '{name}')"
        );
        audit_meta.insert("is_error".to_string(), json!(true));
        audit_agent_action(
            plane,
            &actor_id,
            &format!("mcp.tool.{name}"),
            &target_for_audit,
            CapabilityTier::L3Shim,
            AuditDecision::Deny,
            plane
                .evaluator
                .active_policy()
                .map(|policy| policy.policy_id.clone()),
            reason.clone(),
            audit_meta,
        )
        .await;
        return ToolResult::err(reason);
    }
    if let Some(forbidden_key) = find_forbidden_arg(&args) {
        let reason = format!(
            "forbidden: argument '{forbidden_key}' is not allowed; MCP agents cannot approve their own escalations or override org policy"
        );
        audit_meta.insert("is_error".to_string(), json!(true));
        audit_agent_action(
            plane,
            &actor_id,
            &format!("mcp.tool.{name}"),
            &target_for_audit,
            tier_for_audit,
            AuditDecision::Deny,
            plane
                .evaluator
                .active_policy()
                .map(|policy| policy.policy_id.clone()),
            reason.clone(),
            audit_meta,
        )
        .await;
        return ToolResult::err(reason);
    }
    if !TOOL_NAMES.contains(&name) {
        let reason = format!("unknown tool '{name}'");
        audit_meta.insert("is_error".to_string(), json!(true));
        audit_agent_action(
            plane,
            &actor_id,
            &format!("mcp.tool.{name}"),
            &target_for_audit,
            tier_for_audit,
            AuditDecision::Error,
            None,
            reason.clone(),
            audit_meta,
        )
        .await;
        return ToolResult::err(reason);
    }

    let dispatch_result = match name {
        "swarm_register" => handle_swarm_register(plane, &args),
        "swarm_heartbeat" => handle_swarm_heartbeat(plane, &args),
        "lease_paths" => handle_lease_paths(plane, &args),
        "release_paths" => handle_release_paths(plane, &args),
        "equip_skills" => handle_equip_skills(plane, &args),
        "request_escalation" => handle_request_escalation(plane, &args, &actor_id).await,
        "set_visual_signal" => handle_set_visual_signal(plane, &args),
        other => Err(format!("unknown tool '{other}'")),
    };
    let result = match dispatch_result {
        Ok(value) => ToolResult::ok(value),
        Err(message) => ToolResult::err(message),
    };

    let is_escalation_tool = name == "request_escalation";
    let policy_id = if is_escalation_tool {
        result
            .value
            .get("policy_id")
            .and_then(Value::as_str)
            .map(str::to_string)
    } else {
        None
    };
    let (decision, reason) = if result.is_error {
        (
            AuditDecision::Error,
            result
                .value
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("tool call failed")
                .to_string(),
        )
    } else if is_escalation_tool {
        let escalated = result
            .value
            .get("escalated")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if escalated {
            (
                AuditDecision::Escalated,
                format!(
                    "escalation {} approved={} responder={}",
                    result
                        .value
                        .get("request_id")
                        .and_then(Value::as_str)
                        .unwrap_or("unknown"),
                    result
                        .value
                        .get("approved")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                    result
                        .value
                        .get("responder")
                        .and_then(Value::as_str)
                        .unwrap_or("unknown")
                ),
            )
        } else {
            (
                AuditDecision::Deny,
                result
                    .value
                    .get("reason")
                    .and_then(Value::as_str)
                    .unwrap_or("escalation denied by policy")
                    .to_string(),
            )
        }
    } else {
        (AuditDecision::Allow, format!("tool '{name}' completed"))
    };
    audit_meta.insert("is_error".to_string(), json!(result.is_error));
    if let Some(policy_id) = &policy_id {
        audit_meta.insert("policy_id".to_string(), json!(policy_id));
    }
    audit_agent_action(
        plane,
        &actor_id,
        &format!("mcp.tool.{name}"),
        &target_for_audit,
        tier_for_audit,
        decision,
        policy_id,
        reason,
        audit_meta,
    )
    .await;

    result
}

fn handle_swarm_register(plane: &ControlPlane, args: &Value) -> Result<Value, String> {
    let map = require_object(args)?;
    let agent_id = req_str(map, "agent_id")?;
    let role = opt_str(map, "role")?;
    let parent_id = opt_str(map, "parent_id")?;
    let capabilities = opt_string_array(map, "capabilities")?;
    let pid = match map.get("pid") {
        None | Some(Value::Null) => None,
        Some(value) => Some(
            value
                .as_u64()
                .filter(|pid| *pid <= u64::from(u32::MAX))
                .ok_or_else(|| "'pid' must be an integer between 0 and 4294967295".to_string())?
                as u32,
        ),
    };
    let registration = plane
        .swarm
        .register(RegisterSpec {
            agent_id,
            role,
            capabilities,
            parent_id,
            pid,
        })
        .map_err(|err| err.to_string())?;
    Ok(json!({
        "registration": registration,
        "instructions": "Send swarm_heartbeat at the returned heartbeat_interval_ms to stay alive."
    }))
}

fn handle_swarm_heartbeat(plane: &ControlPlane, args: &Value) -> Result<Value, String> {
    let map = require_object(args)?;
    let agent_id = req_str(map, "agent_id")?;
    let registration = plane
        .swarm
        .heartbeat(&agent_id)
        .map_err(|err| err.to_string())?;
    let topology = plane.swarm.topology();
    Ok(json!({
        "registration": registration,
        "swarm": {
            "total": topology.total,
            "alive": topology.alive
        }
    }))
}

fn handle_lease_paths(plane: &ControlPlane, args: &Value) -> Result<Value, String> {
    let map = require_object(args)?;
    let agent_id = req_str(map, "agent_id")?;
    let paths = opt_string_array(map, "paths")?;
    if paths.is_empty() {
        return Err("'paths' is required and must contain at least one path".to_string());
    }
    let ttl_secs = opt_u64(map, "ttl_secs")?.unwrap_or(60);
    let reason = opt_str(map, "reason")?;
    let outcome = plane
        .leases
        .lease_paths(&agent_id, &paths, ttl_secs, reason)
        .map_err(|err| err.to_string())?;
    serde_json::to_value(outcome).map_err(|err| err.to_string())
}

fn handle_release_paths(plane: &ControlPlane, args: &Value) -> Result<Value, String> {
    let map = require_object(args)?;
    let agent_id = req_str(map, "agent_id")?;
    let lease_id = opt_str(map, "lease_id")?;
    let paths = match map.get("paths") {
        None | Some(Value::Null) => None,
        Some(_) => Some(opt_string_array(map, "paths")?),
    };
    let released = plane
        .leases
        .release_paths(&agent_id, lease_id.as_deref(), paths.as_deref());
    let remaining = plane.leases.leases_for_agent(&agent_id);
    Ok(json!({
        "released": released,
        "remaining_leases": remaining
    }))
}

fn handle_equip_skills(plane: &ControlPlane, args: &Value) -> Result<Value, String> {
    let map = require_object(args)?;
    let agent_id = req_str(map, "agent_id")?;
    let raw_skills = match map.get("skills") {
        Some(Value::Array(items)) => items,
        _ => return Err("'skills' is required and must be an array".to_string()),
    };
    let mut specs = Vec::with_capacity(raw_skills.len());
    for raw in raw_skills {
        let skill = raw
            .as_object()
            .ok_or_else(|| "each skill must be a JSON object".to_string())?;
        let id = req_str(skill, "id")?;
        let name = req_str(skill, "name")?;
        let description = opt_str(skill, "description")?;
        let version = opt_str(skill, "version")?;
        let content = opt_str(skill, "content")?;
        let capability_tier = match opt_str(skill, "capability_tier")? {
            Some(raw_tier) => Some(
                parse_tier(&raw_tier)
                    .ok_or_else(|| format!("invalid capability_tier '{raw_tier}'"))?,
            ),
            None => None,
        };
        specs.push(SkillSpec {
            id,
            name,
            description,
            version,
            capability_tier,
            content,
        });
    }
    let equipped = plane
        .skills
        .equip(&agent_id, specs)
        .map_err(|err| err.to_string())?;
    Ok(json!({
        "equipped": equipped,
        "total": equipped.len(),
        "note": "Skills are recorded as metadata only; the MCP server never executes skill content."
    }))
}

fn handle_set_visual_signal(plane: &ControlPlane, args: &Value) -> Result<Value, String> {
    let map = require_object(args)?;
    let agent_id = req_str(map, "agent_id")?;
    let state_raw = req_str(map, "state")?.to_ascii_lowercase();
    let state: AvatarState = serde_json::from_value(Value::String(state_raw.clone()))
        .map_err(|_| format!("invalid visual state '{state_raw}'"))?;
    let label = opt_str(map, "label")?.filter(|value| value.len() <= 120);
    let signal = VisualSignal {
        agent_id,
        state,
        label,
        updated_at_rfc3339: now_rfc3339(),
    };
    plane
        .visual
        .set(signal.clone())
        .map_err(|err| err.to_string())?;
    Ok(json!({
        "visual_signal": signal,
        "note": "Visual signals update the companion overlay only; they cannot change policy or approvals."
    }))
}

async fn handle_request_escalation(
    plane: &ControlPlane,
    args: &Value,
    actor_id: &str,
) -> Result<Value, String> {
    let map = require_object(args)?;
    let agent_id = req_str(map, "agent_id")?;
    let action = req_str(map, "action")?;
    let target = req_str(map, "target")?;
    let reason = req_str(map, "reason")?;
    if action.len() > 200 || target.len() > 200 {
        return Err("action and target must be at most 200 characters".to_string());
    }
    if reason.len() > 2000 {
        return Err("reason exceeds 2000 characters".to_string());
    }
    let tier_raw = match opt_str(map, "capability_tier")? {
        Some(tier) => tier,
        None => opt_str(map, "tier")?.unwrap_or_else(|| "L3_SHIM".to_string()),
    };
    let tier = parse_tier(&tier_raw).ok_or_else(|| format!("invalid capability_tier '{tier_raw}'"))?;
    if tier != CapabilityTier::L3Shim {
        return Err(
            "request_escalation is only valid for L3_SHIM actions; lower tiers are evaluated by policy"
                .to_string(),
        );
    }
    let severity_raw = opt_str(map, "severity")?.unwrap_or_else(|| "warn".to_string());
    let severity = parse_severity(&severity_raw)
        .ok_or_else(|| format!("invalid severity '{severity_raw}'"))?;
    let metadata_value = match map.get("metadata") {
        None | Some(Value::Null) => json!({}),
        Some(Value::Object(object)) => Value::Object(object.clone()),
        Some(_) => return Err("'metadata' must be an object".to_string()),
    };
    let metadata_text = serde_json::to_string(&metadata_value).map_err(|err| err.to_string())?;
    if metadata_text.len() > 16 * 1024 {
        return Err("metadata exceeds 16 KiB".to_string());
    }
    let mut metadata: BTreeMap<String, Value> = serde_json::from_value(metadata_value)
        .map_err(|_| "metadata must be a JSON object".to_string())?;
    metadata.insert("agent_id".to_string(), json!(agent_id));

    let evaluation = plane.evaluator.evaluate_action(&action, &target, tier);
    if evaluation.verdict == PolicyVerdict::Deny {
        let mut meta = Map::new();
        meta.insert("policy_verdict".to_string(), json!("deny"));
        audit_agent_action(
            plane,
            &agent_id,
            "escalation.requested",
            &target,
            tier,
            AuditDecision::Deny,
            evaluation.policy_id.clone(),
            format!("policy denied escalation for {action}: {}", evaluation.reason),
            meta,
        )
        .await;
        return Ok(json!({
            "escalated": false,
            "approved": false,
            "outcome": "denied_by_policy",
            "policy_verdict": evaluation.verdict.as_str(),
            "policy_id": evaluation.policy_id,
            "reason": evaluation.reason
        }));
    }

    // Validate the agent's optional timeout hint, but never let it shorten or
    // bypass the timeout of the policy-matched escalation channel.
    let requested_timeout = opt_u64(map, "timeout_secs")?;
    if let Some(value) = requested_timeout {
        if !(1..=86_400).contains(&value) {
            return Err("'timeout_secs' must be between 1 and 86400".to_string());
        }
    }
    let active_policy = plane.evaluator.active_policy();
    let channel = select_escalation_channel(active_policy, severity).cloned();
    let (timeout_secs, fallback_approved) = match &channel {
        Some(channel) => (
            channel.timeout_secs.clamp(1, 86_400),
            channel.fallback_effect == PolicyEffect::Allow,
        ),
        // No matching policy channel: local human prompt with fail-closed
        // fallback; only here is the agent timeout hint used.
        None => (requested_timeout.unwrap_or(300), false),
    };

    let request_id = format!("esc-{}", random_hex(8));
    let request = uiflow_core::EscalationRequest {
        request_id: request_id.clone(),
        action: action.clone(),
        target: target.clone(),
        capability_tier: tier,
        severity,
        reason: reason.clone(),
        metadata,
        timeout_secs,
    };

    let mut requested_meta = Map::new();
    requested_meta.insert("request_id".to_string(), json!(request_id));
    requested_meta.insert("severity".to_string(), json!(severity_str(severity)));
    requested_meta.insert("timeout_secs".to_string(), json!(timeout_secs));
    requested_meta.insert("fallback_approved".to_string(), json!(fallback_approved));
    if let Some(channel) = &channel {
        requested_meta.insert("channel_id".to_string(), json!(channel.id));
        requested_meta.insert("channel_kind".to_string(), json!(&channel.kind));
    }
    audit_agent_action(
        plane,
        &agent_id,
        "escalation.requested",
        &target,
        tier,
        AuditDecision::Escalated,
        evaluation.policy_id.clone(),
        format!("{actor_id} requested human approval for {action}: {reason}"),
        requested_meta.clone(),
    )
    .await;
    publish_control_event(
        plane,
        "escalation.requested",
        EventSeverity::Warn,
        json!({
            "request_id": request_id,
            "agent_id": agent_id,
            "action": action,
            "target": target,
            "timeout_secs": timeout_secs
        }),
    );

    let response = plane
        .dispatcher
        .dispatch(plane.evaluator.active_policy(), request, "mcp-agent")
        .await;

    let decision = if response.approved {
        AuditDecision::Allow
    } else {
        AuditDecision::Deny
    };
    let mut resolved_meta = requested_meta;
    resolved_meta.insert("approved".to_string(), json!(response.approved));
    resolved_meta.insert("responder".to_string(), json!(response.responder));
    audit_agent_action(
        plane,
        &agent_id,
        "escalation.resolved",
        &target,
        tier,
        decision,
        evaluation.policy_id.clone(),
        format!(
            "escalation {request_id} resolved by {}: approved={}",
            response.responder, response.approved
        ),
        resolved_meta,
    )
    .await;
    publish_control_event(
        plane,
        "escalation.resolved",
        if response.approved {
            EventSeverity::Info
        } else {
            EventSeverity::Warn
        },
        json!({
            "request_id": request_id,
            "agent_id": agent_id,
            "approved": response.approved,
            "responder": response.responder
        }),
    );

    Ok(json!({
        "escalated": true,
        "request_id": request_id,
        "approved": response.approved,
        "responder": response.responder,
        "note": response.note,
        "responded_at_rfc3339": response.responded_at_rfc3339,
        "policy_verdict": evaluation.verdict.as_str(),
        "policy_id": evaluation.policy_id,
        "effect": if response.approved { "allow" } else { "deny" }
    }))
}
