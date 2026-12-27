//! Edge-docked Command Rail window management & optional floating pop-out.
//!
//! Uses a single transparent, frameless, always-on-top `main` window that hugs
//! the left or right screen edge as a razor-thin handle and expands smoothly on
//! hover (default) or click.

use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use tauri::{
    AppHandle, Emitter, LogicalSize, Manager, PhysicalPosition, WebviewUrl, WebviewWindowBuilder,
};

pub const MAIN_LABEL: &str = "main";
pub const POPOUT_LABEL: &str = "orchestrator-popout";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct EdgeRailConfig {
    pub side: String,
    pub trigger: String,
    pub handle_style: String,
    pub width: f64,
    pub height: f64,
    pub theme: String,
}

impl Default for EdgeRailConfig {
    fn default() -> Self {
        Self {
            side: "right".to_string(),
            trigger: "hover".to_string(),
            handle_style: "minimal".to_string(),
            width: 420.0,
            height: 640.0,
            theme: "obsidian".to_string(),
        }
    }
}

impl EdgeRailConfig {
    pub fn normalized(mut self) -> Self {
        self.side = if self.side.eq_ignore_ascii_case("left") {
            "left".to_string()
        } else {
            "right".to_string()
        };
        self.trigger = if self.trigger.eq_ignore_ascii_case("click") {
            "click".to_string()
        } else {
            "hover".to_string()
        };
        self.handle_style = if self.handle_style.eq_ignore_ascii_case("strip") {
            "strip".to_string()
        } else {
            "minimal".to_string()
        };
        self.theme = match self.theme.to_lowercase().as_str() {
            "glass" => "glass".to_string(),
            "paper" => "paper".to_string(),
            _ => "obsidian".to_string(),
        };
        self.width = self.width.clamp(320.0, 520.0);
        self.height = self.height.clamp(460.0, 860.0);
        self
    }

    pub fn collapsed_width(&self) -> f64 {
        if self.handle_style == "strip" {
            36.0
        } else {
            18.0
        }
    }

    pub fn target_height(&self, expanded: bool) -> f64 {
        if expanded { self.height } else { 68.0 }
    }

    pub fn target_width(&self, expanded: bool) -> f64 {
        let collapsed = self.collapsed_width();
        if expanded {
            self.width + collapsed
        } else {
            collapsed
        }
    }
}

/// Managed state storing the active rail configuration and expanded flag.
#[derive(Default)]
pub struct RailStateStore {
    config: Mutex<EdgeRailConfig>,
    expanded: Mutex<bool>,
}

impl RailStateStore {
    pub fn get_config(&self) -> EdgeRailConfig {
        self.config.lock().map(|g| g.clone()).unwrap_or_default()
    }

    pub fn set_config(&self, cfg: EdgeRailConfig) -> EdgeRailConfig {
        let clean = cfg.normalized();
        if let Ok(mut g) = self.config.lock() {
            *g = clean.clone();
        }
        clean
    }

    pub fn is_expanded(&self) -> bool {
        self.expanded.lock().map(|g| *g).unwrap_or(false)
    }

    pub fn set_expanded(&self, expanded: bool) {
        if let Ok(mut g) = self.expanded.lock() {
            *g = expanded;
        }
    }
}

fn edge_position(
    app: &AppHandle,
    side: &str,
    logical_w: f64,
    logical_h: f64,
) -> Option<PhysicalPosition<i32>> {
    let monitor = app.primary_monitor().ok().flatten()?;
    let scale = monitor.scale_factor();
    let wa = monitor.work_area();
    let win_w = (logical_w * scale).round() as i32;
    let win_h = (logical_h * scale).round() as i32;
    let x = if side == "left" {
        wa.position.x
    } else {
        wa.position.x + wa.size.width as i32 - win_w
    };
    let y = wa.position.y + (wa.size.height as i32 - win_h) / 2;
    Some(PhysicalPosition::new(x, y))
}

fn position_main_rail(app: &AppHandle, cfg: &EdgeRailConfig, expanded: bool) -> Result<(), String> {
    let Some(win) = app.get_webview_window(MAIN_LABEL) else {
        return Ok(());
    };
    let width = cfg.target_width(expanded);
    let height = cfg.target_height(expanded);
    win.set_size(LogicalSize::new(width, height))
        .map_err(|err| format!("Failed resizing edge rail: {err}"))?;
    if let Some(pos) = edge_position(app, &cfg.side, width, height) {
        let _ = win.set_position(pos);
    }
    Ok(())
}

/// Dock the single `main` window flush to the configured screen edge on launch.
pub fn init_main_rail(app: &AppHandle, store: &RailStateStore) {
    let cfg = store.get_config();
    let _ = position_main_rail(app, &cfg, false);
}

/// Expand or collapse the edge rail while keeping its screen edge pinned flush.
pub fn set_rail_expanded(
    app: &AppHandle,
    store: &RailStateStore,
    expanded: bool,
) -> Result<(), String> {
    store.set_expanded(expanded);
    let cfg = store.get_config();
    position_main_rail(app, &cfg, expanded)
}

/// Update rail configuration, reposition the window, and notify all webviews.
pub fn update_rail_config(
    app: &AppHandle,
    store: &RailStateStore,
    cfg: EdgeRailConfig,
) -> Result<EdgeRailConfig, String> {
    let clean = store.set_config(cfg);
    let expanded = store.is_expanded();
    position_main_rail(app, &clean, expanded)?;
    let _ = app.emit("formadeck:rail-config", &clean);
    Ok(clean)
}

/// Open or focus the floating pop-out Command Rail window on the requested tab.
pub fn open_popout_window(app: &AppHandle, tab: Option<String>) -> Result<(), String> {
    let target_tab = tab.unwrap_or_else(|| "projects".to_string());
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
        WebviewUrl::App("index.html#popout".into()),
    )
    .title("FormaDeck")
    .decorations(false)
    .transparent(true)
    .always_on_top(true)
    .resizable(true)
    .inner_size(460.0, 660.0)
    .min_inner_size(360.0, 440.0);

    if let Some(monitor) = app.primary_monitor().ok().flatten() {
        let scale = monitor.scale_factor();
        let wa = monitor.work_area();
        let win_w = (460.0 * scale).round() as i32;
        let win_h = (660.0 * scale).round() as i32;
        let x = wa.position.x + (wa.size.width as i32 - win_w) / 2;
        let y = wa.position.y + (wa.size.height as i32 - win_h) / 2;
        builder = builder.position(x as f64 / scale, y as f64 / scale);
    }

    builder
        .build()
        .map_err(|err| format!("Failed creating pop-out window: {err}"))?;
    let _ = app.emit("formadeck:popout-tab", &target_tab);
    Ok(())
}

/// Toggle always-on-top pinning on the floating pop-out window.
pub fn set_popout_always_on_top(app: &AppHandle, pinned: bool) -> Result<(), String> {
    if let Some(win) = app.get_webview_window(POPOUT_LABEL) {
        win.set_always_on_top(pinned)
            .map_err(|err| format!("Failed updating pop-out pin state: {err}"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rail_config_defaults_and_width_math() {
        let def = EdgeRailConfig::default();
        assert_eq!(def.side, "right");
        assert_eq!(def.trigger, "hover");
        assert_eq!(def.handle_style, "minimal");
        assert_eq!(def.theme, "obsidian");
        assert_eq!(def.target_height(false), 68.0);
        assert_eq!(def.target_height(true), 640.0);
        assert_eq!(def.collapsed_width(), 18.0);
        assert_eq!(def.target_width(false), 18.0);
        assert_eq!(def.target_width(true), 438.0);

        let custom = EdgeRailConfig {
            side: "LEFT".into(),
            trigger: "CLICK".into(),
            handle_style: "strip".into(),
            width: 900.0,
            height: 200.0,
            theme: "paper".into(),
        }
        .normalized();
        assert_eq!(custom.side, "left");
        assert_eq!(custom.trigger, "click");
        assert_eq!(custom.handle_style, "strip");
        assert_eq!(custom.width, 520.0);
        assert_eq!(custom.height, 460.0);
        assert_eq!(custom.theme, "paper");
        assert_eq!(custom.collapsed_width(), 36.0);
        assert_eq!(custom.target_width(true), 556.0);
    }
}
