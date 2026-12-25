//! Windows transparent click-through window support.
//!
//! Sets `WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE`
//! and uses `SetWindowRgn` to clip click hit-testing to the escalation card rect.

#[cfg(target_os = "windows")]
use winit::window::Window;

use super::PhysicalRect;
use crate::escalation::WidgetRect;
#[cfg(target_os = "windows")]
use crate::window::OverlayWindowConfig;

pub const GWL_EXSTYLE: i32 = -20;
pub const WS_EX_LAYERED: isize = 0x0008_0000;
pub const WS_EX_TRANSPARENT: isize = 0x0000_0020;
pub const WS_EX_TOOLWINDOW: isize = 0x0000_0080;
pub const WS_EX_NOACTIVATE: isize = 0x0800_0000;

pub const SWP_NOSIZE: u32 = 0x0001;
pub const SWP_NOMOVE: u32 = 0x0002;
pub const SWP_NOZORDER: u32 = 0x0004;
pub const SWP_NOACTIVATE: u32 = 0x0010;
pub const SWP_FRAMECHANGED: u32 = 0x0020;

pub const LWA_ALPHA: u32 = 0x0000_0002;
pub const MONITOR_DEFAULTTONEAREST: u32 = 2;

/// Compute the extended window style for the overlay.
pub fn compute_extended_style(current: isize, click_through: bool) -> isize {
    let base = current | WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
    if click_through {
        base | WS_EX_TRANSPARENT
    } else {
        base & !WS_EX_TRANSPARENT
    }
}

/// Convert an optional interaction rect into Win32 region bounds.
pub fn region_bounds(region: Option<WidgetRect>) -> Option<(i32, i32, i32, i32)> {
    let rect = region?;
    if rect.width == 0 || rect.height == 0 {
        return None;
    }
    Some((rect.x, rect.y, rect.right(), rect.bottom()))
}

/// Layered-window alpha byte for a normalized opacity value.
pub fn opacity_to_alpha(opacity: f64) -> u8 {
    if !opacity.is_finite() {
        return 255;
    }
    (opacity.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// Pure conversion of Win32 `RECT` values into a [`PhysicalRect`].
pub fn work_area_from_rects(
    monitor: (i32, i32, i32, i32),
    work: (i32, i32, i32, i32),
) -> PhysicalRect {
    let _ = monitor;
    let (left, top, right, bottom) = work;
    PhysicalRect::new(
        left,
        top,
        (right - left).max(0) as u32,
        (bottom - top).max(0) as u32,
    )
}

#[cfg(target_os = "windows")]
mod win32 {
    use std::ffi::c_void;

    pub type Hwnd = *mut c_void;
    pub type Hrgn = *mut c_void;
    pub type Hmonitor = *mut c_void;

    #[repr(C)]
    #[derive(Debug, Clone, Copy, Default)]
    pub struct Rect {
        pub left: i32,
        pub top: i32,
        pub right: i32,
        pub bottom: i32,
    }

    #[repr(C)]
    #[derive(Debug, Clone, Copy, Default)]
    pub struct MonitorInfo {
        pub cb_size: u32,
        pub rc_monitor: Rect,
        pub rc_work: Rect,
        pub dw_flags: u32,
    }

    #[link(name = "user32")]
    extern "system" {
        pub fn SetWindowPos(
            hwnd: Hwnd,
            insert_after: Hwnd,
            x: i32,
            y: i32,
            cx: i32,
            cy: i32,
            flags: u32,
        ) -> i32;
        pub fn SetLayeredWindowAttributes(hwnd: Hwnd, color_key: u32, alpha: u8, flags: u32)
            -> i32;
        pub fn SetWindowRgn(hwnd: Hwnd, region: Hrgn, redraw: i32) -> i32;
        pub fn GetMonitorInfoW(monitor: Hmonitor, info: *mut MonitorInfo) -> i32;
        pub fn MonitorFromWindow(hwnd: Hwnd, flags: u32) -> Hmonitor;
    }

    #[link(name = "gdi32")]
    extern "system" {
        pub fn CreateRectRgn(x1: i32, y1: i32, x2: i32, y2: i32) -> Hrgn;
        pub fn DeleteObject(object: *mut c_void) -> i32;
    }

    #[cfg(target_pointer_width = "64")]
    #[link(name = "user32")]
    extern "system" {
        pub fn GetWindowLongPtrW(hwnd: Hwnd, index: i32) -> isize;
        pub fn SetWindowLongPtrW(hwnd: Hwnd, index: i32, value: isize) -> isize;
    }

    #[cfg(target_pointer_width = "32")]
    #[link(name = "user32")]
    extern "system" {
        pub fn GetWindowLongW(hwnd: Hwnd, index: i32) -> i32;
        pub fn SetWindowLongW(hwnd: Hwnd, index: i32, value: i32) -> i32;
    }
}

#[cfg(target_os = "windows")]
fn hwnd_of(window: &Window) -> super::CoreResult<win32::Hwnd> {
    use std::ffi::c_void;
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let handle = window
        .window_handle()
        .map_err(|err| super::platform_error(format!("missing window handle: {err}")))?;
    match handle.as_raw() {
        RawWindowHandle::Win32(h) => Ok(h.hwnd.get() as *mut c_void),
        _ => Err(super::platform_error("window is not a Win32 window")),
    }
}

#[cfg(target_os = "windows")]
fn read_ex_style(hwnd: win32::Hwnd) -> isize {
    #[cfg(target_pointer_width = "64")]
    // SAFETY: `hwnd` is a live top-level window owned by this process.
    unsafe {
        win32::GetWindowLongPtrW(hwnd, GWL_EXSTYLE)
    }
    #[cfg(target_pointer_width = "32")]
    // SAFETY: `hwnd` is a live top-level window owned by this process.
    unsafe {
        win32::GetWindowLongW(hwnd, GWL_EXSTYLE) as isize
    }
}

#[cfg(target_os = "windows")]
fn write_ex_style(hwnd: win32::Hwnd, style: isize) {
    #[cfg(target_pointer_width = "64")]
    // SAFETY: `hwnd` is a live top-level window owned by this process.
    unsafe {
        win32::SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style);
    }
    #[cfg(target_pointer_width = "32")]
    // SAFETY: `hwnd` is a live top-level window owned by this process.
    unsafe {
        win32::SetWindowLongW(hwnd, GWL_EXSTYLE, style as i32);
    }
}

#[cfg(target_os = "windows")]
fn refresh_frame(hwnd: win32::Hwnd) -> super::CoreResult<()> {
    // SAFETY: `hwnd` is valid; all geometry flags request only a frame refresh.
    let ok = unsafe {
        win32::SetWindowPos(
            hwnd,
            std::ptr::null_mut(),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        )
    };
    if ok == 0 {
        Err(super::platform_error("SetWindowPos failed"))
    } else {
        Ok(())
    }
}

#[cfg(target_os = "windows")]
pub(crate) fn apply_initial(
    window: &Window,
    config: &OverlayWindowConfig,
) -> super::CoreResult<()> {
    let hwnd = hwnd_of(window)?;
    let current = read_ex_style(hwnd);
    let style = compute_extended_style(current, config.click_through);
    write_ex_style(hwnd, style);
    // SAFETY: `hwnd` is valid and owned by this process.
    unsafe {
        win32::SetLayeredWindowAttributes(hwnd, 0, opacity_to_alpha(config.opacity), LWA_ALPHA);
    }
    refresh_frame(hwnd)
}

#[cfg(target_os = "windows")]
pub(crate) fn set_click_through(window: &Window, click_through: bool) -> super::CoreResult<()> {
    let hwnd = hwnd_of(window)?;
    let current = read_ex_style(hwnd);
    let style = compute_extended_style(current, click_through);
    write_ex_style(hwnd, style);
    if click_through {
        // Clearing the window region restores fully transparent hit-testing.
        // SAFETY: passing a null region removes any existing region.
        unsafe {
            win32::SetWindowRgn(hwnd, std::ptr::null_mut(), 1);
        }
    }
    refresh_frame(hwnd)
}

#[cfg(target_os = "windows")]
pub(crate) fn set_interactive_region(
    window: &Window,
    region: Option<WidgetRect>,
) -> super::CoreResult<()> {
    let hwnd = hwnd_of(window)?;
    match region_bounds(region) {
        Some((left, top, right, bottom)) => {
            // SAFETY: CreateRectRgn creates a GDI region owned by us until SetWindowRgn.
            let hrgn = unsafe { win32::CreateRectRgn(left, top, right, bottom) };
            if hrgn.is_null() {
                return Err(super::platform_error("CreateRectRgn failed"));
            }
            // SAFETY: `hwnd` is valid; on success Windows owns `hrgn`.
            let ok = unsafe { win32::SetWindowRgn(hwnd, hrgn, 1) };
            if ok == 0 {
                // SAFETY: SetWindowRgn failed so we still own the region handle.
                unsafe {
                    win32::DeleteObject(hrgn);
                }
                return Err(super::platform_error("SetWindowRgn failed"));
            }
            Ok(())
        }
        None => {
            // SAFETY: passing a null region removes any existing region.
            let ok = unsafe { win32::SetWindowRgn(hwnd, std::ptr::null_mut(), 1) };
            if ok == 0 {
                Err(super::platform_error("SetWindowRgn(clear) failed"))
            } else {
                Ok(())
            }
        }
    }
}

#[cfg(target_os = "windows")]
pub(crate) fn work_area(window: &Window) -> Option<super::PhysicalRect> {
    use std::mem::size_of;
    let hwnd = hwnd_of(window).ok()?;
    // SAFETY: `hwnd` is valid; MonitorFromWindow queries the nearest monitor.
    let monitor = unsafe { win32::MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
    if monitor.is_null() {
        return None;
    }
    let mut info = win32::MonitorInfo {
        cb_size: size_of::<win32::MonitorInfo>() as u32,
        ..Default::default()
    };
    // SAFETY: `info` is a valid MONITORINFO buffer with size initialized.
    let ok = unsafe { win32::GetMonitorInfoW(monitor, &mut info) };
    if ok == 0 {
        return None;
    }
    Some(work_area_from_rects(
        (
            info.rc_monitor.left,
            info.rc_monitor.top,
            info.rc_monitor.right,
            info.rc_monitor.bottom,
        ),
        (
            info.rc_work.left,
            info.rc_work.top,
            info.rc_work.right,
            info.rc_work.bottom,
        ),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extended_style_contains_required_flags() {
        let style = compute_extended_style(0, true);
        assert_ne!(style & WS_EX_LAYERED, 0);
        assert_ne!(style & WS_EX_TRANSPARENT, 0);
        assert_ne!(style & WS_EX_TOOLWINDOW, 0);
        assert_ne!(style & WS_EX_NOACTIVATE, 0);

        let interactive = compute_extended_style(style, false);
        assert_ne!(interactive & WS_EX_LAYERED, 0);
        assert_eq!(interactive & WS_EX_TRANSPARENT, 0);

        // Existing unrelated style bits are preserved.
        let preserved = compute_extended_style(0x0001_0000, true);
        assert_ne!(preserved & 0x0001_0000, 0);
    }

    #[test]
    fn region_bounds_map_to_window_region() {
        let rect = WidgetRect::new(10, 20, 100, 50);
        assert_eq!(region_bounds(Some(rect)), Some((10, 20, 110, 70)));
        assert_eq!(region_bounds(None), None);
        assert_eq!(region_bounds(Some(WidgetRect::new(0, 0, 0, 10))), None);
    }

    #[test]
    fn opacity_and_work_area_helpers() {
        assert_eq!(opacity_to_alpha(0.95), 242);
        assert_eq!(opacity_to_alpha(f64::NAN), 255);
        let area = work_area_from_rects((0, 0, 1920, 1080), (0, 0, 1920, 1040));
        assert_eq!(area, PhysicalRect::new(0, 0, 1920, 1040));
    }
}
