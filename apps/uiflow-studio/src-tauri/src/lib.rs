//! Thin Tauri v2 host for FormaDeck Studio.
//!
//! The host owns one window and two commands. All `uiflowd` I/O (IPC ping,
//! admin-token snapshot reads, HOOTL resolution) lives in [`daemon`], so the
//! webview never sees the admin token and the Studio keeps no background
//! process: closing the window exits the Tauri event loop and frees the JS
//! engine (0 MB idle RAM).

mod daemon;

use serde_json::Value;
use tauri::Manager;

/// Return a `uiflowd` snapshot for the UI (never fails: offline errors are
/// carried inside the snapshot so the browser-preview seeds stay usable).
#[tauri::command]
async fn uiflow_ipc_snapshot() -> daemon::DaemonSnapshot {
    match tauri::async_runtime::spawn_blocking(daemon::snapshot).await {
        Ok(snapshot) => snapshot,
        Err(err) => daemon::disconnected_snapshot(format!("Studio bridge task failed: {err}")),
    }
}

/// Resolve one pending HOOTL escalation via the loopback admin control API.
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

/// Start the Studio window. Closing the last window terminates this process so
/// no tray, daemon, or helper thread keeps memory alive afterwards.
pub fn run() {
    let result = tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            uiflow_ipc_snapshot,
            uiflow_resolve_escalation
        ])
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { .. } = event {
                window.app_handle().exit(0);
            }
        })
        .run(tauri::generate_context!());
    if let Err(err) = result {
        eprintln!("FormaDeck Studio failed to start: {err}");
        std::process::exit(1);
    }
}
