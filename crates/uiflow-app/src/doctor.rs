//! `uiflow doctor`: adapters, packs, policy, audit chain, and daemon reachability.

use serde_json::{json, Value};
use uiflow_adapters::AdapterBundle;
use uiflow_control::verify_chain;
use uiflow_core::{CoreResult, SCHEMA_VERSION_V1};

use crate::daemon::daemon_status_snapshot;
use crate::packs::load_available_packs;
use crate::paths::RuntimeEnv;
use crate::policy::PolicyGate;
use crate::state::{read_active_pack, read_workspace_state};

/// Collect the full diagnostic snapshot.
pub async fn run_doctor(env: &RuntimeEnv) -> CoreResult<Value> {
    let bundle = AdapterBundle::discover_all();
    let mut adapters: Vec<Value> = Vec::new();
    let mut detected = 0usize;
    for (kind, list) in [
        ("terminal", &bundle.terminals),
        ("editor", &bundle.editors),
        ("agent", &bundle.agents),
    ] {
        for adapter in list {
            let is_detected = adapter.detect().await.unwrap_or(false);
            if is_detected {
                detected += 1;
            }
            adapters.push(json!({
                "id": adapter.id(),
                "display_name": adapter.display_name(),
                "kind": kind,
                "detected": is_detected,
            }));
        }
    }

    let packs: Vec<Value> = load_available_packs(&env.bundled_packs_dir, &env.paths.packs_dir())
        .iter()
        .map(|pack| {
            json!({
                "id": pack.id,
                "name": pack.theme.name,
                "version": pack.theme.version,
            })
        })
        .collect();

    let gate = PolicyGate::load_resolved(None, &env.paths);
    let policy = gate.summary();
    let daemon = daemon_status_snapshot(env).await;
    let audit = match verify_chain(env.paths.audit_ledger()) {
        Ok(status) => json!({
            "ok": true,
            "entries": status.entries,
            "head_hash": status.head_hash,
            "ledger": env.paths.audit_ledger().display().to_string(),
        }),
        Err(err) => json!({
            "ok": false,
            "error": err.to_string(),
            "ledger": env.paths.audit_ledger().display().to_string(),
        }),
    };
    let active_pack = read_active_pack(&env.paths)?;
    let workspace = read_workspace_state(&env.paths)?;

    let policy_ok = !matches!(
        policy["state"].as_str().unwrap_or("unconfigured"),
        "load_failed" | "rejected"
    );
    let audit_ok = audit["ok"].as_bool().unwrap_or(false);
    let packs_ok = !packs.is_empty();
    let home_ok = env.paths.uiflow_home().parent().map(|p| p.exists()).unwrap_or(true);
    let ok = policy_ok && audit_ok && packs_ok && home_ok;

    Ok(json!({
        "ok": ok,
        "version": env!("CARGO_PKG_VERSION"),
        "schema_version": SCHEMA_VERSION_V1,
        "uiflow_home": env.paths.uiflow_home().display().to_string(),
        "user_home": env.paths.user_home().display().to_string(),
        "ipc_endpoint": env.endpoint,
        "adapters": {
            "total": bundle.total_count(),
            "detected": detected,
            "items": adapters,
        },
        "packs": packs,
        "policy": policy,
        "audit": audit,
        "active_pack": active_pack.map(|state| json!({
            "pack_id": state.pack_id,
            "theme_id": state.theme_id,
            "workflow_id": state.workflow_id,
            "root": state.root,
        })),
        "workspace": {
            "mode_id": workspace.mode_id,
            "theme_id": workspace.theme_id,
            "avatar_state": crate::state::avatar_state_label(workspace.avatar_state),
        },
        "daemon": daemon,
        "checks": {
            "policy": policy_ok,
            "audit": audit_ok,
            "packs": packs_ok,
            "uiflow_home_parent": home_ok,
        },
    }))
}
