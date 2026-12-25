//! macOS transparent click-through window support.
//!
//! Configures `ignoresMouseEvents = true`, floating window level, and
//! `canJoinAllSpaces | fullScreenAuxiliary` collection behavior.

#[cfg(target_os = "macos")]
use winit::window::Window;

#[cfg(target_os = "macos")]
use crate::escalation::WidgetRect;
#[cfg(target_os = "macos")]
use crate::window::OverlayWindowConfig;

pub const NSFLOATING_WINDOW_LEVEL: i64 = 3;
pub const NSNORMAL_WINDOW_LEVEL: i64 = 0;
pub const NS_WINDOW_COLLECTION_BEHAVIOR_CAN_JOIN_ALL_SPACES: u64 = 1 << 0;
pub const NS_WINDOW_COLLECTION_BEHAVIOR_FULL_SCREEN_AUXILIARY: u64 = 1 << 8;

/// Pure macOS window behavior descriptor (unit-testable cross-platform).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MacWindowBehavior {
    pub ignores_mouse_events: bool,
    pub window_level: i64,
    pub collection_behavior: u64,
    pub has_shadow: bool,
}

impl Default for MacWindowBehavior {
    fn default() -> Self {
        Self {
            ignores_mouse_events: true,
            window_level: NSFLOATING_WINDOW_LEVEL,
            collection_behavior: NS_WINDOW_COLLECTION_BEHAVIOR_CAN_JOIN_ALL_SPACES
                | NS_WINDOW_COLLECTION_BEHAVIOR_FULL_SCREEN_AUXILIARY,
            has_shadow: false,
        }
    }
}

pub fn behavior_for(click_through: bool, always_on_top: bool) -> MacWindowBehavior {
    let floating = always_on_top || click_through;
    MacWindowBehavior {
        ignores_mouse_events: click_through,
        window_level: if floating {
            NSFLOATING_WINDOW_LEVEL
        } else {
            NSNORMAL_WINDOW_LEVEL
        },
        collection_behavior: if floating {
            NS_WINDOW_COLLECTION_BEHAVIOR_CAN_JOIN_ALL_SPACES
                | NS_WINDOW_COLLECTION_BEHAVIOR_FULL_SCREEN_AUXILIARY
        } else {
            0
        },
        has_shadow: false,
    }
}

#[cfg(target_os = "macos")]
mod objc_runtime {
    use std::ffi::{c_char, c_void};

    #[link(name = "objc")]
    extern "C" {
        fn objc_msgSend();
        fn sel_registerName(name: *const c_char) -> *mut c_void;
    }

    pub type Id = *mut c_void;
    pub type Sel = *mut c_void;

    fn selector(name: &[u8]) -> Sel {
        // SAFETY: all selector byte strings are NUL-terminated literals.
        unsafe { sel_registerName(name.as_ptr() as *const c_char) }
    }

    pub unsafe fn msg_id(obj: Id, name: &[u8]) -> Id {
        let sel = selector(name);
        // SAFETY: ABI matches `id (*)(id, SEL)` for objc_msgSend.
        let send: unsafe extern "C" fn(Id, Sel) -> Id =
            std::mem::transmute(objc_msgSend as *const ());
        send(obj, sel)
    }

    pub unsafe fn msg_void_i8(obj: Id, name: &[u8], value: i8) {
        let sel = selector(name);
        // SAFETY: ABI matches `void (*)(id, SEL, BOOL)`; BOOL is one byte.
        let send: unsafe extern "C" fn(Id, Sel, i8) =
            std::mem::transmute(objc_msgSend as *const ());
        send(obj, sel, value);
    }

    pub unsafe fn msg_void_isize(obj: Id, name: &[u8], value: isize) {
        let sel = selector(name);
        // SAFETY: ABI matches `void (*)(id, SEL, NSInteger)`.
        let send: unsafe extern "C" fn(Id, Sel, isize) =
            std::mem::transmute(objc_msgSend as *const ());
        send(obj, sel, value);
    }

    pub unsafe fn msg_void_u64(obj: Id, name: &[u8], value: u64) {
        let sel = selector(name);
        // SAFETY: ABI matches `void (*)(id, SEL, NSUInteger)`.
        let send: unsafe extern "C" fn(Id, Sel, u64) =
            std::mem::transmute(objc_msgSend as *const ());
        send(obj, sel, value);
    }
}

#[cfg(target_os = "macos")]
fn ns_window_of(window: &Window) -> super::CoreResult<objc_runtime::Id> {
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let handle = window
        .window_handle()
        .map_err(|err| super::platform_error(format!("missing window handle: {err}")))?;
    match handle.as_raw() {
        RawWindowHandle::AppKit(h) => {
            let view = h.ns_view.as_ptr() as objc_runtime::Id;
            // SAFETY: `view` is a live NSView owned by winit on the main thread.
            let ns_window = unsafe { objc_runtime::msg_id(view, b"window\0") };
            if ns_window.is_null() {
                Err(super::platform_error("NSView has no backing NSWindow"))
            } else {
                Ok(ns_window)
            }
        }
        _ => Err(super::platform_error("window is not an AppKit window")),
    }
}

#[cfg(target_os = "macos")]
fn apply_behavior(ns_window: objc_runtime::Id, behavior: MacWindowBehavior) {
    // SAFETY: `ns_window` is a live NSWindow and each selector is an AppKit setter.
    unsafe {
        objc_runtime::msg_void_i8(
            ns_window,
            b"setIgnoresMouseEvents:\0",
            if behavior.ignores_mouse_events { 1 } else { 0 },
        );
        objc_runtime::msg_void_isize(ns_window, b"setLevel:\0", behavior.window_level as isize);
        objc_runtime::msg_void_u64(
            ns_window,
            b"setCollectionBehavior:\0",
            behavior.collection_behavior,
        );
        objc_runtime::msg_void_i8(
            ns_window,
            b"setHasShadow:\0",
            if behavior.has_shadow { 1 } else { 0 },
        );
    }
}

#[cfg(target_os = "macos")]
pub(crate) fn apply_initial(
    window: &Window,
    config: &OverlayWindowConfig,
) -> super::CoreResult<()> {
    let ns_window = ns_window_of(window)?;
    let behavior = behavior_for(config.click_through, config.always_on_top);
    apply_behavior(ns_window, behavior);
    Ok(())
}

#[cfg(target_os = "macos")]
pub(crate) fn set_click_through(window: &Window, click_through: bool) -> super::CoreResult<()> {
    let ns_window = ns_window_of(window)?;
    // SAFETY: `ns_window` is a live NSWindow on the main thread.
    unsafe {
        objc_runtime::msg_void_i8(
            ns_window,
            b"setIgnoresMouseEvents:\0",
            if click_through { 1 } else { 0 },
        );
    }
    Ok(())
}

#[cfg(target_os = "macos")]
pub(crate) fn set_interactive_region(
    window: &Window,
    region: Option<WidgetRect>,
) -> super::CoreResult<()> {
    if region.is_some() {
        let ns_window = ns_window_of(window)?;
        // SAFETY: `ns_window` is a live NSWindow on the main thread.
        unsafe {
            objc_runtime::msg_void_i8(ns_window, b"setIgnoresMouseEvents:\0", 0);
        }
    }
    // Clearing a region is followed by `set_click_through(true)` from the
    // platform coordinator, which restores full click-through immediately.
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn click_through_behavior_uses_floating_flags() {
        let behavior = behavior_for(true, true);
        assert!(behavior.ignores_mouse_events);
        assert_eq!(behavior.window_level, NSFLOATING_WINDOW_LEVEL);
        assert_ne!(
            behavior.collection_behavior & NS_WINDOW_COLLECTION_BEHAVIOR_CAN_JOIN_ALL_SPACES,
            0
        );
        assert_ne!(
            behavior.collection_behavior & NS_WINDOW_COLLECTION_BEHAVIOR_FULL_SCREEN_AUXILIARY,
            0
        );
        assert!(!behavior.has_shadow);
    }

    #[test]
    fn interactive_behavior_enables_mouse_events() {
        let behavior = behavior_for(false, true);
        assert!(!behavior.ignores_mouse_events);
        assert_eq!(behavior.window_level, NSFLOATING_WINDOW_LEVEL);
        let normal = behavior_for(false, false);
        assert_eq!(normal.window_level, NSNORMAL_WINDOW_LEVEL);
        assert_eq!(normal.collection_behavior, 0);
    }
}
