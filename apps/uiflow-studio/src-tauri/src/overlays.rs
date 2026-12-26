//! Native OS-level desktop overlay windows (`companion-pet` and `edge-drawer`).
//!
//! Both are separate frameless, transparent, always-on-top Tauri windows that
//! stay on the user's desktop even when the main Studio window is minimized.

use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use tauri::{
    AppHandle, Emitter, LogicalSize, Manager, PhysicalPosition, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder,
};

pub const PET_LABEL: &str = "companion-pet";
pub const DRAWER_LABEL: &str = "edge-drawer";
pub const POPOUT_LABEL: &str = "orchestrator-popout";

/// Managed state storing the latest overlay payload so newly mounted WebView2
/// overlay windows hydrate immediately without missing an early broadcast event.
#[derive(Default)]
pub struct OverlayStateStore {
    state: Mutex<Option<OverlaySyncPayload>>,
    drawer_expanded: Mutex<bool>,
}

impl OverlayStateStore {
    pub fn get(&self) -> Option<OverlaySyncPayload> {
        self.state.lock().ok().and_then(|g| g.clone())
    }

    pub fn is_drawer_expanded(&self) -> bool {
        self.drawer_expanded.lock().map(|g| *g).unwrap_or(false)
    }

    pub fn set_drawer_expanded(&self, expanded: bool) {
        if let Ok(mut g) = self.drawer_expanded.lock() {
            *g = expanded;
        }
    }
}

const DRAWER_COLLAPSED_WIDTH: f64 = 24.0;
const DRAWER_STRIP_WIDTH: f64 = 38.0;
const DRAWER_EXPANDED_WIDTH: f64 = 360.0;
const DRAWER_HEIGHT: f64 = 580.0;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EdgeModulesConfig {
    pub approvals: bool,
    pub antigravity: bool,
    pub terminals: bool,
    pub agents: bool,
    pub docker: bool,
    pub git: bool,
    pub command_bar: bool,
    pub notifications: bool,
}

impl Default for EdgeModulesConfig {
    fn default() -> Self {
        Self {
            approvals: true,
            antigravity: true,
            terminals: true,
            agents: true,
            docker: true,
            git: true,
            command_bar: true,
            notifications: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OverlaySyncPayload {
    pub character_enabled: bool,
    pub edge_drawer_enabled: bool,
    pub avatar_id: String,
    pub avatar_style: String,
    pub avatar_accent: String,
    pub avatar_secondary: String,
    pub avatar_name: String,
    pub avatar_preview_data_url: Option<String>,
    pub state: String,
    pub status_text: String,
    pub corner: String,
    pub size: f64,
    pub opacity: f64,
    pub click_through: bool,
    pub aesthetic: String,
    #[serde(default)]
    pub edge_style: Option<String>,
    #[serde(default)]
    pub edge_width: Option<f64>,
    #[serde(default)]
    pub edge_expand_mode: Option<String>,
    #[serde(default)]
    pub edge_modules: Option<EdgeModulesConfig>,
}

fn pet_window_size(avatar_size: f64) -> (f64, f64) {
    let w = (avatar_size + 210.0).max(260.0);
    let h = (avatar_size + 46.0).max(110.0);
    (w, h)
}

fn corner_position(
    app: &AppHandle,
    corner: &str,
    logical_w: f64,
    logical_h: f64,
) -> Option<PhysicalPosition<i32>> {
    let monitor = app.primary_monitor().ok().flatten()?;
    let scale = monitor.scale_factor();
    let wa = monitor.work_area();
    let win_w = (logical_w * scale).round() as i32;
    let win_h = (logical_h * scale).round() as i32;
    let pad = (18.0 * scale).round() as i32;

    let x = if corner.ends_with("left") {
        wa.position.x + pad
    } else {
        wa.position.x + wa.size.width as i32 - win_w - pad
    };
    let y = if corner.starts_with("top") {
        wa.position.y + pad
    } else {
        wa.position.y + wa.size.height as i32 - win_h - pad
    };
    Some(PhysicalPosition::new(x, y))
}

fn edge_drawer_position(
    app: &AppHandle,
    logical_w: f64,
    logical_h: f64,
) -> Option<PhysicalPosition<i32>> {
    let monitor = app.primary_monitor().ok().flatten()?;
    let scale = monitor.scale_factor();
    let wa = monitor.work_area();
    let win_w = (logical_w * scale).round() as i32;
    let win_h = (logical_h * scale).round() as i32;
    let x = wa.position.x + wa.size.width as i32 - win_w;
    let y = wa.position.y + (wa.size.height as i32 - win_h) / 2;
    Some(PhysicalPosition::new(x, y))
}

fn ensure_pet_window(app: &AppHandle, payload: &OverlaySyncPayload) -> Result<WebviewWindow, String> {
    let (w, h) = pet_window_size(payload.size);
    if let Some(win) = app.get_webview_window(PET_LABEL) {
        let _ = win.set_size(LogicalSize::new(w, h));
        return Ok(win);
    }
    let mut builder = WebviewWindowBuilder::new(
        app,
        PET_LABEL,
        WebviewUrl::App("index.html#overlay-pet".into()),
    )
    .title("FormaDeck Companion")
    .decorations(false)
    .transparent(true)
    .always_on_top(true)
    .skip_taskbar(true)
    .shadow(false)
    .resizable(false)
    .focused(false)
    .inner_size(w, h);

    if let Some(pos) = corner_position(app, &payload.corner, w, h) {
        let scale = app
            .primary_monitor()
            .ok()
            .flatten()
            .map(|m| m.scale_factor())
            .unwrap_or(1.0);
        builder = builder.position(pos.x as f64 / scale, pos.y as f64 / scale);
    }
    builder
        .build()
        .map_err(|err| format!("Failed creating companion overlay window: {err}"))
}

fn ensure_drawer_window(app: &AppHandle) -> Result<WebviewWindow, String> {
    if let Some(win) = app.get_webview_window(DRAWER_LABEL) {
        return Ok(win);
    }
    let mut builder = WebviewWindowBuilder::new(
        app,
        DRAWER_LABEL,
        WebviewUrl::App("index.html#overlay-drawer".into()),
    )
    .title("FormaDeck Edge Drawer")
    .decorations(false)
    .transparent(true)
    .always_on_top(true)
    .skip_taskbar(true)
    .shadow(false)
    .resizable(false)
    .focused(false)
    .inner_size(DRAWER_COLLAPSED_WIDTH, DRAWER_HEIGHT);

    if let Some(pos) = edge_drawer_position(app, DRAWER_COLLAPSED_WIDTH, DRAWER_HEIGHT) {
        let scale = app
            .primary_monitor()
            .ok()
            .flatten()
            .map(|m| m.scale_factor())
            .unwrap_or(1.0);
        builder = builder.position(pos.x as f64 / scale, pos.y as f64 / scale);
    }
    builder
        .build()
        .map_err(|err| format!("Failed creating edge drawer window: {err}"))
}

/// Return the most recently synced overlay payload for newly mounted overlay windows.
pub fn get_overlay_state(store: &OverlayStateStore) -> Option<OverlaySyncPayload> {
    store.get()
}

/// Show, hide, position, and push live state to both native desktop overlay windows.
pub fn sync_overlays(
    app: &AppHandle,
    store: &OverlayStateStore,
    payload: OverlaySyncPayload,
) -> Result<(), String> {
    // Serialize window creation + state update so rapid toggles cannot race or
    // leave duplicate/stale windows.
    let mut guard = store
        .state
        .lock()
        .map_err(|_| "Overlay state lock poisoned".to_string())?;
    let prev_corner = guard.as_ref().map(|p| p.corner.clone());
    *guard = Some(payload.clone());

    if payload.character_enabled {
        let already_existed = app.get_webview_window(PET_LABEL).is_some();
        let win = ensure_pet_window(app, &payload)?;
        let _ = win.set_ignore_cursor_events(payload.click_through);
        // Only reposition an existing pet window when the user explicitly changes
        // the corner setting — preserve wherever they dragged it on the desktop.
        if already_existed && prev_corner.as_deref() != Some(payload.corner.as_str()) {
            let (w, h) = pet_window_size(payload.size);
            if let Some(pos) = corner_position(app, &payload.corner, w, h) {
                let _ = win.set_position(pos);
            }
        }
        let _ = win.show();
    } else if let Some(win) = app.get_webview_window(PET_LABEL) {
        let _ = win.hide();
    }

    if payload.edge_drawer_enabled {
        let win = ensure_drawer_window(app)?;
        let _ = win.show();
    } else if let Some(win) = app.get_webview_window(DRAWER_LABEL) {
        let _ = win.hide();
    }

    drop(guard);
    let _ = app.emit("formadeck:overlay-state", &payload);
    Ok(())
}

/// Expand or collapse the right-edge drawer while keeping its right edge flush to the screen.
pub fn set_edge_drawer_expanded(
    app: &AppHandle,
    store: &OverlayStateStore,
    expanded: bool,
) -> Result<(), String> {
    store.set_drawer_expanded(expanded);
    let Some(win) = app.get_webview_window(DRAWER_LABEL) else {
        return Ok(());
    };
    let cfg = store.get();
    let collapsed_w = match cfg.as_ref().and_then(|c| c.edge_style.as_deref()) {
        Some("strip") => DRAWER_STRIP_WIDTH,
        _ => DRAWER_COLLAPSED_WIDTH,
    };
    let expanded_w = cfg
        .as_ref()
        .and_then(|c| c.edge_width)
        .unwrap_or(DRAWER_EXPANDED_WIDTH)
        .clamp(280.0, 520.0);
    let width = if expanded {
        expanded_w + collapsed_w
    } else {
        collapsed_w
    };
    win.set_size(LogicalSize::new(width, DRAWER_HEIGHT))
        .map_err(|err| format!("Failed resizing edge drawer: {err}"))?;
    if let Some(pos) = edge_drawer_position(app, width, DRAWER_HEIGHT) {
        let _ = win.set_position(pos);
    }
    Ok(())
}

/// Toggle the right-edge orchestrator drawer open or closed (e.g. from the companion pet).
pub fn toggle_edge_drawer(app: &AppHandle, store: &OverlayStateStore) -> Result<bool, String> {
    let win = ensure_drawer_window(app)?;
    let _ = win.show();
    let next = !store.is_drawer_expanded();
    set_edge_drawer_expanded(app, store, next)?;
    let _ = app.emit(
        "formadeck:drawer-toggle",
        serde_json::json!({ "expanded": next }),
    );
    Ok(next)
}

/// Open or focus the floating native pop-out orchestrator window on the requested tab.
pub fn open_popout_window(app: &AppHandle, tab: Option<String>) -> Result<(), String> {
    let target_tab = tab.unwrap_or_else(|| "agents".to_string());
    if let Some(win) = app.get_webview_window(POPOUT_LABEL) {
        let _ = win.unminimize();
        let _ = win.show();
        let _ = win.set_focus();
        let _ = app.emit("formadeck:popout-tab", &target_tab);
        return Ok(());
    }
    let mut builder = WebviewWindowBuilder::new(
        app,
        POPOUT_LABEL,
        WebviewUrl::App("index.html#overlay-popout".into()),
    )
    .title("FormaDeck Orchestrator")
    .decorations(false)
    .transparent(true)
    .always_on_top(true)
    .resizable(true)
    .inner_size(480.0, 640.0)
    .min_inner_size(380.0, 440.0);

    if let Some(monitor) = app.primary_monitor().ok().flatten() {
        let scale = monitor.scale_factor();
        let wa = monitor.work_area();
        let win_w = (480.0 * scale).round() as i32;
        let win_h = (640.0 * scale).round() as i32;
        let x = wa.position.x + (wa.size.width as i32 - win_w) / 2;
        let y = wa.position.y + (wa.size.height as i32 - win_h) / 2;
        builder = builder.position(x as f64 / scale, y as f64 / scale);
    }

    builder
        .build()
        .map_err(|err| format!("Failed creating orchestrator pop-out window: {err}"))?;
    let _ = app.emit("formadeck:popout-tab", &target_tab);
    Ok(())
}

/// Toggle always-on-top pinning on the floating pop-out orchestrator window.
pub fn set_popout_always_on_top(app: &AppHandle, pinned: bool) -> Result<(), String> {
    if let Some(win) = app.get_webview_window(POPOUT_LABEL) {
        win.set_always_on_top(pinned)
            .map_err(|err| format!("Failed updating pop-out pin state: {err}"))?;
    }
    Ok(())
}

/// Update click-through state on the floating companion window.
pub fn set_pet_click_through(app: &AppHandle, ignore: bool) -> Result<(), String> {
    if let Some(win) = app.get_webview_window(PET_LABEL) {
        win.set_ignore_cursor_events(ignore)
            .map_err(|err| format!("Failed updating click-through: {err}"))?;
    }
    Ok(())
}

/// Bring the main FormaDeck Studio window back to the front.
pub fn focus_studio_window(app: &AppHandle) -> Result<(), String> {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.unminimize();
        let _ = win.show();
        let _ = win.set_focus();
    }
    Ok(())
}
