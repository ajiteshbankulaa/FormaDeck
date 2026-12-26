//! Per-App Window Skin Overlay — upgrade-proof, click-through theming for
//! Electron-fuse-locked apps (Freebuff, DeepAI Code, Docker Desktop, Codex).
//!
//! Tracks the foreground window via Win32 (`GetForegroundWindow` +
//! `DwmGetWindowAttribute` extended frame bounds) and locks a frameless,
//! transparent, always-on-top, click-through Tauri overlay window pixel-exact
//! onto any matching target app. Never touches app binaries, ASARs, or flags.

use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use tauri::AppHandle;
use uiflow_core::ThemeManifest;

#[cfg(windows)]
use tauri::{Emitter, Manager, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindowBuilder};

#[cfg(windows)]
pub const WINDOW_SKIN_LABEL: &str = "window-skin";

fn default_target_apps() -> Vec<String> {
    vec![
        "Freebuff".to_string(),
        "DeepAI Code".to_string(),
        "Docker Desktop".to_string(),
        "Codex".to_string(),
        "Antigravity".to_string(),
        "OpenCode".to_string(),
    ]
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowSkinState {
    pub enabled: bool,
    pub border_enabled: bool,
    pub tint_opacity: f64,
    pub scanlines: bool,
    pub accent: String,
    pub bg: String,
    pub surface: String,
    pub pack_name: String,
    pub target_apps: Vec<String>,
    pub active_app: Option<String>,
}

impl Default for WindowSkinState {
    fn default() -> Self {
        Self {
            enabled: false,
            border_enabled: true,
            tint_opacity: 0.0,
            scanlines: false,
            accent: "#7c8cff".to_string(),
            bg: "#0b0d11".to_string(),
            surface: "#141824".to_string(),
            pack_name: "Cyberdeck Kuro".to_string(),
            target_apps: default_target_apps(),
            active_app: None,
        }
    }
}

#[derive(Clone, Default)]
pub struct WindowSkinStore {
    state: Arc<Mutex<WindowSkinState>>,
}

impl WindowSkinStore {
    pub fn get(&self) -> WindowSkinState {
        self.state.lock().map(|g| g.clone()).unwrap_or_default()
    }

    pub fn apply_theme(&self, theme: &ThemeManifest) -> WindowSkinState {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.accent = theme.tokens.accent.clone();
        guard.bg = theme.tokens.background.clone();
        guard.surface = theme.tokens.surface.clone();
        guard.pack_name = theme.name.clone();
        guard.scanlines = !theme.shaders.is_empty();
        guard.clone()
    }

    pub fn update_config(
        &self,
        enabled: bool,
        border_enabled: bool,
        tint_opacity: f64,
        target_apps: Vec<String>,
    ) -> WindowSkinState {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.enabled = enabled;
        guard.border_enabled = border_enabled;
        guard.tint_opacity = tint_opacity.clamp(0.0, 0.35);
        guard.target_apps = target_apps
            .into_iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        if !enabled {
            guard.active_app = None;
        }
        guard.clone()
    }

    #[cfg(windows)]
    fn set_active_app(&self, app_name: Option<String>) -> Option<WindowSkinState> {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if guard.active_app != app_name {
            guard.active_app = app_name;
            return Some(guard.clone());
        }
        None
    }
}

/// Pure process/path matcher (strips `.exe`, matches full path for MSIX apps
/// like `OpenAI.Codex_*\app\ChatGPT.exe`, and ignores FormaDeck itself).
pub fn matches_target_app(exe_path: &str, targets: &[String]) -> Option<String> {
    let raw = exe_path.trim();
    if raw.is_empty() {
        return None;
    }
    let full_lower = raw.to_lowercase().replace('/', "\\");
    let stem = raw
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(raw)
        .trim_end_matches(".exe")
        .trim_end_matches(".EXE")
        .trim();
    let stem_lower = stem.to_lowercase();
    if stem_lower.is_empty()
        || stem_lower.contains("uiflow-studio")
        || stem_lower == "formadeck"
        || full_lower.contains("uiflow-studio")
    {
        return None;
    }
    for target in targets {
        let t_clean = target.trim().to_lowercase();
        if t_clean.is_empty() {
            continue;
        }
        if stem_lower == t_clean
            || stem_lower.contains(&t_clean)
            || t_clean.contains(&stem_lower)
            || full_lower.contains(&t_clean)
        {
            return Some(target.clone());
        }
        if t_clean == "codex"
            && (full_lower.contains("openai.codex")
                || (stem_lower == "chatgpt" && full_lower.contains("codex")))
        {
            return Some(target.clone());
        }
    }
    None
}

#[cfg(windows)]
mod win32 {
    use std::ffi::c_void;

    pub type Hwnd = *mut c_void;
    pub type Handle = *mut c_void;

    #[repr(C)]
    #[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
    pub struct Rect {
        pub left: i32,
        pub top: i32,
        pub right: i32,
        pub bottom: i32,
    }

    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    const DWMWA_EXTENDED_FRAME_BOUNDS: u32 = 9;

    #[link(name = "user32")]
    extern "system" {
        fn GetForegroundWindow() -> Hwnd;
        fn IsIconic(hwnd: Hwnd) -> i32;
        fn GetWindowThreadProcessId(hwnd: Hwnd, lpdw_process_id: *mut u32) -> u32;
        fn GetWindowRect(hwnd: Hwnd, lp_rect: *mut Rect) -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn OpenProcess(dw_desired_access: u32, b_inherit_handle: i32, dw_process_id: u32) -> Handle;
        fn QueryFullProcessImageNameW(
            h_process: Handle,
            dw_flags: u32,
            lp_exe_name: *mut u16,
            lpdw_size: *mut u32,
        ) -> i32;
        fn CloseHandle(h_object: Handle) -> i32;
    }

    #[link(name = "dwmapi")]
    extern "system" {
        fn DwmGetWindowAttribute(
            hwnd: Hwnd,
            dw_attribute: u32,
            pv_attribute: *mut c_void,
            cb_attribute: u32,
        ) -> i32;
    }

    pub fn foreground_window_info() -> Option<(isize, String, Rect)> {
        unsafe {
            let hwnd = GetForegroundWindow();
            if hwnd.is_null() || IsIconic(hwnd) != 0 {
                return None;
            }
            let mut pid: u32 = 0;
            GetWindowThreadProcessId(hwnd, &mut pid);
            if pid == 0 || pid == std::process::id() {
                return None;
            }
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if handle.is_null() {
                return None;
            }
            let mut buf = vec![0u16; 512];
            let mut size = buf.len() as u32;
            let ok_name = QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut size);
            CloseHandle(handle);
            if ok_name == 0 || size == 0 {
                return None;
            }
            let full_path = String::from_utf16_lossy(&buf[..size as usize]);

            let mut rect = Rect::default();
            let hr = DwmGetWindowAttribute(
                hwnd,
                DWMWA_EXTENDED_FRAME_BOUNDS,
                (&mut rect as *mut Rect).cast::<c_void>(),
                std::mem::size_of::<Rect>() as u32,
            );
            if hr != 0 && GetWindowRect(hwnd, &mut rect) == 0 {
                return None;
            }
            Some((hwnd as isize, full_path, rect))
        }
    }
}

#[cfg(windows)]
fn ensure_skin_window(app: &AppHandle) -> Result<tauri::WebviewWindow, String> {
    if let Some(win) = app.get_webview_window(WINDOW_SKIN_LABEL) {
        return Ok(win);
    }
    let win = WebviewWindowBuilder::new(
        app,
        WINDOW_SKIN_LABEL,
        WebviewUrl::App("index.html#overlay-window-skin".into()),
    )
    .title("FormaDeck Window Skin")
    .decorations(false)
    .transparent(true)
    .always_on_top(true)
    .skip_taskbar(true)
    .shadow(false)
    .resizable(false)
    .focused(false)
    .visible(false)
    .inner_size(640.0, 480.0)
    .build()
    .map_err(|err| format!("Failed creating window-skin overlay: {err}"))?;
    let _ = win.set_ignore_cursor_events(true);
    Ok(win)
}

/// Pre-create the hidden `window-skin` overlay on the main UI thread so
/// Windows WebView2 initializes cleanly before any background tracker updates.
pub fn init_window_skin_window(app: &AppHandle) {
    #[cfg(windows)]
    {
        let _ = ensure_skin_window(app);
    }
    #[cfg(not(windows))]
    {
        let _ = app;
    }
}

/// Start the lightweight foreground window tracker for Per-App Window Skin Overlays.
pub fn spawn_window_skin_tracker(app: AppHandle, store: WindowSkinStore) {
    #[cfg(windows)]
    {
        std::thread::spawn(move || {
            let mut last_hwnd: isize = 0;
            let mut last_rect = win32::Rect::default();
            let mut visible = false;

            loop {
                std::thread::sleep(std::time::Duration::from_millis(80));
                let snap = store.get();
                if !snap.enabled || snap.target_apps.is_empty() {
                    if visible {
                        let app_h = app.clone();
                        let _ = app.run_on_main_thread(move || {
                            if let Some(win) = app_h.get_webview_window(WINDOW_SKIN_LABEL) {
                                let _ = win.hide();
                            }
                        });
                        visible = false;
                        last_hwnd = 0;
                    }
                    if let Some(updated) = store.set_active_app(None) {
                        let _ = app.emit("formadeck:window-skin-state", &updated);
                    }
                    continue;
                }

                let Some((hwnd, exe_path, rect)) = win32::foreground_window_info() else {
                    if visible {
                        let app_h = app.clone();
                        let _ = app.run_on_main_thread(move || {
                            if let Some(win) = app_h.get_webview_window(WINDOW_SKIN_LABEL) {
                                let _ = win.hide();
                            }
                        });
                        visible = false;
                        last_hwnd = 0;
                    }
                    if let Some(updated) = store.set_active_app(None) {
                        let _ = app.emit("formadeck:window-skin-state", &updated);
                    }
                    continue;
                };

                let w = rect.right - rect.left;
                let h = rect.bottom - rect.top;
                let matched = if w > 100 && h > 100 {
                    matches_target_app(&exe_path, &snap.target_apps)
                } else {
                    None
                };

                if let Some(app_label) = matched {
                    if !visible || hwnd != last_hwnd || rect != last_rect {
                        let app_h = app.clone();
                        let left = rect.left;
                        let top = rect.top;
                        let width = w as u32;
                        let height = h as u32;
                        let _ = app.run_on_main_thread(move || {
                            if let Ok(win) = ensure_skin_window(&app_h) {
                                let _ = win.set_ignore_cursor_events(true);
                                let _ = win.set_position(PhysicalPosition::new(left, top));
                                let _ = win.set_size(PhysicalSize::new(width, height));
                                let _ = win.show();
                            }
                        });
                        last_hwnd = hwnd;
                        last_rect = rect;
                        visible = true;
                    }
                    if let Some(updated) = store.set_active_app(Some(app_label)) {
                        let _ = app.emit("formadeck:window-skin-state", &updated);
                    }
                } else {
                    if visible {
                        let app_h = app.clone();
                        let _ = app.run_on_main_thread(move || {
                            if let Some(win) = app_h.get_webview_window(WINDOW_SKIN_LABEL) {
                                let _ = win.hide();
                            }
                        });
                        visible = false;
                        last_hwnd = 0;
                    }
                    if let Some(updated) = store.set_active_app(None) {
                        let _ = app.emit("formadeck:window-skin-state", &updated);
                    }
                }
            }
        });
    }
    #[cfg(not(windows))]
    {
        let _ = (app, store);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_target_process_names_case_insensitively() {
        let targets = default_target_apps();
        assert_eq!(
            matches_target_app(
                r"C:\Users\dev\AppData\Local\Programs\@codebufffreebuff-desktop\Freebuff.exe",
                &targets
            ),
            Some("Freebuff".to_string())
        );
        assert_eq!(
            matches_target_app(
                r"C:\Users\dev\AppData\Local\Programs\deepai-code-desktop\DeepAI Code.exe",
                &targets
            ),
            Some("DeepAI Code".to_string())
        );
        assert_eq!(
            matches_target_app(
                r"C:\Program Files\Docker\Docker\frontend\Docker Desktop.exe",
                &targets
            ),
            Some("Docker Desktop".to_string())
        );
        assert_eq!(
            matches_target_app(
                r"C:\Program Files\WindowsApps\OpenAI.Codex\app\Codex.exe",
                &targets
            ),
            Some("Codex".to_string())
        );
        assert_eq!(
            matches_target_app(
                r"C:\Program Files\WindowsApps\OpenAI.Codex_26.1218.6710.0_x64__2p2nqsd0c76g0\app\ChatGPT.exe",
                &targets
            ),
            Some("Codex".to_string())
        );
        assert_eq!(
            matches_target_app(
                r"C:\Users\ajite\AppData\Local\Programs\Antigravity\Antigravity.exe",
                &targets
            ),
            Some("Antigravity".to_string())
        );
        assert_eq!(
            matches_target_app(
                r"C:\Users\ajite\AppData\Local\Programs\ai.opencode.desktop\opencode-desktop.exe",
                &targets
            ),
            Some("OpenCode".to_string())
        );
        // Never overlay FormaDeck itself or unrelated apps.
        assert_eq!(matches_target_app("uiflow-studio-tauri.exe", &targets), None);
        assert_eq!(matches_target_app("notepad.exe", &targets), None);
    }
}
