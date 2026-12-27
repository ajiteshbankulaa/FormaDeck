//! Native Tauri v2 host for FormaDeck Studio.
//!
//! Bridges the Studio UI directly to real FormaDeck adapters, packs, live
//! telemetry (processes, Docker, Git), an embedded event ingestion server for
//! coding-agent hooks, and separate always-on-top desktop overlay windows
//! (`companion-pet` and `edge-drawer`) that survive minimizing Studio.

mod bridge;
mod color_remap;
mod daemon;
mod electron_cdp;
mod overlays;
mod universal;
mod window_skin;

use serde_json::Value;
use tauri::{Emitter, Manager};
use uiflow_app::apply::{ApplyReport, UndoReport};

#[tauri::command]
async fn uiflow_ipc_snapshot() -> daemon::DaemonSnapshot {
    match tauri::async_runtime::spawn_blocking(daemon::snapshot).await {
        Ok(snapshot) => snapshot,
        Err(err) => daemon::disconnected_snapshot(format!("Studio bridge task failed: {err}")),
    }
}

#[tauri::command]
async fn uiflow_resolve_escalation(
    runtime: tauri::State<'_, bridge::BridgeRuntime>,
    request_id: String,
    approved: bool,
    note: Option<String>,
) -> Result<Value, String> {
    if let Some(res) = runtime.resolve_embedded_escalation(&request_id, approved, note.clone()) {
        return res;
    }
    match tauri::async_runtime::spawn_blocking(move || {
        daemon::resolve_escalation(&request_id, approved, note.as_deref())
    })
    .await
    {
        Ok(result) => result,
        Err(err) => Err(format!("Studio bridge task failed: {err}")),
    }
}

#[tauri::command]
async fn uiflow_detect_environment() -> Result<bridge::EnvironmentSnapshot, String> {
    bridge::detect_environment().await
}

#[tauri::command]
async fn uiflow_preview_diff(
    pack_id: String,
    custom_pack: Option<bridge::CustomPackInput>,
    enabled_tool_ids: Option<Vec<String>>,
) -> Result<ApplyReport, String> {
    bridge::preview_diff(pack_id, custom_pack, enabled_tool_ids).await
}

#[tauri::command]
async fn uiflow_apply_pack(
    app: tauri::AppHandle,
    skin_store: tauri::State<'_, window_skin::WindowSkinStore>,
    remap_store: tauri::State<'_, color_remap::ColorRemapStore>,
    pack_id: String,
    custom_pack: Option<bridge::CustomPackInput>,
    enabled_tool_ids: Option<Vec<String>>,
) -> Result<ApplyReport, String> {
    let report = bridge::apply_pack(
        pack_id,
        custom_pack,
        enabled_tool_ids,
        Some(&skin_store),
        Some(&remap_store),
    )
    .await?;
    let _ = app.emit("formadeck:window-skin-state", skin_store.get());
    let _ = app.emit("formadeck:color-remap-state", remap_store.get());
    Ok(report)
}

#[tauri::command]
fn uiflow_get_color_remap_state(
    remap_store: tauri::State<'_, color_remap::ColorRemapStore>,
) -> color_remap::ColorRemapState {
    remap_store.get()
}

#[tauri::command]
fn uiflow_update_color_remap_config(
    app: tauri::AppHandle,
    remap_store: tauri::State<'_, color_remap::ColorRemapStore>,
    enabled: bool,
    strength: f64,
    target_apps: Vec<String>,
) -> color_remap::ColorRemapState {
    let next = remap_store.update_config(enabled, strength, target_apps);
    let _ = app.emit("formadeck:color-remap-state", &next);
    next
}

#[tauri::command]
fn uiflow_get_window_skin_state(
    skin_store: tauri::State<'_, window_skin::WindowSkinStore>,
) -> window_skin::WindowSkinState {
    skin_store.get()
}

#[tauri::command]
fn uiflow_update_window_skin_config(
    app: tauri::AppHandle,
    skin_store: tauri::State<'_, window_skin::WindowSkinStore>,
    enabled: bool,
    border_enabled: bool,
    tint_opacity: f64,
    target_apps: Vec<String>,
) -> window_skin::WindowSkinState {
    let next = skin_store.update_config(enabled, border_enabled, tint_opacity, target_apps);
    let _ = app.emit("formadeck:window-skin-state", &next);
    next
}

#[tauri::command]
async fn uiflow_undo_apply(tx_id: Option<String>) -> Result<UndoReport, String> {
    bridge::undo_apply(tx_id).await
}

#[tauri::command]
async fn uiflow_reset_tool(tool_id: String) -> Result<(), String> {
    if tool_id.starts_with("uni.") {
        return crate::universal::reset_universal_target(&tool_id);
    }
    bridge::reset_tool(tool_id).await
}

#[tauri::command]
async fn uiflow_launch_themed_app(app_id: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || bridge::launch_themed_app(app_id))
        .await
        .map_err(|err| format!("Launch task failed: {err}"))?
}

#[tauri::command]
async fn uiflow_get_codex_theme_string() -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(bridge::get_codex_theme_string)
        .await
        .map_err(|err| format!("Codex theme export failed: {err}"))?
}

#[tauri::command]
async fn uiflow_reset_electron_theme(port: u16) -> Result<usize, String> {
    tauri::async_runtime::spawn_blocking(move || crate::electron_cdp::reset_cdp_port(port))
        .await
        .map_err(|err| format!("Reset Electron theme task failed: {err}"))?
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
async fn uiflow_session_transcript(
    source: String,
    session_id: String,
) -> Result<Vec<bridge::SessionTranscriptEntry>, String> {
    tauri::async_runtime::spawn_blocking(move || bridge::session_transcript(source, session_id))
        .await
        .map_err(|err| format!("Session transcript task failed: {err}"))?
}

#[tauri::command]
async fn uiflow_toggle_edge_drawer(
    app: tauri::AppHandle,
    store: tauri::State<'_, overlays::OverlayStateStore>,
) -> Result<bool, String> {
    overlays::toggle_edge_drawer(&app, &store)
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
async fn uiflow_sync_overlays(
    app: tauri::AppHandle,
    store: tauri::State<'_, overlays::OverlayStateStore>,
    payload: overlays::OverlaySyncPayload,
) -> Result<(), String> {
    overlays::sync_overlays(&app, &store, payload)
}

#[tauri::command]
fn uiflow_get_overlay_state(
    store: tauri::State<'_, overlays::OverlayStateStore>,
) -> Option<overlays::OverlaySyncPayload> {
    overlays::get_overlay_state(&store)
}

#[tauri::command]
async fn uiflow_set_edge_drawer_expanded(
    app: tauri::AppHandle,
    store: tauri::State<'_, overlays::OverlayStateStore>,
    expanded: bool,
) -> Result<(), String> {
    overlays::set_edge_drawer_expanded(&app, &store, expanded)
}

#[tauri::command]
async fn uiflow_set_pet_click_through(app: tauri::AppHandle, ignore: bool) -> Result<(), String> {
    overlays::set_pet_click_through(&app, ignore)
}

#[tauri::command]
async fn uiflow_focus_studio_window(app: tauri::AppHandle) -> Result<(), String> {
    overlays::focus_studio_window(&app)
}

pub fn run() {
    let bridge_runtime = bridge::BridgeRuntime::default();
    let setup_runtime = bridge_runtime.clone();
    let skin_store = window_skin::WindowSkinStore::default();
    let setup_skin_store = skin_store.clone();
    let remap_store = color_remap::ColorRemapStore::default();
    let setup_remap_store = remap_store.clone();
    let result = tauri::Builder::default()
        .manage(overlays::OverlayStateStore::default())
        .manage(bridge_runtime)
        .manage(skin_store)
        .manage(remap_store)
        .setup(move |app| {
            bridge::spawn_embedded_event_bridge(app.handle().clone(), setup_runtime);
            window_skin::init_window_skin_window(app.handle());
            window_skin::spawn_window_skin_tracker(app.handle().clone(), setup_skin_store);
            color_remap::spawn_color_remap_compositor(setup_remap_store);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            uiflow_ipc_snapshot,
            uiflow_resolve_escalation,
            uiflow_detect_environment,
            uiflow_preview_diff,
            uiflow_apply_pack,
            uiflow_undo_apply,
            uiflow_reset_tool,
            uiflow_launch_themed_app,
            uiflow_get_codex_theme_string,
            uiflow_reset_electron_theme,
            uiflow_live_activity,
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
            uiflow_session_transcript,
            uiflow_sync_overlays,
            uiflow_get_overlay_state,
            uiflow_set_edge_drawer_expanded,
            uiflow_toggle_edge_drawer,
            uiflow_open_popout,
            uiflow_set_popout_always_on_top,
            uiflow_set_pet_click_through,
            uiflow_focus_studio_window,
            uiflow_get_window_skin_state,
            uiflow_update_window_skin_config,
            uiflow_get_color_remap_state,
            uiflow_update_color_remap_config,
        ])
        .on_window_event(|window, event| {
            // Minimizing "main" intentionally leaves desktop overlays floating.
            // Closing "main" exits the entire desktop app cleanly.
            if window.label() == "main" {
                if let tauri::WindowEvent::CloseRequested { .. } = event {
                    window.app_handle().exit(0);
                }
            }
        })
        .run(tauri::generate_context!());
    if let Err(err) = result {
        eprintln!("FormaDeck Studio failed to start: {err}");
        std::process::exit(1);
    }
}
