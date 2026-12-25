//! Linux click-through abstractions for X11 (XShape input region) and Wayland
//! layer-shell (protocol-level input region planning).
//!
//! Pure planning types are compiled on every host for tests; actual X11 FFI
//! and winit display-handle handling are gated with `#[cfg(target_os = "linux")]`.

#[cfg(target_os = "linux")]
use winit::window::Window;

use crate::escalation::WidgetRect;
#[cfg(target_os = "linux")]
use crate::window::OverlayWindowConfig;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinuxDisplayServer {
    X11,
    Wayland,
    Unknown,
}

pub fn detect_display_server(wayland: bool, x11: bool) -> LinuxDisplayServer {
    if wayland {
        LinuxDisplayServer::Wayland
    } else if x11 {
        LinuxDisplayServer::X11
    } else {
        LinuxDisplayServer::Unknown
    }
}

/// Layer-shell surface configuration for the companion overlay on Wayland.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LayerShellConfig {
    pub layer: &'static str,
    pub anchor_top: bool,
    pub anchor_bottom: bool,
    pub anchor_left: bool,
    pub anchor_right: bool,
    pub exclusive_zone: i32,
    pub keyboard_interaction: &'static str,
    pub click_through_input: bool,
}

impl Default for LayerShellConfig {
    fn default() -> Self {
        Self {
            layer: "overlay",
            anchor_top: false,
            anchor_bottom: true,
            anchor_left: false,
            anchor_right: true,
            exclusive_zone: -1,
            keyboard_interaction: "none",
            click_through_input: true,
        }
    }
}

impl LayerShellConfig {
    /// Input-region state for the currently active overlay interaction mode.
    pub fn plan_for(&self, region: Option<WidgetRect>) -> LayerShellPlan {
        LayerShellPlan {
            config: *self,
            // A supplied card rectangle always becomes the input region, even
            // when the overlay is click-through by default.
            input_region: region,
            click_through: self.click_through_input && region.is_none(),
        }
    }
}

/// Desired surface input region for a Wayland layer-shell compositor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LayerShellPlan {
    pub config: LayerShellConfig,
    pub input_region: Option<WidgetRect>,
    pub click_through: bool,
}

/// Abstraction implemented by a Wayland layer-shell host integration.
pub trait WaylandLayerShell: Send + Sync {
    fn configure(&self, config: &LayerShellConfig) -> Result<(), String>;
    fn set_input_region(&self, region: Option<WidgetRect>) -> Result<(), String>;
}

/// X11 input-shape plan: empty shape = click-through, rect list = interactive card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct X11InputShapePlan {
    pub click_through: bool,
    pub region: Option<WidgetRect>,
}

impl X11InputShapePlan {
    pub fn click_through() -> Self {
        Self {
            click_through: true,
            region: None,
        }
    }

    pub fn card(region: WidgetRect) -> Self {
        Self {
            click_through: false,
            region: Some(region),
        }
    }

    pub fn interactive() -> Self {
        Self {
            click_through: false,
            region: None,
        }
    }
}

/// Convert an X11 input-shape plan into `[x, y, width, height]` rectangles.
pub fn x11_input_rectangles(plan: X11InputShapePlan) -> Vec<[i32; 4]> {
    if plan.click_through {
        return Vec::new();
    }
    match plan.region {
        Some(rect) if rect.width > 0 && rect.height > 0 => {
            vec![[rect.x, rect.y, rect.width as i32, rect.height as i32]]
        }
        _ => Vec::new(),
    }
}

#[cfg(target_os = "linux")]
mod x11_ffi {
    use std::ffi::c_void;

    #[repr(C)]
    #[derive(Debug, Clone, Copy)]
    pub struct XRectangle {
        pub x: i16,
        pub y: i16,
        pub width: u16,
        pub height: u16,
    }

    pub const SHAPE_INPUT: i32 = 2;
    pub const SHAPE_SET: i32 = 0;
    pub const UNSORTED: i32 = 0;

    #[link(name = "X11")]
    extern "C" {
        pub fn XFlush(display: *mut c_void) -> i32;
    }

    #[link(name = "Xext")]
    extern "C" {
        pub fn XShapeCombineRectangles(
            display: *mut c_void,
            dest: std::ffi::c_ulong,
            dest_kind: i32,
            x_off: i32,
            y_off: i32,
            rects: *const XRectangle,
            n_rects: i32,
            op: i32,
            ordering: i32,
        );
    }
}

#[cfg(target_os = "linux")]
fn xlib_target(window: &Window) -> Option<(*mut std::ffi::c_void, std::ffi::c_ulong)> {
    use winit::raw_window_handle::{
        HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle,
    };
    let window_handle = window.window_handle().ok()?;
    let display_handle = window.display_handle().ok()?;
    match (window_handle.as_raw(), display_handle.as_raw()) {
        (RawWindowHandle::Xlib(w), RawDisplayHandle::Xlib(d)) => {
            let display = d.display?.as_ptr();
            Some((display, w.window))
        }
        _ => None,
    }
}

#[cfg(target_os = "linux")]
fn apply_x11_shape(window: &Window, plan: X11InputShapePlan) -> super::CoreResult<bool> {
    let Some((display, x11_window)) = xlib_target(window) else {
        return Ok(false);
    };
    let raw_rects = x11_input_rectangles(plan);
    let rects: Vec<x11_ffi::XRectangle> = raw_rects
        .iter()
        .filter_map(|[x, y, w, h]| {
            Some(x11_ffi::XRectangle {
                x: i16::try_from(*x).ok()?,
                y: i16::try_from(*y).ok()?,
                width: u16::try_from(*w).ok()?,
                height: u16::try_from(*h).ok()?,
            })
        })
        .collect();
    let (ptr, count) = if rects.is_empty() {
        (std::ptr::null(), 0)
    } else {
        (rects.as_ptr(), rects.len() as i32)
    };
    // SAFETY: `display` is a live Xlib Display and `x11_window` a valid X11 window.
    unsafe {
        x11_ffi::XShapeCombineRectangles(
            display,
            x11_window,
            x11_ffi::SHAPE_INPUT,
            0,
            0,
            ptr,
            count,
            x11_ffi::SHAPE_SET,
            x11_ffi::UNSORTED,
        );
        x11_ffi::XFlush(display);
    }
    Ok(true)
}

#[cfg(target_os = "linux")]
pub(crate) fn apply_initial(
    window: &Window,
    config: &OverlayWindowConfig,
) -> super::CoreResult<()> {
    let plan = if config.click_through {
        X11InputShapePlan::click_through()
    } else {
        X11InputShapePlan::interactive()
    };
    if config.click_through && !apply_x11_shape(window, plan)? {
        // Wayland or XCB handle: configure the layer-shell plan / winit fallback.
        let layer_plan = LayerShellConfig::default().plan_for(None);
        tracing::debug!(
            ?layer_plan,
            "applying Wayland layer-shell click-through abstraction"
        );
        window
            .set_cursor_hittest(!config.click_through)
            .map_err(|err| super::platform_error(err.to_string()))?;
    }
    Ok(())
}

#[cfg(target_os = "linux")]
pub(crate) fn set_click_through(window: &Window, click_through: bool) -> super::CoreResult<()> {
    if click_through {
        if !apply_x11_shape(window, X11InputShapePlan::click_through())? {
            window
                .set_cursor_hittest(false)
                .map_err(|err| super::platform_error(err.to_string()))?;
        }
        Ok(())
    } else {
        // Reset the X11 input shape to the full window; otherwise a previous
        // click-through shape keeps the window non-interactive.
        let size = window.inner_size();
        if size.width > 0 && size.height > 0 {
            let full = X11InputShapePlan::card(WidgetRect::new(
                0,
                0,
                size.width,
                size.height,
            ));
            let _ = apply_x11_shape(window, full)?;
        }
        window
            .set_cursor_hittest(true)
            .map_err(|err| super::platform_error(err.to_string()))
    }
}

#[cfg(target_os = "linux")]
pub(crate) fn set_interactive_region(
    window: &Window,
    region: Option<WidgetRect>,
) -> super::CoreResult<()> {
    let plan = match region {
        Some(rect) => X11InputShapePlan::card(rect),
        None => X11InputShapePlan::interactive(),
    };
    if !apply_x11_shape(window, plan)? && region.is_some() {
        window
            .set_cursor_hittest(true)
            .map_err(|err| super::platform_error(err.to_string()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_server_detection() {
        assert_eq!(
            detect_display_server(true, true),
            LinuxDisplayServer::Wayland
        );
        assert_eq!(detect_display_server(false, true), LinuxDisplayServer::X11);
        assert_eq!(
            detect_display_server(false, false),
            LinuxDisplayServer::Unknown
        );
    }

    #[test]
    fn x11_input_shape_plans() {
        assert!(x11_input_rectangles(X11InputShapePlan::click_through()).is_empty());
        let rect = WidgetRect::new(4, 8, 100, 40);
        assert_eq!(
            x11_input_rectangles(X11InputShapePlan::card(rect)),
            vec![[4, 8, 100, 40]]
        );
        assert!(x11_input_rectangles(X11InputShapePlan::interactive()).is_empty());
    }

    #[test]
    fn layer_shell_plan_defaults_to_overlay_click_through() {
        let config = LayerShellConfig::default();
        assert_eq!(config.layer, "overlay");
        assert_eq!(config.keyboard_interaction, "none");
        assert_eq!(config.exclusive_zone, -1);
        let plan = config.plan_for(None);
        assert!(plan.click_through);
        assert!(plan.input_region.is_none());
        let rect = WidgetRect::new(1, 2, 3, 4);
        let mut interactive = config;
        interactive.click_through_input = false;
        let card_plan = interactive.plan_for(Some(rect));
        assert!(!card_plan.click_through);
        assert_eq!(card_plan.input_region, Some(rect));
        // Default click-through config must still restrict input to the card
        // while an escalation card is active.
        let default_card_plan = config.plan_for(Some(rect));
        assert!(!default_card_plan.click_through);
        assert_eq!(default_card_plan.input_region, Some(rect));
    }
}
