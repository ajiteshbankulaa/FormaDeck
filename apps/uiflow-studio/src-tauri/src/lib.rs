//! Native Tauri v2 host for FormaDeck Studio.
//!
//! Bridges the Studio UI directly to real FormaDeck adapters, packs, live
//! telemetry (processes, Docker, Git), an embedded event ingestion server for
//! coding-agent hooks, and separate always-on-top desktop overlay windows
//! (`companion-pet` and `edge-drawer`) that survive minimizing Studio.

mod bridge;
mod daemon;
mod overlays;

use serde_json::Value;
use tauri::Manager;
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
    request_id: String,
    approved: bool,
    note: Option<String>,
) -> Result<Value, String> {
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
    pack_id: String,
    custom_pack: Option<bridge::CustomPackInput>,
    enabled_tool_ids: Option<Vec<String>>,
) -> Result<ApplyReport, String> {
    bridge::apply_pack(pack_id, custom_pack, enabled_tool_ids).await
}

#[tauri::command]
async fn uiflow_undo_apply(tx_id: Option<String>) -> Result<UndoReport, String> {
    bridge::undo_apply(tx_id).await
}

#[tauri::command]
async fn uiflow_reset_tool(tool_id: String) -> Result<(), String> {
    bridge::reset_tool(tool_id).await
}

#[tauri::command]
async fn uiflow_live_activity() -> Result<bridge::LiveActivitySnapshot, String> {
    tauri::async_runtime::spawn_blocking(bridge::live_activity)
        .await
        .map_err(|err| format!("Live activity task failed: {err}"))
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
    expanded: bool,
) -> Result<(), String> {
    overlays::set_edge_drawer_expanded(&app, expanded)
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
    let result = tauri::Builder::default()
        .manage(overlays::OverlayStateStore::default())
        .setup(|app| {
            bridge::spawn_embedded_event_bridge(app.handle().clone());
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
            uiflow_live_activity,
            uiflow_sync_overlays,
            uiflow_get_overlay_state,
            uiflow_set_edge_drawer_expanded,
            uiflow_set_pet_click_through,
            uiflow_focus_studio_window,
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
