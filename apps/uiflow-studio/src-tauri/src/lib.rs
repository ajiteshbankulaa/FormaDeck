//! Native Tauri v2 host for the FormaDeck Edge Command Rail.
//!
//! Launches directly as a single lightweight, edge-docked transparent HUD
//! providing unified Projects, Chats, Tasks, and Cloud/Deploy control across
//! local dev tools and coding agents.

mod bridge;
mod chat;
mod connections;
mod supervisor;
mod daemon;
mod overlays;
mod sessions;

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

pub fn run() {
    let bridge_runtime = bridge::BridgeRuntime::default();
    let setup_runtime = bridge_runtime.clone();
    let result = tauri::Builder::default()
        .manage(overlays::RailStateStore::default())
        .manage(bridge_runtime)
        .manage(supervisor::Registry::default())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .setup(move |app| {
            bridge::spawn_embedded_event_bridge(app.handle().clone(), setup_runtime);
            let rail_store = app.state::<overlays::RailStateStore>();
            overlays::init_main_rail(app.handle(), &rail_store);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            connections::scan_tools,
            chat::installed_agents,
            chat::stream_chat,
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
