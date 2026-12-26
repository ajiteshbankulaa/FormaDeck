//! Live Electron / Chromium CSS variable injector over local loopback CDP.
//!
//! Zero binary patching, zero `app.asar` tampering, completely upgrade-proof:
//! FormaDeck discovers installed Electron desktop apps (Freebuff Desktop,
//! DeepAI Code, OpenCode Desktop, Claude Desktop, Codex Desktop, GitHub Desktop,
//! Postman, Obsidian), launches or attaches via `--remote-debugging-port` bound
//! strictly to `127.0.0.1`, and hot-swaps a semantic `<style id="formadeck-live-theme">`
//! stylesheet over the Chrome DevTools Protocol WebSocket in <50ms.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use uiflow_core::{AppearanceMode, ThemeManifest};

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone)]
#[allow(dead_code)]
struct ElectronAppSpec {
    id: &'static str,
    name: &'static str,
    port: u16,
    cdp_supported: bool,
    note: &'static str,
    windows_candidates: &'static [&'static str],
    macos_app: &'static str,
    linux_bins: &'static [&'static str],
}

const ELECTRON_APPS: &[ElectronAppSpec] = &[
    ElectronAppSpec {
        id: "electron.freebuff",
        name: "Freebuff Desktop",
        port: 19222,
        cdp_supported: false,
        note: "App blocks --remote-debugging-port via Electron fuses · syncs Light/Dark via Windows Appearance",
        windows_candidates: &[
            "%LOCALAPPDATA%/Programs/@codebufffreebuff-desktop/Freebuff.exe",
            "%LOCALAPPDATA%/Programs/Freebuff/Freebuff.exe",
        ],
        macos_app: "/Applications/Freebuff.app/Contents/MacOS/Freebuff",
        linux_bins: &["freebuff-desktop"],
    },
    ElectronAppSpec {
        id: "electron.deepai",
        name: "DeepAI Code",
        port: 19223,
        cdp_supported: false,
        note: "App blocks --remote-debugging-port via Electron fuses · syncs Light/Dark via Windows Appearance",
        windows_candidates: &[
            "%LOCALAPPDATA%/Programs/deepai-code-desktop/DeepAI Code.exe",
            "%LOCALAPPDATA%/Programs/DeepAI Code/DeepAI Code.exe",
        ],
        macos_app: "/Applications/DeepAI Code.app/Contents/MacOS/DeepAI Code",
        linux_bins: &["deepai-code"],
    },
    ElectronAppSpec {
        id: "electron.opencode",
        name: "OpenCode Desktop",
        port: 19224,
        cdp_supported: true,
        note: "Also reads native ~/.config/opencode/opencode.json + themes/",
        windows_candidates: &[
            "%LOCALAPPDATA%/Programs/ai.opencode.desktop/opencode-desktop.exe",
            "%LOCALAPPDATA%/Programs/OpenCode/OpenCode.exe",
            "%LOCALAPPDATA%/Programs/rune-opencode/OpenCode.exe",
            "%APPDATA%/rune-opencode.stable/OpenCode.exe",
        ],
        macos_app: "/Applications/OpenCode.app/Contents/MacOS/OpenCode",
        linux_bins: &["opencode-desktop"],
    },
    ElectronAppSpec {
        id: "electron.claude",
        name: "Claude Desktop",
        port: 19225,
        cdp_supported: true,
        note: "Injects semantic CSS variables without modifying app binaries",
        windows_candidates: &[
            "%LOCALAPPDATA%/AnthropicClaude/claude.exe",
            "%LOCALAPPDATA%/Programs/Claude/Claude.exe",
        ],
        macos_app: "/Applications/Claude.app/Contents/MacOS/Claude",
        linux_bins: &["claude-desktop"],
    },
    ElectronAppSpec {
        id: "electron.codex",
        name: "Codex Desktop",
        port: 19226,
        cdp_supported: true,
        note: "Injects semantic CSS variables · also syncs Windows Appearance & Codex CLI hooks",
        windows_candidates: &["%LOCALAPPDATA%/Programs/Codex/Codex.exe"],
        macos_app: "/Applications/Codex.app/Contents/MacOS/Codex",
        linux_bins: &["codex-desktop"],
    },
    ElectronAppSpec {
        id: "electron.github-desktop",
        name: "GitHub Desktop",
        port: 19227,
        cdp_supported: true,
        note: "Injects semantic CSS variables without modifying app binaries",
        windows_candidates: &["%LOCALAPPDATA%/GitHubDesktop/GitHubDesktop.exe"],
        macos_app: "/Applications/GitHub Desktop.app/Contents/MacOS/GitHub Desktop",
        linux_bins: &["github-desktop"],
    },
    ElectronAppSpec {
        id: "electron.postman",
        name: "Postman",
        port: 19228,
        cdp_supported: true,
        note: "Injects semantic CSS variables without modifying app binaries",
        windows_candidates: &["%LOCALAPPDATA%/Postman/Postman.exe"],
        macos_app: "/Applications/Postman.app/Contents/MacOS/Postman",
        linux_bins: &["postman"],
    },
    ElectronAppSpec {
        id: "electron.obsidian",
        name: "Obsidian",
        port: 19229,
        cdp_supported: true,
        note: "Also exports native CSS theme snippet (~/.uiflow/generated/obsidian-formadeck.css)",
        windows_candidates: &[
            "%LOCALAPPDATA%/Obsidian/Obsidian.exe",
            "%LOCALAPPDATA%/Programs/obsidian/Obsidian.exe",
        ],
        macos_app: "/Applications/Obsidian.app/Contents/MacOS/Obsidian",
        linux_bins: &["obsidian"],
    },
    ElectronAppSpec {
        id: "electron.docker",
        name: "Docker Desktop",
        port: 19230,
        cdp_supported: true,
        note: "Also syncs settings-store.json themeSource and BUILDKIT_COLORS",
        windows_candidates: &[
            "C:/Program Files/Docker/Docker/frontend/Docker Desktop.exe",
            "%LOCALAPPDATA%/Docker/Docker Desktop.exe",
        ],
        macos_app: "/Applications/Docker.app/Contents/MacOS/Docker Desktop",
        linux_bins: &["docker-desktop"],
    },
];

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ElectronAppInfo {
    pub id: String,
    pub name: String,
    pub port: u16,
    pub installed: bool,
    pub exe_path: String,
    pub cdp_connected: bool,
    pub cdp_supported: bool,
    pub note: String,
}

fn expand_env_path(template: &str) -> PathBuf {
    let mut out = template.to_string();
    for key in ["LOCALAPPDATA", "APPDATA", "USERPROFILE", "HOME"] {
        let token = format!("%{key}%");
        if out.contains(&token) {
            if let Some(val) = std::env::var_os(key).and_then(|v| v.to_str().map(str::to_string)) {
                out = out.replace(&token, &val);
            }
        }
    }
    PathBuf::from(out)
}

fn find_electron_exe(spec: &ElectronAppSpec) -> Option<PathBuf> {
    #[cfg(windows)]
    {
        for raw in spec.windows_candidates {
            let p = expand_env_path(raw);
            if p.is_file() {
                return Some(p);
            }
        }
        // Special lookup for Freebuff Electron exe and signed Codex Desktop MSIX.
        if spec.id == "electron.freebuff" {
            if let Some(local) = std::env::var_os("LOCALAPPDATA") {
                let dir = PathBuf::from(local).join("Programs").join("@codebufffreebuff-desktop");
                if let Ok(entries) = std::fs::read_dir(dir) {
                    for entry in entries.flatten() {
                        let p = entry.path();
                        if p.extension().and_then(|s| s.to_str()) == Some("exe")
                            && !p.file_name().unwrap_or_default().to_string_lossy().to_lowercase().contains("uninstall")
                        {
                            return Some(p);
                        }
                    }
                }
            }
        } else if spec.id == "electron.codex" {
            let alias = expand_env_path("%LOCALAPPDATA%/Microsoft/WindowsApps/Codex.exe");
            if alias.is_file() {
                return Some(alias);
            }
            let mut ps = Command::new("powershell");
            ps.args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "(Get-AppxPackage OpenAI.Codex -ErrorAction SilentlyContinue | Select-Object -First 1).InstallLocation",
            ]);
            {
                use std::os::windows::process::CommandExt;
                ps.creation_flags(CREATE_NO_WINDOW);
            }
            if let Ok(out) = ps.output() {
                let loc = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if !loc.is_empty() {
                    let base = PathBuf::from(loc);
                    for cand in [base.join("app").join("Codex.exe"), base.join("Codex.exe")] {
                        if cand.is_file() {
                            return Some(cand);
                        }
                    }
                }
            }
        }
    }
    #[cfg(target_os = "macos")]
    {
        let p = PathBuf::from(spec.macos_app);
        if p.is_file() {
            return Some(p);
        }
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        if let Some(path_var) = std::env::var_os("PATH") {
            for dir in std::env::split_paths(&path_var) {
                for bin in spec.linux_bins {
                    let cand = dir.join(bin);
                    if cand.is_file() {
                        return Some(cand);
                    }
                }
            }
        }
    }
    let _ = spec;
    None
}

fn hex6(raw: &str) -> String {
    let s = raw.trim().trim_start_matches('#');
    if s.len() >= 6 {
        format!("#{}", s[..6].to_lowercase())
    } else {
        "#7c8cff".to_string()
    }
}

/// Generate a semantic CSS custom-property theme stylesheet targeting Tailwind,
/// shadcn/Radix, and common Electron UI tokens.
pub fn render_electron_theme_css(theme: &ThemeManifest) -> String {
    let t = &theme.tokens;
    let scheme = if theme.appearance == AppearanceMode::Light {
        "light"
    } else {
        "dark"
    };
    let bg = hex6(&t.background);
    let surface = hex6(&t.surface);
    let elevated = hex6(&t.surface_elevated);
    let fg = hex6(&t.foreground);
    let muted = hex6(&t.muted_foreground);
    let border = hex6(&t.border);
    let accent = hex6(&t.accent);
    let accent_fg = hex6(&t.accent_foreground);
    let info = hex6(&t.info);
    let ok = hex6(&t.success);
    let warn = hex6(&t.warning);
    let danger = hex6(&t.danger);
    format!(
        r#"/* FormaDeck Live Theme: {name} */
:root, html, body {{
  color-scheme: {scheme} !important;
  --background: {bg} !important;
  --bg: {bg} !important;
  --bg-primary: {bg} !important;
  --color-background: {bg} !important;
  --surface: {surface} !important;
  --bg-secondary: {surface} !important;
  --color-surface: {surface} !important;
  --card: {surface} !important;
  --popover: {elevated} !important;
  --sidebar: {surface} !important;
  --sidebar-background: {surface} !important;
  --sidebar-foreground: {fg} !important;
  --foreground: {fg} !important;
  --text: {fg} !important;
  --text-primary: {fg} !important;
  --color-text: {fg} !important;
  --muted: {elevated} !important;
  --muted-foreground: {muted} !important;
  --text-secondary: {muted} !important;
  --border: {border} !important;
  --input: {border} !important;
  --color-border: {border} !important;
  --primary: {accent} !important;
  --primary-foreground: {accent_fg} !important;
  --accent: {accent} !important;
  --accent-foreground: {accent_fg} !important;
  --ring: {accent} !important;
  --color-accent: {accent} !important;
  --info: {info} !important;
  --success: {ok} !important;
  --warning: {warn} !important;
  --destructive: {danger} !important;
}}
body {{
  background-color: {bg} !important;
  color: {fg} !important;
}}
::-webkit-scrollbar {{ width: 8px; height: 8px; }}
::-webkit-scrollbar-thumb {{ background: {border}; border-radius: 99px; }}
::-webkit-scrollbar-track {{ background: transparent; }}
"#,
        name = theme.name,
    )
}

// ---------------------------------------------------------------------------
// Minimal pure-Rust SHA-1 + Base64 + RFC-6455 loopback WebSocket CDP client
// ---------------------------------------------------------------------------

fn sha1_digest(data: &[u8]) -> [u8; 20] {
    let mut h0: u32 = 0x67452301;
    let mut h1: u32 = 0xEFCDAB89;
    let mut h2: u32 = 0x98BADCFE;
    let mut h3: u32 = 0x10325476;
    let mut h4: u32 = 0xC3D2E1F0;

    let bit_len = (data.len() as u64) * 8;
    let mut msg = data.to_vec();
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in msg.chunks(64) {
        let mut w = [0u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let (mut a, mut b, mut c, mut d, mut e) = (h0, h1, h2, h3, h4);
        for (i, &wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5A827999),
                20..=39 => (b ^ c ^ d, 0x6ED9EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDC),
                _ => (b ^ c ^ d, 0xCA62C1D6),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }
        h0 = h0.wrapping_add(a);
        h1 = h1.wrapping_add(b);
        h2 = h2.wrapping_add(c);
        h3 = h3.wrapping_add(d);
        h4 = h4.wrapping_add(e);
    }

    let mut out = [0u8; 20];
    for (i, word) in [h0, h1, h2, h3, h4].iter().enumerate() {
        out[i * 4..(i + 1) * 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as usize;
        let b1 = if chunk.len() > 1 { chunk[1] as usize } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as usize } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[(n >> 18) & 63] as char);
        out.push(TABLE[(n >> 12) & 63] as char);
        out.push(if chunk.len() > 1 { TABLE[(n >> 6) & 63] as char } else { '=' });
        out.push(if chunk.len() > 2 { TABLE[n & 63] as char } else { '=' });
    }
    out
}

fn cdp_http_get_targets(port: u16) -> Option<Vec<Value>> {
    let addr: SocketAddr = format!("127.0.0.1:{port}").parse().ok()?;
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_millis(350)).ok()?;
    let _ = stream.set_read_timeout(Some(Duration::from_millis(450)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(350)));
    let req = format!(
        "GET /json/list HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"
    );
    stream.write_all(req.as_bytes()).ok()?;
    let mut buf = Vec::new();
    let _ = stream.read_to_end(&mut buf);
    let raw = String::from_utf8_lossy(&buf);
    let body = raw.split("\r\n\r\n").nth(1)?;
    let parsed: Value = serde_json::from_str(body.trim()).ok()?;
    parsed.as_array().cloned()
}

fn send_ws_text_frame(stream: &mut TcpStream, payload: &[u8]) -> Result<(), String> {
    let mask = [0x37u8, 0xFA, 0x21, 0x3D];
    let mut frame = Vec::with_capacity(payload.len() + 14);
    frame.push(0x81); // FIN + text frame
    let len = payload.len();
    if len <= 125 {
        frame.push(0x80 | (len as u8));
    } else if len <= 65535 {
        frame.push(0x80 | 126);
        frame.extend_from_slice(&(len as u16).to_be_bytes());
    } else {
        frame.push(0x80 | 127);
        frame.extend_from_slice(&(len as u64).to_be_bytes());
    }
    frame.extend_from_slice(&mask);
    for (i, &b) in payload.iter().enumerate() {
        frame.push(b ^ mask[i % 4]);
    }
    stream
        .write_all(&frame)
        .map_err(|e| format!("Failed writing CDP WS frame: {e}"))
}

fn ws_cdp_send_commands(ws_url: &str, commands: &[Value]) -> Result<(), String> {
    let rest = ws_url
        .strip_prefix("ws://")
        .ok_or_else(|| "Unsupported CDP WebSocket scheme".to_string())?;
    let (host_port, path_part) = rest.split_once('/').unwrap_or((rest, ""));
    if !host_port.starts_with("127.0.0.1:") {
        return Err("Refusing non-loopback CDP WebSocket target".to_string());
    }
    let addr: SocketAddr = host_port
        .parse()
        .map_err(|e| format!("Invalid CDP address: {e}"))?;
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_millis(500))
        .map_err(|e| format!("CDP connect failed: {e}"))?;
    let _ = stream.set_read_timeout(Some(Duration::from_millis(600)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));

    let ws_key = base64_encode(b"formadeck-cdp-01");
    let expected_accept = base64_encode(&sha1_digest(
        format!("{ws_key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11").as_bytes(),
    ));
    let handshake = format!(
        "GET /{path_part} HTTP/1.1\r\nHost: {host_port}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {ws_key}\r\nSec-WebSocket-Version: 13\r\n\r\n"
    );
    stream
        .write_all(handshake.as_bytes())
        .map_err(|e| format!("CDP handshake write failed: {e}"))?;

    let mut hdr_buf = [0u8; 2048];
    let n = stream
        .read(&mut hdr_buf)
        .map_err(|e| format!("CDP handshake read failed: {e}"))?;
    let hdr = String::from_utf8_lossy(&hdr_buf[..n]);
    if !hdr.contains("101") || !hdr.to_lowercase().contains(&expected_accept.to_lowercase()) {
        return Err("CDP WebSocket upgrade rejected".to_string());
    }

    for cmd in commands {
        let bytes = serde_json::to_vec(cmd).map_err(|e| e.to_string())?;
        send_ws_text_frame(&mut stream, &bytes)?;
    }
    let _ = stream.flush();
    // Brief read so server processes commands before socket drops.
    let mut drain = [0u8; 512];
    let _ = stream.read(&mut drain);
    Ok(())
}

fn build_inject_script(css: &str) -> String {
    let css_json = serde_json::to_string(css).unwrap_or_else(|_| "\"\"".into());
    format!(
        "(() => {{ let s = document.getElementById('formadeck-live-theme'); if (!s) {{ s = document.createElement('style'); s.id = 'formadeck-live-theme'; (document.head || document.documentElement).appendChild(s); }} s.textContent = {css_json}; }})()"
    )
}

/// Inject `theme` CSS into every page target on a local CDP port.
pub fn inject_cdp_port(port: u16, theme: &ThemeManifest) -> Result<usize, String> {
    let targets = cdp_http_get_targets(port)
        .ok_or_else(|| format!("No CDP listener on 127.0.0.1:{port}"))?;
    let script = build_inject_script(&render_electron_theme_css(theme));
    let mut injected = 0usize;
    for target in targets {
        if target.get("type").and_then(Value::as_str) != Some("page") {
            continue;
        }
        let Some(ws_url) = target.get("webSocketDebuggerUrl").and_then(Value::as_str) else {
            continue;
        };
        let cmds = [
            json!({
                "id": 1,
                "method": "Runtime.evaluate",
                "params": { "expression": script }
            }),
            json!({
                "id": 2,
                "method": "Page.addScriptToEvaluateOnNewDocument",
                "params": { "source": script }
            }),
        ];
        if ws_cdp_send_commands(ws_url, &cmds).is_ok() {
            injected += 1;
        }
    }
    Ok(injected)
}

/// Remove FormaDeck's live stylesheet from a CDP-connected app.
pub fn reset_cdp_port(port: u16) -> Result<usize, String> {
    let Some(targets) = cdp_http_get_targets(port) else {
        return Ok(0);
    };
    let expr = "document.getElementById('formadeck-live-theme')?.remove()";
    let mut count = 0usize;
    for target in targets {
        if let Some(ws_url) = target.get("webSocketDebuggerUrl").and_then(Value::as_str) {
            let cmds = [json!({
                "id": 1,
                "method": "Runtime.evaluate",
                "params": { "expression": expr }
            })];
            if ws_cdp_send_commands(ws_url, &cmds).is_ok() {
                count += 1;
            }
        }
    }
    Ok(count)
}

/// Discover all supported Electron desktop apps and whether their local CDP port is live.
pub fn detect_electron_apps() -> Vec<ElectronAppInfo> {
    ELECTRON_APPS
        .iter()
        .map(|spec| {
            let exe = find_electron_exe(spec);
            let connected = cdp_http_get_targets(spec.port).is_some();
            ElectronAppInfo {
                id: spec.id.to_string(),
                name: spec.name.to_string(),
                port: spec.port,
                installed: exe.is_some(),
                exe_path: exe.map(|p| p.display().to_string()).unwrap_or_default(),
                cdp_connected: connected,
                cdp_supported: spec.cdp_supported,
                note: spec.note.to_string(),
            }
        })
        .collect()
}

/// Hot-swap the active theme into every currently CDP-connected Electron app.
pub fn inject_all_connected(theme: &ThemeManifest) -> Vec<String> {
    let mut updated = Vec::new();
    for spec in ELECTRON_APPS {
        if let Ok(n) = inject_cdp_port(spec.port, theme) {
            if n > 0 {
                updated.push(format!("CDP:{} ({n} page)", spec.name));
            }
        }
    }
    updated
}

/// Launch an installed Electron app with loopback CDP enabled and inject `theme`.
pub fn launch_electron_app_themed(app_id: &str, theme: &ThemeManifest) -> Result<String, String> {
    let spec = ELECTRON_APPS
        .iter()
        .find(|s| s.id == app_id)
        .ok_or_else(|| format!("Unknown Electron app '{app_id}'"))?;

    if !spec.cdp_supported {
        return Err(format!("{}: {}", spec.name, spec.note));
    }

    // If already connected over CDP, just hot-inject immediately.
    if let Ok(n) = inject_cdp_port(spec.port, theme) {
        if n > 0 {
            return Ok(format!("{} already connected — themed live ({n} page).", spec.name));
        }
    }

    let exe = find_electron_exe(spec)
        .ok_or_else(|| format!("{} executable not found on this machine.", spec.name))?;

    // Electron enforces a single-instance lock: if a non-CDP instance is already
    // running, it ignores `--remote-debugging-port` and exits. Cleanly restart it
    // once so live CSS hot-swap works immediately.
    if let Some(exe_name) = exe.file_name().and_then(|s| s.to_str()) {
        #[cfg(windows)]
        {
            let mut kill_cmd = Command::new("taskkill");
            kill_cmd.args(["/IM", exe_name, "/T", "/F"]);
            use std::os::windows::process::CommandExt;
            kill_cmd.creation_flags(CREATE_NO_WINDOW);
            if let Ok(out) = kill_cmd.output() {
                if out.status.success() {
                    std::thread::sleep(Duration::from_millis(650));
                }
            }
        }
        #[cfg(not(windows))]
        {
            if let Ok(out) = Command::new("pkill").args(["-x", exe_name]).output() {
                if out.status.success() {
                    std::thread::sleep(Duration::from_millis(650));
                }
            }
        }
    }

    let mut cmd = Command::new(&exe);
    cmd.arg(format!("--remote-debugging-port={}", spec.port))
        .arg("--remote-debugging-address=127.0.0.1")
        .arg("--remote-allow-origins=*");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd.spawn()
        .map_err(|e| format!("Failed launching {}: {e}", spec.name))?;

    // Wait briefly for CDP to come up, then inject immediately.
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(8) {
        if let Ok(n) = inject_cdp_port(spec.port, theme) {
            if n > 0 {
                return Ok(format!("Relaunched {} and injected live theme ({n} page).", spec.name));
            }
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    Ok(format!(
        "Relaunched {} on CDP port {}. Click Re-inject or Apply once its window loads.",
        spec.name, spec.port
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    fn sample_theme() -> ThemeManifest {
        let bundled = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../packs");
        uiflow_assets::StarterPack::load_dir(&bundled.join("cyberdeck-kuro"))
            .expect("load pack")
            .theme
    }

    #[test]
    fn electron_cdp_css_and_websocket_loopback_injection() {
        let theme = sample_theme();
        let css = render_electron_theme_css(&theme);
        assert!(css.contains("--background:"));
        assert!(css.contains("--accent:"));
        assert!(css.contains("color-scheme: dark"));

        // Spawn a real loopback mock CDP server implementing /json/list + WS upgrade.
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind ephemeral port");
        let port = listener.local_addr().unwrap().port();
        let received = Arc::new(Mutex::new(Vec::<String>::new()));
        let rec_clone = Arc::clone(&received);

        let handle = std::thread::spawn(move || {
            // Connection 1: GET /json/list
            let (mut s1, _) = listener.accept().unwrap();
            let mut buf = [0u8; 1024];
            let _ = s1.read(&mut buf);
            let body = format!(
                "[{{\"type\":\"page\",\"webSocketDebuggerUrl\":\"ws://127.0.0.1:{port}/devtools/page/1\"}}]"
            );
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            s1.write_all(resp.as_bytes()).unwrap();
            drop(s1);

            // Connection 2: WebSocket handshake + masked client frame(s)
            let (mut s2, _) = listener.accept().unwrap();
            let mut req_buf = [0u8; 2048];
            let n = s2.read(&mut req_buf).unwrap();
            let req = String::from_utf8_lossy(&req_buf[..n]);
            let key_line = req
                .lines()
                .find(|l| l.to_lowercase().starts_with("sec-websocket-key:"))
                .unwrap();
            let key = key_line.split_once(':').unwrap().1.trim();
            let accept = base64_encode(&sha1_digest(
                format!("{key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11").as_bytes(),
            ));
            let upgrade = format!(
                "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n"
            );
            s2.write_all(upgrade.as_bytes()).unwrap();
            let _ = s2.set_read_timeout(Some(Duration::from_millis(500)));
            let mut ws_data = Vec::new();
            let _ = s2.read_to_end(&mut ws_data);
            if ws_data.len() >= 6 {
                let mut idx = 0usize;
                while idx + 2 <= ws_data.len() {
                    let b1 = ws_data[idx + 1];
                    let masked = (b1 & 0x80) != 0;
                    let mut len = (b1 & 0x7F) as usize;
                    idx += 2;
                    if len == 126 && idx + 2 <= ws_data.len() {
                        len = u16::from_be_bytes([ws_data[idx], ws_data[idx + 1]]) as usize;
                        idx += 2;
                    } else if len == 127 && idx + 8 <= ws_data.len() {
                        len = u64::from_be_bytes(ws_data[idx..idx + 8].try_into().unwrap()) as usize;
                        idx += 8;
                    }
                    let mask = if masked && idx + 4 <= ws_data.len() {
                        let m = [ws_data[idx], ws_data[idx + 1], ws_data[idx + 2], ws_data[idx + 3]];
                        idx += 4;
                        m
                    } else {
                        [0; 4]
                    };
                    if idx + len > ws_data.len() {
                        break;
                    }
                    let decoded: Vec<u8> = ws_data[idx..idx + len]
                        .iter()
                        .enumerate()
                        .map(|(i, &b)| b ^ mask[i % 4])
                        .collect();
                    idx += len;
                    rec_clone.lock().unwrap().push(String::from_utf8_lossy(&decoded).into_owned());
                }
            }
        });

        let count = inject_cdp_port(port, &theme).expect("inject loopback cdp");
        assert_eq!(count, 1);
        handle.join().unwrap();

        let frames = received.lock().unwrap();
        assert!(!frames.is_empty());
        assert!(frames[0].contains("Runtime.evaluate"));
        assert!(frames[0].contains("formadeck-live-theme"));
    }

    #[test]
    fn electron_app_catalog_has_unique_ports_and_opencode_docker() {
        let mut ports = std::collections::HashSet::new();
        for spec in ELECTRON_APPS {
            assert!(
                ports.insert(spec.port),
                "Duplicate CDP port {} for {}",
                spec.port,
                spec.id
            );
        }
        let opencode = ELECTRON_APPS
            .iter()
            .find(|s| s.id == "electron.opencode")
            .expect("opencode entry");
        assert!(opencode
            .windows_candidates
            .iter()
            .any(|p| p.contains("ai.opencode.desktop/opencode-desktop.exe")));
        assert!(ELECTRON_APPS.iter().any(|s| s.id == "electron.docker"));
        assert!(!ELECTRON_APPS.iter().find(|s| s.id == "electron.freebuff").unwrap().cdp_supported);
        assert!(!ELECTRON_APPS.iter().find(|s| s.id == "electron.deepai").unwrap().cdp_supported);
    }
}
