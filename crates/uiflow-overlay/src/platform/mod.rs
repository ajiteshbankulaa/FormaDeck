//! Cross-OS transparent click-through window integration.
//!
//! Pure geometry and flag-computation helpers live alongside `#[cfg]`-gated
//! OS windowing code (the only place this crate uses `unsafe`).

pub mod linux;
pub mod macos;
pub mod windows;

use uiflow_core::{CompanionAnchor, CoreError, CoreResult};
use winit::dpi::PhysicalPosition;
use winit::window::Window;

use crate::escalation::{InteractionMode, WidgetRect};
use crate::window::OverlayWindowConfig;

/// Physical-pixel screen/work-area rectangle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PhysicalRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl PhysicalRect {
    pub const fn new(x: i32, y: i32, width: u32, height: u32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }
}

pub(crate) fn platform_error(message: impl Into<String>) -> CoreError {
    CoreError::Adapter {
        adapter: "overlay-window".into(),
        message: message.into(),
    }
}

/// Convert a logical margin to physical pixels using the window DPI scale.
pub fn logical_margin_to_physical(margin_logical: i32, dpi_scale: f64) -> i32 {
    let scale = if dpi_scale.is_finite() && dpi_scale > 0.0 {
        dpi_scale
    } else {
        1.0
    };
    ((margin_logical.max(0) as f64) * scale).round() as i32
}

/// DPI-aware anchor placement in physical pixels.
pub fn compute_anchor_position(
    work_area: PhysicalRect,
    window_width: u32,
    window_height: u32,
    anchor: CompanionAnchor,
    margin_physical: i32,
) -> (i32, i32) {
    let margin = margin_physical.max(0) as i64;
    let ww = window_width.min(i32::MAX as u32) as i64;
    let wh = window_height.min(i32::MAX as u32) as i64;
    let left = work_area.x as i64;
    let top = work_area.y as i64;
    let right = left + work_area.width.min(i32::MAX as u32) as i64;
    let bottom = top + work_area.height.min(i32::MAX as u32) as i64;
    let (x, y) = match anchor {
        CompanionAnchor::BottomRight => (right - ww - margin, bottom - wh - margin),
        CompanionAnchor::BottomLeft => (left + margin, bottom - wh - margin),
        CompanionAnchor::TopRight => (right - ww - margin, top + margin),
        CompanionAnchor::TopLeft => (left + margin, top + margin),
        CompanionAnchor::Floating => (
            left + (right - left - ww) / 2,
            top + (bottom - top - wh) / 2,
        ),
    };
    (
        x.clamp(i32::MIN as i64, i32::MAX as i64) as i32,
        y.clamp(i32::MIN as i64, i32::MAX as i64) as i32,
    )
}

fn fallback_work_area(window: &Window) -> Option<PhysicalRect> {
    let monitor = window.current_monitor()?;
    let pos = monitor.position();
    let size = monitor.size();
    Some(PhysicalRect::new(pos.x, pos.y, size.width, size.height))
}

fn platform_work_area(window: &Window) -> Option<PhysicalRect> {
    #[cfg(target_os = "windows")]
    {
        if let Some(area) = windows::work_area(window) {
            return Some(area);
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = window;
    }
    fallback_work_area(window)
}

/// Apply initial OS-specific window flags (layered/click-through/DPI setup).
pub fn apply_initial_attributes(window: &Window, config: &OverlayWindowConfig) -> CoreResult<()> {
    #[cfg(target_os = "windows")]
    {
        windows::apply_initial(window, config)
    }
    #[cfg(target_os = "macos")]
    {
        macos::apply_initial(window, config)
    }
    #[cfg(target_os = "linux")]
    {
        linux::apply_initial(window, config)
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        let _ = (window, config);
        Ok(())
    }
}

/// Toggle full click-through on the native window.
pub fn set_click_through(window: &Window, click_through: bool) -> CoreResult<()> {
    #[cfg(target_os = "windows")]
    {
        windows::set_click_through(window, click_through)
    }
    #[cfg(target_os = "macos")]
    {
        macos::set_click_through(window, click_through)
    }
    #[cfg(target_os = "linux")]
    {
        linux::set_click_through(window, click_through)
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        window
            .set_cursor_hittest(!click_through)
            .map_err(|err| platform_error(err.to_string()))
    }
}

/// Restrict native mouse hit-testing to `region`, or clear it with `None`.
pub fn set_interactive_region(window: &Window, region: Option<WidgetRect>) -> CoreResult<()> {
    #[cfg(target_os = "windows")]
    {
        windows::set_interactive_region(window, region)
    }
    #[cfg(target_os = "macos")]
    {
        macos::set_interactive_region(window, region)
    }
    #[cfg(target_os = "linux")]
    {
        linux::set_interactive_region(window, region)
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        let _ = region;
        Ok(())
    }
}

/// Synchronize OS hit-testing with the controller's interaction mode.
///
/// Escalation card active: only the card rect is interactive. Resolved or
/// absent: immediately restore full click-through.
pub fn apply_interaction_mode(window: &Window, mode: InteractionMode) -> CoreResult<()> {
    match mode {
        InteractionMode::ClickThrough => {
            set_interactive_region(window, None)?;
            set_click_through(window, true)
        }
        InteractionMode::EscalationCard(rect) => {
            set_click_through(window, false)?;
            set_interactive_region(window, Some(rect))
        }
    }
}

/// Position the window at its DPI-aware screen anchor.
pub fn anchor_window(
    window: &Window,
    anchor: CompanionAnchor,
    margin_logical: i32,
) -> CoreResult<()> {
    let work = platform_work_area(window)
        .ok_or_else(|| platform_error("no active monitor available for DPI-aware anchoring"))?;
    let size = window.inner_size();
    let scale = window.scale_factor();
    let margin = logical_margin_to_physical(margin_logical, scale);
    let (x, y) = compute_anchor_position(work, size.width, size.height, anchor, margin);
    window.set_outer_position(PhysicalPosition::new(x, y));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anchor_positions_respect_work_area_and_dpi() {
        let work = PhysicalRect::new(0, 0, 1920, 1040);
        let margin = logical_margin_to_physical(8, 1.5);
        assert_eq!(margin, 12);
        assert_eq!(
            compute_anchor_position(work, 200, 200, CompanionAnchor::BottomRight, margin),
            (1920 - 200 - 12, 1040 - 200 - 12)
        );
        assert_eq!(
            compute_anchor_position(work, 200, 200, CompanionAnchor::TopLeft, margin),
            (12, 12)
        );
        let work2 = PhysicalRect::new(100, 50, 1200, 800);
        assert_eq!(
            compute_anchor_position(work2, 100, 100, CompanionAnchor::Floating, 0),
            (100 + 550, 50 + 350)
        );
    }

    #[test]
    fn anchor_handles_bad_scale() {
        assert_eq!(logical_margin_to_physical(10, f64::NAN), 10);
        assert_eq!(logical_margin_to_physical(10, 0.0), 10);
        assert_eq!(logical_margin_to_physical(10, 2.0), 20);
    }
}
