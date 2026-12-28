//! Native Tauri v2 host for the FormaDeck Edge Command Rail.
//!
//! Launches directly as a single lightweight, edge-docked transparent HUD
//! providing unified Projects, Chats, Tasks, and Cloud/Deploy control across
//! local dev tools and coding agents.

mod adapters;
mod bridge;
mod chat;
mod connections;
mod daemon;
mod escalation;
mod governance;
mod licensing;
mod overlays;
mod sessions;
mod supervisor;
mod swarm;

use serde_json::Value;
use tauri::Manager;

#[tauri::command]
async fn rail_shortcut(app: tauri::AppHandle, enabled: bool) -> Result<(), String> {
    use tauri::Emitter;
    use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

    let shortcuts = app.global_shortcut();
    let key = "CommandOrControl+Shift+Space";
    if shortcuts.is_registered(key) == enabled {
        return Ok(());
    }
    if !enabled {
        return shortcuts.unregister(key).map_err(|e| e.to_string());
    }
    shortcuts.on_shortcut(key, |app, _, event| {
        if event.state == ShortcutState::Pressed {
            if let Some(window) = app.get_webview_window(overlays::MAIN_LABEL) {
                let _ = window.show();
                let _ = window.set_focus();
                let _ = window.emit("formadeck:summon", ());
            }
        }
    }).map_err(|e| e.to_string())
}

#[tauri::command]
fn pending_requests(runtime: tauri::State<'_, bridge::BridgeRuntime>) -> Vec<Value> {
    runtime.pending_escalations()
}

#[tauri::command]
async fn uiflow_ipc_snapshot() -> daemon::DaemonSnapshot {
    match tauri::async_runtime::spawn_blocking(daemon::snapshot).await {
        Ok(snapshot) => snapshot,
        Err(err) => daemon::disconnected_snapshot(format!("Bridge task failed: {err}")),
    }
}

#[tauri::command]
async fn uiflow_resolve_escalation(
    runtime: tauri::State<'_, bridge::BridgeRuntime>,
    source: String,
    request_id: String,
    approved: bool,
    note: Option<String>,
) -> Result<Value, String> {
    match source.as_str() {
        "embedded" => return runtime
            .resolve_embedded_escalation(&request_id, approved, note)
            .unwrap_or_else(|| Err("Embedded request is no longer pending".into())),
        "daemon" => {}
        _ => return Err("Unknown approval source".into()),
    }
    match tauri::async_runtime::spawn_blocking(move || {
        daemon::resolve_escalation(&request_id, approved, note.as_deref())
    })
    .await
    {
        Ok(result) => result,
        Err(err) => Err(format!("Bridge task failed: {err}")),
    }
}

#[tauri::command]
async fn uiflow_live_activity(
    runtime: tauri::State<'_, bridge::BridgeRuntime>,
) -> Result<bridge::LiveActivitySnapshot, String> {
    let rt = runtime.inner().clone();
    tauri::async_runtime::spawn_blocking(move || bridge::live_activity(&rt))
        .await
        .map_err(|err| format!("Live activity task failed: {err}"))
}

#[tauri::command]
async fn uiflow_list_projects() -> Result<Vec<bridge::ProjectInfo>, String> {
    tauri::async_runtime::spawn_blocking(bridge::list_projects)
        .await
        .map_err(|err| format!("Projects scan task failed: {err}"))
}

#[tauri::command]
async fn uiflow_deployments_status(
    repo_root: Option<String>,
) -> Result<bridge::DeploymentsSnapshot, String> {
    tauri::async_runtime::spawn_blocking(move || bridge::deployments_status(repo_root))
        .await
        .map_err(|err| format!("Deployments status task failed: {err}"))
}

#[tauri::command]
async fn uiflow_session_transcript(
    source: String,
    session_id: String,
) -> Result<Vec<bridge::SessionTranscriptEntry>, String> {
    tauri::async_runtime::spawn_blocking(move || bridge::session_transcript(source, session_id))
        .await
        .map_err(|err| format!("Session transcript task failed: {err}"))?
}

#[tauri::command]
async fn uiflow_scan_all_sessions(
    custom_sources: Option<Vec<sessions::CustomSessionSource>>,
) -> Result<Vec<sessions::SyncedAgentSession>, String> {
    let custom = custom_sources.unwrap_or_default();
    tauri::async_runtime::spawn_blocking(move || sessions::scan_all_sessions(custom))
        .await
        .map_err(|err| format!("Session scan task failed: {err}"))
}

#[tauri::command]
async fn uiflow_read_session_file(
    path: String,
    custom_roots: Option<Vec<String>>,
) -> Result<Vec<bridge::SessionTranscriptEntry>, String> {
    let roots = custom_roots.unwrap_or_default();
    tauri::async_runtime::spawn_blocking(move || sessions::read_session_file(path, roots))
        .await
        .map_err(|err| format!("Session file task failed: {err}"))?
}

#[tauri::command]
async fn uiflow_run_quick_command(
    command: String,
    target: Option<String>,
    cwd: Option<String>,
) -> Result<bridge::QuickCommandResult, String> {
    tauri::async_runtime::spawn_blocking(move || bridge::run_quick_command(command, target, cwd))
        .await
        .map_err(|err| format!("Command task failed: {err}"))?
}

#[tauri::command]
async fn uiflow_docker_action(container: String, action: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || bridge::docker_action(container, action))
        .await
        .map_err(|err| format!("Docker task failed: {err}"))?
}

#[tauri::command]
async fn uiflow_focus_app(app_name: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || bridge::focus_app(app_name))
        .await
        .map_err(|err| format!("Focus task failed: {err}"))?
}

#[tauri::command]
async fn uiflow_git_details(
    repo_root: Option<String>,
) -> Result<bridge::GitDetailsSnapshot, String> {
    tauri::async_runtime::spawn_blocking(move || bridge::git_details(repo_root))
        .await
        .map_err(|err| format!("Git details task failed: {err}"))?
}

#[tauri::command]
async fn uiflow_git_file_diff(
    repo_root: Option<String>,
    file_path: String,
) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || bridge::git_file_diff(repo_root, file_path))
        .await
        .map_err(|err| format!("Git diff task failed: {err}"))?
}

#[tauri::command]
async fn uiflow_git_create_worktree(
    repo_root: Option<String>,
    branch: String,
) -> Result<bridge::GitWorktreeInfo, String> {
    tauri::async_runtime::spawn_blocking(move || bridge::git_create_worktree(repo_root, branch))
        .await
        .map_err(|err| format!("Create worktree task failed: {err}"))?
}

#[tauri::command]
async fn uiflow_git_remove_worktree(
    repo_root: Option<String>,
    worktree_path: String,
) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        bridge::git_remove_worktree(repo_root, worktree_path)
    })
    .await
    .map_err(|err| format!("Remove worktree task failed: {err}"))?
}

#[tauri::command]
async fn uiflow_git_commit_all(
    repo_root: Option<String>,
    message: String,
) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || bridge::git_commit_all(repo_root, message))
        .await
        .map_err(|err| format!("Git commit task failed: {err}"))?
}

#[tauri::command]
async fn uiflow_kill_process(pid: u32) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || bridge::kill_process(pid))
        .await
        .map_err(|err| format!("Kill process task failed: {err}"))?
}

#[tauri::command]
async fn uiflow_open_local_url(url: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || bridge::open_local_url(url))
        .await
        .map_err(|err| format!("Open URL task failed: {err}"))?
}

#[tauri::command]
async fn uiflow_open_external_url(url: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || bridge::open_external_url(url))
        .await
        .map_err(|err| format!("Open URL task failed: {err}"))?
}

#[tauri::command]
fn uiflow_get_rail_config(
    store: tauri::State<'_, overlays::RailStateStore>,
) -> overlays::EdgeRailConfig {
    store.get_config()
}

#[tauri::command]
async fn uiflow_update_rail_config(
    app: tauri::AppHandle,
    store: tauri::State<'_, overlays::RailStateStore>,
    config: overlays::EdgeRailConfig,
) -> Result<overlays::EdgeRailConfig, String> {
    overlays::update_rail_config(&app, &store, config)
}

#[tauri::command]
async fn uiflow_set_rail_expanded(
    app: tauri::AppHandle,
    store: tauri::State<'_, overlays::RailStateStore>,
    expanded: bool,
) -> Result<(), String> {
    overlays::set_rail_expanded(&app, &store, expanded)
}

#[tauri::command]
async fn uiflow_open_popout(app: tauri::AppHandle, tab: Option<String>) -> Result<(), String> {
    overlays::open_popout_window(&app, tab)
}

#[tauri::command]
async fn uiflow_set_popout_always_on_top(
    app: tauri::AppHandle,
    pinned: bool,
) -> Result<(), String> {
    overlays::set_popout_always_on_top(&app, pinned)
}

#[tauri::command]
fn uiflow_quit_app(app: tauri::AppHandle) {
    app.exit(0);
}

#[tauri::command]
fn uiflow_swarm_snapshot(hub: tauri::State<'_, swarm::SwarmHub>) -> swarm::SwarmSnapshot {
    hub.snapshot()
}

#[tauri::command]
fn uiflow_swarm_set_mode(
    hub: tauri::State<'_, swarm::SwarmHub>,
    mode: String,
) -> Result<String, String> {
    hub.set_mode(mode)
}

#[tauri::command]
fn uiflow_swarm_release_lock(
    hub: tauri::State<'_, swarm::SwarmHub>,
    lock_id: String,
) -> bool {
    hub.release_lock_by_id(&lock_id)
}

#[tauri::command]
fn uiflow_swarm_post_note(
    hub: tauri::State<'_, swarm::SwarmHub>,
    project_path: String,
    author_agent: String,
    kind: String,
    body: String,
) -> Result<swarm::BlackboardNote, String> {
    hub.post_note(&project_path, &author_agent, &kind, &body, Vec::new())
}

#[tauri::command]
fn uiflow_swarm_answer_question(
    hub: tauri::State<'_, swarm::SwarmHub>,
    id: String,
    answer: String,
) -> Result<swarm::SwarmQuestion, String> {
    hub.answer_question(&id, &answer)
}

#[tauri::command]
fn uiflow_swarm_dismiss_question(hub: tauri::State<'_, swarm::SwarmHub>, id: String) -> bool {
    hub.dismiss_question(&id)
}

#[tauri::command]
async fn uiflow_swarm_verify_task(
    hub: tauri::State<'_, swarm::SwarmHub>,
    project_path: String,
    command: String,
    handoff_id: Option<String>,
) -> Result<swarm::VerificationReceipt, String> {
    let hub_clone = hub.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        hub_clone.verify_task(&project_path, &command, handoff_id.as_deref())
    })
    .await
    .map_err(|err| format!("Verify task failed: {err}"))?
}

#[tauri::command]
fn uiflow_swarm_export_audit(
    hub: tauri::State<'_, swarm::SwarmHub>,
    format: String,
) -> Result<String, String> {
    if format.trim().eq_ignore_ascii_case("csv") {
        licensing::require_feature("compliance_audit_export", "Team")?;
    }
    hub.export_audit(&format)
}

#[tauri::command]
fn uiflow_swarm_connect_repo(repo_root: String) -> Result<String, String> {
    swarm::connect_repo_mcp(&repo_root)
}

#[tauri::command]
fn uiflow_swarm_repo_connected(repo_root: String) -> bool {
    swarm::is_repo_mcp_connected(&repo_root)
}

#[tauri::command]
fn uiflow_list_project_scripts(repo_root: Option<String>) -> Vec<bridge::ProjectScriptInfo> {
    bridge::detect_project_scripts(repo_root)
}

#[tauri::command]
async fn uiflow_launch_project_script(
    repo_root: String,
    script_name: String,
) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        bridge::launch_project_script_terminal(repo_root, script_name)
    })
    .await
    .map_err(|err| format!("Launch script task failed: {err}"))?
}

#[tauri::command]
fn uiflow_governance_scan(repo_root: String) -> Result<governance::ProjectGovernanceSnapshot, String> {
    governance::scan_project_governance(&repo_root)
}

#[tauri::command]
fn uiflow_governance_get_policy(repo_root: String) -> governance::ProjectPolicy {
    governance::get_policy_for_repo(&repo_root)
}

#[tauri::command]
fn uiflow_governance_sync_rules(
    repo_root: String,
    source_name: String,
    target_names: Vec<String>,
) -> Result<usize, String> {
    licensing::require_feature("rule_sync", "Pro")?;
    governance::sync_project_rules(&repo_root, &source_name, target_names)
}

#[tauri::command]
fn uiflow_governance_save_policy(
    repo_root: String,
    policy: governance::ProjectPolicy,
) -> Result<governance::ProjectPolicy, String> {
    governance::save_project_policy(&repo_root, policy)
}

#[tauri::command]
fn uiflow_escalation_get_config() -> escalation::EscalationConfig {
    escalation::load_config()
}

#[tauri::command]
fn uiflow_escalation_save_config(
    config: escalation::EscalationConfig,
) -> Result<escalation::EscalationConfig, String> {
    escalation::save_config(config)
}

#[tauri::command]
async fn uiflow_escalation_send(
    kind: String,
    title: String,
    body: String,
    project: String,
) -> Result<String, String> {
    licensing::require_feature("remote_escalation", "Pro")?;
    tauri::async_runtime::spawn_blocking(move || {
        escalation::send_remote_escalation(&kind, &title, &body, &project)
    })
    .await
    .map_err(|err| format!("Escalation task failed: {err}"))?
}

#[tauri::command]
fn uiflow_license_get_entitlements() -> licensing::EntitlementState {
    licensing::get_entitlements()
}

#[tauri::command]
fn uiflow_license_activate(token: String) -> Result<licensing::EntitlementState, String> {
    licensing::activate_license(&token)
}

#[tauri::command]
fn uiflow_license_clear() -> Result<licensing::EntitlementState, String> {
    licensing::clear_license()
}

#[tauri::command]
async fn uiflow_discover_agents() -> Result<Vec<adapters::AgentAdapterInfo>, String> {
    tauri::async_runtime::spawn_blocking(adapters::discover_agents)
        .await
        .map_err(|err| format!("Agent discovery failed: {err}"))
}

#[tauri::command]
async fn uiflow_discover_models() -> Result<adapters::DiscoveredModels, String> {
    tauri::async_runtime::spawn_blocking(adapters::discover_models)
        .await
        .map_err(|err| format!("Model discovery failed: {err}"))
}

#[tauri::command]
fn uiflow_save_custom_agent(
    label: String,
    binary: String,
) -> Result<Vec<adapters::CustomAgentSpec>, String> {
    adapters::save_custom_agent(label, binary)
}

#[tauri::command]
fn uiflow_remove_custom_agent(id: String) -> Result<Vec<adapters::CustomAgentSpec>, String> {
    adapters::remove_custom_agent(id)
}

#[tauri::command]
async fn uiflow_launch_interactive_agent(
    agent_id: String,
    cwd: Option<String>,
    session_id: Option<String>,
) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        adapters::launch_interactive_agent(agent_id, cwd, session_id)
    })
    .await
    .map_err(|err| format!("Launch task failed: {err}"))?
}

#[tauri::command]
async fn uiflow_antigravity_create_conversation(
    project_path: Option<String>,
    title: Option<String>,
    model: Option<String>,
    thinking: Option<String>,
    prompt: String,
) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        adapters::antigravity_create_conversation(project_path, title, model, thinking, prompt)
    })
    .await
    .map_err(|err| format!("Antigravity task failed: {err}"))?
}

#[tauri::command]
async fn uiflow_antigravity_stream_conversation(
    project_path: Option<String>,
    title: Option<String>,
    model: Option<String>,
    thinking: Option<String>,
    prompt: String,
    previous_session_id: Option<String>,
    timeout_secs: Option<u64>,
    channel: tauri::ipc::Channel<Value>,
) -> Result<(), String> {
    let timeout = timeout_secs.unwrap_or(180);
    tauri::async_runtime::spawn_blocking(move || {
        adapters::antigravity_stream_conversation(
            project_path,
            title,
            model,
            thinking,
            prompt,
            previous_session_id,
            timeout,
            channel,
        )
    })
    .await
    .map_err(|err| format!("Antigravity stream failed: {err}"))?
}

pub fn run() {
    let bridge_runtime = bridge::BridgeRuntime::default();
    let setup_runtime = bridge_runtime.clone();
    let swarm_hub = swarm::SwarmHub::load_default();
    let mcp_hub = swarm_hub.clone();
    let result = tauri::Builder::default()
        .manage(overlays::RailStateStore::default())
        .manage(bridge_runtime)
        .manage(supervisor::Registry::default())
        .manage(swarm_hub)
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .setup(move |app| {
            bridge::spawn_embedded_event_bridge(app.handle().clone(), setup_runtime);
            swarm::spawn_mcp_http_server(mcp_hub);
            let rail_store = app.state::<overlays::RailStateStore>();
            overlays::init_main_rail(app.handle(), &rail_store);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            connections::scan_tools,
            chat::installed_agents,
            chat::stream_chat,
            chat::save_attachment,
            supervisor::notify_inbox,
            supervisor::stop_managed,
            supervisor::active_runs,
            pending_requests,
            rail_shortcut,
            uiflow_ipc_snapshot,
            uiflow_resolve_escalation,
            uiflow_live_activity,
            uiflow_list_projects,
            uiflow_deployments_status,
            uiflow_session_transcript,
            uiflow_scan_all_sessions,
            uiflow_read_session_file,
            uiflow_run_quick_command,
            uiflow_docker_action,
            uiflow_focus_app,
            uiflow_git_details,
            uiflow_git_file_diff,
            uiflow_git_create_worktree,
            uiflow_git_remove_worktree,
            uiflow_git_commit_all,
            uiflow_kill_process,
            uiflow_open_local_url,
            uiflow_open_external_url,
            uiflow_get_rail_config,
            uiflow_update_rail_config,
            uiflow_set_rail_expanded,
            uiflow_open_popout,
            uiflow_set_popout_always_on_top,
            uiflow_quit_app,
            uiflow_swarm_snapshot,
            uiflow_swarm_set_mode,
            uiflow_swarm_release_lock,
            uiflow_swarm_post_note,
            uiflow_swarm_answer_question,
            uiflow_swarm_dismiss_question,
            uiflow_swarm_verify_task,
            uiflow_swarm_export_audit,
            uiflow_swarm_connect_repo,
            uiflow_swarm_repo_connected,
            uiflow_list_project_scripts,
            uiflow_launch_project_script,
            uiflow_governance_scan,
            uiflow_governance_get_policy,
            uiflow_governance_sync_rules,
            uiflow_governance_save_policy,
            uiflow_escalation_get_config,
            uiflow_escalation_save_config,
            uiflow_escalation_send,
            uiflow_license_get_entitlements,
            uiflow_license_activate,
            uiflow_license_clear,
            uiflow_discover_agents,
            uiflow_discover_models,
            uiflow_save_custom_agent,
            uiflow_remove_custom_agent,
            uiflow_launch_interactive_agent,
            uiflow_antigravity_create_conversation,
            uiflow_antigravity_stream_conversation,
        ])
        .on_window_event(|window, event| {
            if window.label() == overlays::MAIN_LABEL {
                if let tauri::WindowEvent::CloseRequested { .. } = event {
                    window.app_handle().exit(0);
                }
            }
        })
        .run(tauri::generate_context!());
    if let Err(err) = result {
        eprintln!("FormaDeck failed to start: {err}");
        std::process::exit(1);
    }
}
