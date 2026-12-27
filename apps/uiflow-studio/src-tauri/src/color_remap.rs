//! Real-Time Per-Pixel Color-Remap Compositor for locked desktop apps.
//!
//! Unlike a translucent gradient wash, this compositor captures the focused
//! target window via Win32 `PrintWindow(PW_RENDERFULLCONTENT)`, runs a fast
//! 256-entry neutral-luminance LUT + accent-hue pixel remapper in Rust with
//! 100% opaque remapped pixels (`alpha = 255`), and presents the result in a
//! click-through layered Win32 window (`WS_EX_LAYERED | WS_EX_TRANSPARENT |
//! WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE`) locked pixel-exact
//! onto the target app (`Freebuff`, `DeepAI Code`, `Docker Desktop`, `Codex`).
//!
//! Never modifies signed binaries, `app.asar`, or launch flags.

use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use uiflow_core::{AppearanceMode, ThemeManifest};

pub fn default_target_apps() -> Vec<String> {
    vec![
        "Freebuff".to_string(),
        "DeepAI Code".to_string(),
        "Docker Desktop".to_string(),
        "Codex".to_string(),
    ]
}

fn parse_hex_rgb(raw: &str, fallback: [u8; 3]) -> [u8; 3] {
    let s = raw.trim().trim_start_matches('#');
    if s.len() >= 6 {
        let r = u8::from_str_radix(&s[0..2], 16).unwrap_or(fallback[0]);
        let g = u8::from_str_radix(&s[2..4], 16).unwrap_or(fallback[1]);
        let b = u8::from_str_radix(&s[4..6], 16).unwrap_or(fallback[2]);
        return [r, g, b];
    }
    if s.len() == 3 {
        let nib = |i: usize, fb: u8| {
            u8::from_str_radix(&s[i..=i], 16)
                .map(|v| v * 17)
                .unwrap_or(fb)
        };
        return [nib(0, fallback[0]), nib(1, fallback[1]), nib(2, fallback[2])];
    }
    fallback
}

fn is_light_rgb(rgb: [u8; 3]) -> bool {
    let lum = (0.299 * rgb[0] as f32 + 0.587 * rgb[1] as f32 + 0.114 * rgb[2] as f32) / 255.0;
    lum > 0.55
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RemapPalette {
    pub bg: [u8; 3],
    pub surface: [u8; 3],
    pub fg: [u8; 3],
    pub muted: [u8; 3],
    pub accent: [u8; 3],
    pub is_light: bool,
}

impl RemapPalette {
    pub fn from_state(state: &ColorRemapState) -> Self {
        let bg = parse_hex_rgb(&state.bg, [11, 13, 17]);
        Self {
            bg,
            surface: parse_hex_rgb(&state.surface, [20, 24, 36]),
            fg: parse_hex_rgb(&state.fg, [230, 237, 243]),
            muted: parse_hex_rgb(&state.muted, [122, 130, 143]),
            accent: parse_hex_rgb(&state.accent, [124, 140, 255]),
            is_light: state.is_light || is_light_rgb(bg),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ColorRemapState {
    pub enabled: bool,
    pub strength: f64,
    pub accent: String,
    pub bg: String,
    pub surface: String,
    pub fg: String,
    pub muted: String,
    pub is_light: bool,
    pub pack_name: String,
    pub target_apps: Vec<String>,
    pub active_app: Option<String>,
}

impl Default for ColorRemapState {
    fn default() -> Self {
        Self {
            enabled: true,
            strength: 1.0,
            accent: "#7c8cff".to_string(),
            bg: "#0b0d11".to_string(),
            surface: "#141824".to_string(),
            fg: "#e6edf3".to_string(),
            muted: "#7a828f".to_string(),
            is_light: false,
            pack_name: "Cyberdeck Kuro".to_string(),
            target_apps: default_target_apps(),
            active_app: None,
        }
    }
}

#[derive(Clone, Default)]
pub struct ColorRemapStore {
    state: Arc<Mutex<ColorRemapState>>,
}

impl ColorRemapStore {
    pub fn get(&self) -> ColorRemapState {
        self.state.lock().map(|g| g.clone()).unwrap_or_default()
    }

    pub fn apply_theme(&self, theme: &ThemeManifest) -> ColorRemapState {
        let bg = parse_hex_rgb(&theme.tokens.background, [11, 13, 17]);
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.accent = theme.tokens.accent.clone();
        guard.bg = theme.tokens.background.clone();
        guard.surface = theme.tokens.surface.clone();
        guard.fg = theme.tokens.foreground.clone();
        guard.muted = theme.tokens.muted_foreground.clone();
        guard.is_light = theme.appearance == AppearanceMode::Light || is_light_rgb(bg);
        guard.pack_name = theme.name.clone();
        guard.clone()
    }

    pub fn update_config(
        &self,
        enabled: bool,
        strength: f64,
        target_apps: Vec<String>,
    ) -> ColorRemapState {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.enabled = enabled;
        guard.strength = strength.clamp(0.0, 1.0);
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
    fn set_active_app(&self, app_name: Option<String>) {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        guard.active_app = app_name;
    }
}

#[inline]
fn lerp_u8(a: u8, b: u8, t: f32) -> u8 {
    let v = a as f32 + (b as f32 - a as f32) * t.clamp(0.0, 1.0);
    v.round().clamp(0.0, 255.0) as u8
}

#[inline]
fn lerp_rgb(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    [lerp_u8(a[0], b[0], t), lerp_u8(a[1], b[1], t), lerp_u8(a[2], b[2], t)]
}

#[inline]
fn scale_rgb(c: [u8; 3], factor: f32) -> [u8; 3] {
    [
        (c[0] as f32 * factor).round().clamp(0.0, 255.0) as u8,
        (c[1] as f32 * factor).round().clamp(0.0, 255.0) as u8,
        (c[2] as f32 * factor).round().clamp(0.0, 255.0) as u8,
    ]
}

fn sample_average_luma(bgra: &[u8]) -> u32 {
    let px_count = bgra.len() / 4;
    if px_count == 0 {
        return 0;
    }
    let step = (px_count / 4096).max(1);
    let mut sum: u64 = 0;
    let mut count: u64 = 0;
    let mut idx = 0usize;
    while idx < px_count {
        let off = idx * 4;
        let b = bgra[off] as u64;
        let g = bgra[off + 1] as u64;
        let r = bgra[off + 2] as u64;
        sum += (77 * r + 150 * g + 29 * b) >> 8;
        count += 1;
        idx += step;
    }
    sum.checked_div(count).unwrap_or(0) as u32
}

fn build_neutral_lut(palette: &RemapPalette, source_avg_y: u32) -> ([[u8; 3]; 256], bool) {
    let mut lut = [[0u8; 3]; 256];
    let invert = if palette.is_light {
        source_avg_y < 110
    } else {
        source_avg_y > 145
    };
    let dark_bg = scale_rgb(palette.bg, 0.78);
    let bright_bg = scale_rgb(palette.bg, 1.03);

    for (y, slot) in lut.iter_mut().enumerate() {
        let ye = if invert { 255 - y } else { y };
        *slot = if !palette.is_light {
            if ye <= 28 {
                lerp_rgb(dark_bg, palette.bg, ye as f32 / 28.0)
            } else if ye <= 64 {
                lerp_rgb(palette.bg, palette.surface, (ye - 28) as f32 / 36.0)
            } else if ye <= 145 {
                lerp_rgb(palette.surface, palette.muted, (ye - 64) as f32 / 81.0)
            } else {
                lerp_rgb(palette.muted, palette.fg, (ye - 145) as f32 / 110.0)
            }
        } else if ye <= 90 {
            lerp_rgb(palette.fg, palette.muted, ye as f32 / 90.0)
        } else if ye <= 195 {
            lerp_rgb(palette.muted, palette.surface, (ye - 90) as f32 / 105.0)
        } else if ye <= 230 {
            lerp_rgb(palette.surface, palette.bg, (ye - 195) as f32 / 35.0)
        } else {
            lerp_rgb(palette.bg, bright_bg, (ye - 230) as f32 / 25.0)
        };
    }
    (lut, invert)
}

#[inline]
fn remap_chromatic_rgb(
    r: u8,
    g: u8,
    b: u8,
    y: usize,
    neutral: [u8; 3],
    accent: [u8; 3],
    accent_y: f32,
) -> [u8; 3] {
    let ri = r as i32;
    let gi = g as i32;
    let bi = b as i32;

    // Blue / purple / indigo / cyan UI accents -> remap cleanly to theme accent.
    let is_cool_accent = (bi >= ri && bi + 10 >= gi) || (bi > ri + 12 && gi > ri + 12);
    if is_cool_accent {
        let ratio = (y.max(20) as f32 / accent_y).clamp(0.42, 1.55);
        return scale_rgb(accent, ratio);
    }

    // Semantic greens (diff added, success badges) stay recognizably green.
    if gi > ri + 18 && gi > bi + 18 {
        return lerp_rgb([r, g, b], neutral, 0.14);
    }

    // Semantic reds/ambers (errors, diff removed, warnings) stay crisp and readable.
    if ri > bi + 24 && ri >= gi.saturating_sub(8) {
        return lerp_rgb([r, g, b], neutral, 0.12);
    }

    lerp_rgb([r, g, b], neutral, 0.25)
}

/// Real per-pixel BGRA color remapper.
///
/// Transforms neutral backgrounds, panels, borders, and text via a 256-entry
/// luminance LUT matched to `palette`, shifts blue/purple/indigo/cyan UI
/// accents onto `palette.accent`, keeps semantic greens/reds readable, suppresses
/// ClearType subpixel text fringes during dark/light polarity inversion, and
/// outputs 100% opaque pixels (`alpha = 255`) with zero translucent fog.
pub fn remap_bgra_frame_in_place(bgra: &mut [u8], palette: &RemapPalette, strength: f32) {
    let s = strength.clamp(0.0, 1.0);
    if s <= 0.001 {
        for px in bgra.as_chunks_mut::<4>().0 {
            px[3] = 255;
        }
        return;
    }

    let avg_y = sample_average_luma(bgra);
    let (neutral_lut, invert) = build_neutral_lut(palette, avg_y);
    let ar = palette.accent[0] as u32;
    let ag = palette.accent[1] as u32;
    let ab = palette.accent[2] as u32;
    let accent_y = ((77 * ar + 150 * ag + 29 * ab) >> 8).max(40) as f32;

    // When inverting polarity (e.g. dark app -> light theme), raise the chroma
    // gate so 1px ClearType subpixel RGB fringes around glyphs map cleanly to
    // the neutral ink/paper ramp instead of creating colored halos.
    let (chroma_lo, chroma_hi, min_sat) = if invert {
        (78u8, 108u8, 0.42f32)
    } else {
        (24u8, 42u8, 0.20f32)
    };
    let span = (chroma_hi - chroma_lo) as f32;

    for px in bgra.as_chunks_mut::<4>().0 {
        let b = px[0];
        let g = px[1];
        let r = px[2];
        let max_c = r.max(g).max(b);
        let min_c = r.min(g).min(b);
        let chroma = max_c - min_c;
        let sat = chroma as f32 / max_c.max(1) as f32;
        let y = ((77 * r as u32 + 150 * g as u32 + 29 * b as u32) >> 8) as usize;
        let neutral = neutral_lut[y];

        let target = if chroma <= chroma_lo || sat < min_sat {
            neutral
        } else {
            let chrom = remap_chromatic_rgb(r, g, b, y, neutral, palette.accent, accent_y);
            if chroma < chroma_hi {
                // Smoothly blend anti-aliased edges between neutral & chromatic zones.
                lerp_rgb(neutral, chrom, (chroma - chroma_lo) as f32 / span)
            } else {
                chrom
            }
        };

        let out = if s >= 0.999 {
            target
        } else {
            lerp_rgb([r, g, b], target, s)
        };
        px[0] = out[2];
        px[1] = out[1];
        px[2] = out[0];
        px[3] = 255;
    }
}

#[cfg(windows)]
mod win32_compositor {
    use super::{remap_bgra_frame_in_place, ColorRemapStore, RemapPalette};
    use std::ffi::c_void;
    use std::mem::size_of;
    use std::ptr::{null, null_mut};
    use std::time::Duration;

    type Hwnd = *mut c_void;
    type Handle = *mut c_void;
    type Hdc = *mut c_void;
    type Hbitmap = *mut c_void;
    type Hgdiobj = *mut c_void;
    type Hinstance = *mut c_void;
    type Hicon = *mut c_void;
    type Hcursor = *mut c_void;
    type Hbrush = *mut c_void;
    type WndProc = Option<unsafe extern "system" fn(Hwnd, u32, usize, isize) -> isize>;

    #[repr(C)]
    #[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
    struct Rect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    #[repr(C)]
    #[derive(Default, Clone, Copy)]
    struct Point {
        x: i32,
        y: i32,
    }

    #[repr(C)]
    #[derive(Default, Clone, Copy)]
    struct Size {
        cx: i32,
        cy: i32,
    }

    #[repr(C)]
    struct BlendFunction {
        blend_op: u8,
        blend_flags: u8,
        source_constant_alpha: u8,
        alpha_format: u8,
    }

    #[repr(C)]
    struct BitmapInfoHeader {
        bi_size: u32,
        bi_width: i32,
        bi_height: i32,
        bi_planes: u16,
        bi_bit_count: u16,
        bi_compression: u32,
        bi_size_image: u32,
        bi_x_pels_per_meter: i32,
        bi_y_pels_per_meter: i32,
        bi_clr_used: u32,
        bi_clr_important: u32,
    }

    #[repr(C)]
    struct BitmapInfo {
        bmi_header: BitmapInfoHeader,
        bmi_colors: [u32; 1],
    }

    #[repr(C)]
    struct WndClassW {
        style: u32,
        lpfn_wnd_proc: WndProc,
        cb_cls_extra: i32,
        cb_wnd_extra: i32,
        h_instance: Hinstance,
        h_icon: Hicon,
        h_cursor: Hcursor,
        hbr_background: Hbrush,
        lpsz_menu_name: *const u16,
        lpsz_class_name: *const u16,
    }

    #[repr(C)]
    struct Msg {
        hwnd: Hwnd,
        message: u32,
        w_param: usize,
        l_param: isize,
        time: u32,
        pt: Point,
        l_private: u32,
    }

    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    const DWMWA_EXTENDED_FRAME_BOUNDS: u32 = 9;
    const WS_POPUP: u32 = 0x8000_0000;
    const WS_EX_TOPMOST: u32 = 0x0000_0008;
    const WS_EX_TRANSPARENT: u32 = 0x0000_0020;
    const WS_EX_TOOLWINDOW: u32 = 0x0000_0080;
    const WS_EX_LAYERED: u32 = 0x0008_0000;
    const WS_EX_NOACTIVATE: u32 = 0x0800_0000;
    const SW_HIDE: i32 = 0;
    const SWP_NOSIZE: u32 = 0x0001;
    const SWP_NOMOVE: u32 = 0x0002;
    const SWP_NOACTIVATE: u32 = 0x0010;
    const SWP_SHOWWINDOW: u32 = 0x0040;
    const HWND_TOPMOST: isize = -1;
    const PM_REMOVE: u32 = 0x0001;
    const PW_RENDERFULLCONTENT: u32 = 0x0000_0002;
    const BI_RGB: u32 = 0;
    const DIB_RGB_COLORS: u32 = 0;
    const AC_SRC_OVER: u8 = 0;
    const AC_SRC_ALPHA: u8 = 1;
    const ULW_ALPHA: u32 = 2;

    #[link(name = "user32")]
    extern "system" {
        fn GetForegroundWindow() -> Hwnd;
        fn IsIconic(hwnd: Hwnd) -> i32;
        fn GetWindowThreadProcessId(hwnd: Hwnd, lpdw_process_id: *mut u32) -> u32;
        fn GetWindowRect(hwnd: Hwnd, lp_rect: *mut Rect) -> i32;
        fn RegisterClassW(lp_wnd_class: *const WndClassW) -> u16;
        fn CreateWindowExW(
            dw_ex_style: u32,
            lp_class_name: *const u16,
            lp_window_name: *const u16,
            dw_style: u32,
            x: i32,
            y: i32,
            n_width: i32,
            n_height: i32,
            h_wnd_parent: Hwnd,
            h_menu: Handle,
            h_instance: Hinstance,
            lp_param: *mut c_void,
        ) -> Hwnd;
        fn DefWindowProcW(hwnd: Hwnd, msg: u32, w_param: usize, l_param: isize) -> isize;
        fn ShowWindow(hwnd: Hwnd, n_cmd_show: i32) -> i32;
        fn SetWindowPos(
            hwnd: Hwnd,
            h_wnd_insert_after: Hwnd,
            x: i32,
            y: i32,
            cx: i32,
            cy: i32,
            u_flags: u32,
        ) -> i32;
        fn UpdateLayeredWindow(
            hwnd: Hwnd,
            hdc_dst: Hdc,
            ppt_dst: *const Point,
            psize: *const Size,
            hdc_src: Hdc,
            ppt_src: *const Point,
            cr_key: u32,
            pblend: *const BlendFunction,
            dw_flags: u32,
        ) -> i32;
        fn PeekMessageW(
            lp_msg: *mut Msg,
            hwnd: Hwnd,
            w_msg_filter_min: u32,
            w_msg_filter_max: u32,
            w_remove_msg: u32,
        ) -> i32;
        fn TranslateMessage(lp_msg: *const Msg) -> i32;
        fn DispatchMessageW(lp_msg: *const Msg) -> isize;
        fn GetDC(hwnd: Hwnd) -> Hdc;
        fn ReleaseDC(hwnd: Hwnd, hdc: Hdc) -> i32;
        fn PrintWindow(hwnd: Hwnd, hdc_blt: Hdc, n_flags: u32) -> i32;
    }

    #[link(name = "gdi32")]
    extern "system" {
        fn CreateCompatibleDC(hdc: Hdc) -> Hdc;
        fn DeleteDC(hdc: Hdc) -> i32;
        fn CreateDIBSection(
            hdc: Hdc,
            pbmi: *const BitmapInfo,
            usage: u32,
            ppv_bits: *mut *mut c_void,
            h_section: Handle,
            offset: u32,
        ) -> Hbitmap;
        fn SelectObject(hdc: Hdc, h: Hgdiobj) -> Hgdiobj;
        fn DeleteObject(ho: Hgdiobj) -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleW(lp_module_name: *const u16) -> Hinstance;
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

    unsafe extern "system" fn wnd_proc(
        hwnd: Hwnd,
        msg: u32,
        w_param: usize,
        l_param: isize,
    ) -> isize {
        DefWindowProcW(hwnd, msg, w_param, l_param)
    }

    fn utf16_z(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn pump_messages() {
        unsafe {
            let mut msg: Msg = std::mem::zeroed();
            while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }

    fn foreground_target_info() -> Option<(Hwnd, String, Rect)> {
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
            let ok = QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut size);
            CloseHandle(handle);
            if ok == 0 || size == 0 {
                return None;
            }
            let exe_path = String::from_utf16_lossy(&buf[..size as usize]);
            let mut rect = Rect::default();
            let hr = DwmGetWindowAttribute(
                hwnd,
                DWMWA_EXTENDED_FRAME_BOUNDS,
                (&mut rect as *mut Rect).cast::<c_void>(),
                size_of::<Rect>() as u32,
            );
            if hr != 0 && GetWindowRect(hwnd, &mut rect) == 0 {
                return None;
            }
            Some((hwnd, exe_path, rect))
        }
    }

    fn has_non_empty_pixels(bgra: &[u8]) -> bool {
        let px_count = bgra.len() / 4;
        if px_count == 0 {
            return false;
        }
        let step = (px_count / 256).max(1);
        let mut idx = 0usize;
        while idx < px_count {
            let off = idx * 4;
            if bgra[off] != 0 || bgra[off + 1] != 0 || bgra[off + 2] != 0 || bgra[off + 3] != 0 {
                return true;
            }
            idx += step;
        }
        false
    }

    struct DibBuffer {
        hdc: Hdc,
        hbmp: Hbitmap,
        old_obj: Hgdiobj,
        bits: *mut u8,
        w: i32,
        h: i32,
    }

    impl DibBuffer {
        fn new(screen_dc: Hdc, w: i32, h: i32) -> Option<Self> {
            unsafe {
                let hdc = CreateCompatibleDC(screen_dc);
                if hdc.is_null() {
                    return None;
                }
                let bmi = BitmapInfo {
                    bmi_header: BitmapInfoHeader {
                        bi_size: size_of::<BitmapInfoHeader>() as u32,
                        bi_width: w,
                        bi_height: -h, // top-down DIB
                        bi_planes: 1,
                        bi_bit_count: 32,
                        bi_compression: BI_RGB,
                        bi_size_image: 0,
                        bi_x_pels_per_meter: 0,
                        bi_y_pels_per_meter: 0,
                        bi_clr_used: 0,
                        bi_clr_important: 0,
                    },
                    bmi_colors: [0],
                };
                let mut ppv_bits: *mut c_void = null_mut();
                let hbmp = CreateDIBSection(
                    hdc,
                    &bmi,
                    DIB_RGB_COLORS,
                    &mut ppv_bits,
                    null_mut(),
                    0,
                );
                if hbmp.is_null() || ppv_bits.is_null() {
                    DeleteDC(hdc);
                    return None;
                }
                let old_obj = SelectObject(hdc, hbmp);
                Some(Self {
                    hdc,
                    hbmp,
                    old_obj,
                    bits: ppv_bits.cast::<u8>(),
                    w,
                    h,
                })
            }
        }

        fn pixels_mut(&mut self) -> &mut [u8] {
            let len = (self.w as usize) * (self.h as usize) * 4;
            unsafe { std::slice::from_raw_parts_mut(self.bits, len) }
        }
    }

    impl Drop for DibBuffer {
        fn drop(&mut self) {
            unsafe {
                if !self.hdc.is_null() {
                    if !self.old_obj.is_null() {
                        SelectObject(self.hdc, self.old_obj);
                    }
                    if !self.hbmp.is_null() {
                        DeleteObject(self.hbmp);
                    }
                    DeleteDC(self.hdc);
                }
            }
        }
    }

    pub fn run_loop(store: ColorRemapStore) {
        let class_name = utf16_z("FormaDeckColorRemapWnd");
        let title = utf16_z("FormaDeck Color Remap");

        let overlay_hwnd = unsafe {
            let h_inst = GetModuleHandleW(null());
            let wc = WndClassW {
                style: 0,
                lpfn_wnd_proc: Some(wnd_proc),
                cb_cls_extra: 0,
                cb_wnd_extra: 0,
                h_instance: h_inst,
                h_icon: null_mut(),
                h_cursor: null_mut(),
                hbr_background: null_mut(),
                lpsz_menu_name: null(),
                lpsz_class_name: class_name.as_ptr(),
            };
            RegisterClassW(&wc);
            let ex_style = WS_EX_LAYERED
                | WS_EX_TRANSPARENT
                | WS_EX_TOPMOST
                | WS_EX_TOOLWINDOW
                | WS_EX_NOACTIVATE;
            CreateWindowExW(
                ex_style,
                class_name.as_ptr(),
                title.as_ptr(),
                WS_POPUP,
                0,
                0,
                16,
                16,
                null_mut(),
                null_mut(),
                h_inst,
                null_mut(),
            )
        };
        if overlay_hwnd.is_null() {
            return;
        }

        let mut visible = false;
        let mut dib: Option<DibBuffer> = None;

        loop {
            pump_messages();
            let state = store.get();
            if !state.enabled || state.strength <= 0.001 || state.target_apps.is_empty() {
                if visible {
                    unsafe {
                        ShowWindow(overlay_hwnd, SW_HIDE);
                    }
                    visible = false;
                }
                store.set_active_app(None);
                std::thread::sleep(Duration::from_millis(150));
                continue;
            }

            let Some((target_hwnd, exe_path, rect)) = foreground_target_info() else {
                if visible {
                    unsafe {
                        ShowWindow(overlay_hwnd, SW_HIDE);
                    }
                    visible = false;
                }
                store.set_active_app(None);
                std::thread::sleep(Duration::from_millis(55));
                continue;
            };

            let w = rect.right - rect.left;
            let h = rect.bottom - rect.top;
            let matched = if w > 120 && h > 120 {
                crate::window_skin::matches_target_app(&exe_path, &state.target_apps)
            } else {
                None
            };

            let Some(app_name) = matched else {
                if visible {
                    unsafe {
                        ShowWindow(overlay_hwnd, SW_HIDE);
                    }
                    visible = false;
                }
                store.set_active_app(None);
                std::thread::sleep(Duration::from_millis(55));
                continue;
            };

            let screen_dc = unsafe { GetDC(null_mut()) };
            if screen_dc.is_null() {
                std::thread::sleep(Duration::from_millis(55));
                continue;
            }

            let needs_realloc = match dib.as_ref() {
                Some(buf) => buf.w != w || buf.h != h,
                None => true,
            };
            if needs_realloc {
                dib = DibBuffer::new(screen_dc, w, h);
            }

            if let Some(buf) = dib.as_mut() {
                let printed = unsafe { PrintWindow(target_hwnd, buf.hdc, PW_RENDERFULLCONTENT) };
                if printed != 0 {
                    let pixels = buf.pixels_mut();
                    if has_non_empty_pixels(pixels) {
                        let palette = RemapPalette::from_state(&state);
                        remap_bgra_frame_in_place(pixels, &palette, state.strength as f32);

                        let dst = Point {
                            x: rect.left,
                            y: rect.top,
                        };
                        let sz = Size { cx: w, cy: h };
                        let src = Point { x: 0, y: 0 };
                        let blend = BlendFunction {
                            blend_op: AC_SRC_OVER,
                            blend_flags: 0,
                            source_constant_alpha: 255,
                            alpha_format: AC_SRC_ALPHA,
                        };
                        unsafe {
                            UpdateLayeredWindow(
                                overlay_hwnd,
                                screen_dc,
                                &dst,
                                &sz,
                                buf.hdc,
                                &src,
                                0,
                                &blend,
                                ULW_ALPHA,
                            );
                            if !visible {
                                SetWindowPos(
                                    overlay_hwnd,
                                    HWND_TOPMOST as Hwnd,
                                    rect.left,
                                    rect.top,
                                    w,
                                    h,
                                    SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
                                );
                                visible = true;
                            }
                        }
                        store.set_active_app(Some(app_name));
                    }
                }
            }

            unsafe {
                ReleaseDC(null_mut(), screen_dc);
            }
            std::thread::sleep(Duration::from_millis(55));
        }
    }
}

/// Spawn the background Win32 per-pixel color-remap compositor thread.
pub fn spawn_color_remap_compositor(store: ColorRemapStore) {
    #[cfg(windows)]
    {
        std::thread::Builder::new()
            .name("formadeck-color-remap".to_string())
            .spawn(move || win32_compositor::run_loop(store))
            .ok();
    }
    #[cfg(not(windows))]
    {
        let _ = store;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remap_dark_theme_transforms_neutrals_and_blue_accents() {
        let palette = RemapPalette {
            bg: [18, 22, 16],
            surface: [30, 38, 28],
            fg: [232, 240, 226],
            muted: [132, 148, 126],
            accent: [120, 200, 110],
            is_light: false,
        };
        // 4 pixels (BGRA): dark gray bg, mid gray panel, white text, bright blue accent button.
        let mut frame = vec![
            24, 24, 24, 255,   // dark neutral
            70, 70, 70, 255,   // surface neutral
            245, 245, 245, 255, // white text
            235, 110, 45, 255,  // blue accent (B=235, G=110, R=45)
        ];
        remap_bgra_frame_in_place(&mut frame, &palette, 1.0);

        // All pixels remain 100% opaque.
        for px in frame.as_chunks::<4>().0 {
            assert_eq!(px[3], 255);
        }
        // Dark neutral moved close to green-tinted dark bg (G >= R and G >= B).
        assert!(frame[1] >= frame[2] && frame[1] >= frame[0]);
        // White text stays bright and picks up warm sage fg tint.
        assert!(frame[9] > 180 && frame[10] > 180 && frame[8] > 180);
        // Blue accent button shifted into green accent hue (G > B and G > R).
        assert!(frame[13] > frame[12] && frame[13] > frame[14]);
    }

    #[test]
    fn remap_light_theme_inverts_dark_canvas_cleanly() {
        let palette = RemapPalette {
            bg: [251, 247, 239],
            surface: [236, 230, 216],
            fg: [30, 33, 29],
            muted: [110, 116, 106],
            accent: [78, 124, 89],
            is_light: true,
        };
        // Predominantly dark canvas (3 dark bg pixels + 1 bright text pixel) so avg_y < 110.
        let mut frame = vec![
            18, 18, 18, 255,
            22, 22, 22, 255,
            25, 25, 25, 255,
            240, 240, 240, 255,
        ];
        remap_bgra_frame_in_place(&mut frame, &palette, 1.0);

        // Dark background inverted to bright warm paper bg.
        assert!(frame[2] > 220 && frame[1] > 220 && frame[0] > 210);
        assert_eq!(frame[3], 255);
        // Bright text inverted to dark ink fg.
        assert!(frame[14] < 70 && frame[13] < 70 && frame[12] < 70);
        assert_eq!(frame[15], 255);
    }
}
