//! Golden and behavioural tests for the coding-agent adapters (Agent C).
//!
//! The golden fixtures prove that existing Claude Code, Codex CLI, and Gemini
//! CLI user hooks are never wiped, reordered, or duplicated on repeated apply.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::{json, Value};
use toml_edit::DocumentMut;
use uiflow_adapters::agents::{
    hook_command, register, ClaudeCodeAdapter, CodexAdapter, FreebuffAdapter, GeminiAdapter,
    OpenCodeAdapter, EVENT_ENDPOINT, TOKEN_PATH_TILDE,
};
use uiflow_core::{testing, TargetAdapter, TargetKind, ThemeManifest};

const CLAUDE_FIXTURE: &str = include_str!("../src/agents/fixtures/claude_settings.jsonc");
const CODEX_FIXTURE: &str = include_str!("../src/agents/fixtures/codex_config.toml");
const GEMINI_FIXTURE: &str = include_str!("../src/agents/fixtures/gemini_settings.jsonc");

struct TempHome {
    path: PathBuf,
}

impl TempHome {
    fn new(tag: &str) -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "uiflow-agents-{tag}-{}-{unique}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("create temp home");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }

    fn join(&self, rel: &str) -> PathBuf {
        self.path.join(rel)
    }

    fn write(&self, rel: &str, content: &str) -> PathBuf {
        let path = self.join(rel);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create parent dir");
        }
        fs::write(&path, content).expect("write fixture file");
        path
    }
}

impl Drop for TempHome {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn theme() -> ThemeManifest {
    testing::sample_theme()
}

fn assert_golden(name: &str, actual: &str) {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("src")
        .join("agents")
        .join("fixtures")
        .join(name);
    if std::env::var("UIFLOW_UPDATE_GOLDENS").ok().as_deref() == Some("1") {
        fs::write(&path, actual).expect("write golden fixture");
        return;
    }
    let expected = fs::read_to_string(&path)
        .unwrap_or_else(|err| panic!("missing golden {}: {err}", path.display()));
    assert_eq!(actual, expected, "golden mismatch for {name}");
}

fn jsonc_to_serde(value: jsonc_parser::JsonValue<'_>) -> Value {
    match value {
        jsonc_parser::JsonValue::String(text) => Value::String(text.into_owned()),
        jsonc_parser::JsonValue::Number(raw) => raw
            .parse::<serde_json::Number>()
            .map_or(Value::Null, Value::Number),
        jsonc_parser::JsonValue::Boolean(flag) => Value::Bool(flag),
        jsonc_parser::JsonValue::Null => Value::Null,
        jsonc_parser::JsonValue::Array(items) => {
            Value::Array(items.into_iter().map(jsonc_to_serde).collect())
        }
        jsonc_parser::JsonValue::Object(object) => Value::Object(
            object
                .into_iter()
                .map(|(key, item)| (key, jsonc_to_serde(item)))
                .collect(),
        ),
    }
}

fn parse_jsonc(text: &str) -> Value {
    let parsed = jsonc_parser::parse_to_value(text, &Default::default())
        .expect("valid JSONC")
        .expect("non-empty JSONC document");
    jsonc_to_serde(parsed)
}

fn hook_commands(json: &Value) -> Vec<String> {
    let mut commands = Vec::new();
    let Some(events) = json.get("hooks").and_then(Value::as_object) else {
        return commands;
    };
    for groups in events.values() {
        let Some(groups) = groups.as_array() else {
            continue;
        };
        for group in groups {
            let Some(handlers) = group.get("hooks").and_then(Value::as_array) else {
                continue;
            };
            for handler in handlers {
                if let Some(command) = handler.get("command").and_then(Value::as_str) {
                    commands.push(command.to_string());
                }
            }
        }
    }
    commands
}

fn managed_count(json: &Value, event: &str, source: &str) -> usize {
    let Some(groups) = json
        .get("hooks")
        .and_then(|hooks| hooks.get(event))
        .and_then(Value::as_array)
    else {
        return 0;
    };
    groups
        .iter()
        .filter_map(|group| group.get("hooks").and_then(Value::as_array))
        .flatten()
        .filter(|handler| {
            handler
                .get("command")
                .and_then(Value::as_str)
                .is_some_and(|command| {
                    command.contains(EVENT_ENDPOINT)
                        && command.contains(&format!("X-FormaDeck-Source: {source}"))
                        && command.contains(&format!("X-FormaDeck-Hook: {event}\""))
                })
        })
        .count()
}

fn assert_managed_command_shape(command: &str, source: &str, event: &str) {
    assert!(command.contains(EVENT_ENDPOINT), "missing endpoint: {command}");
    assert!(
        command.contains(TOKEN_PATH_TILDE),
        "missing token path: {command}"
    );
    assert!(
        command.contains(&format!("X-FormaDeck-Source: {source}")),
        "missing source header: {command}"
    );
    assert!(
        command.contains(&format!("X-FormaDeck-Hook: {event}\"")),
        "missing hook header: {command}"
    );
}

fn codex_managed_count(doc: &DocumentMut, event: &str) -> usize {
    let Some(events) = doc.get("hooks").and_then(|item| item.as_table()) else {
        return 0;
    };
    let Some(groups) = events.get(event).and_then(|item| item.as_array_of_tables()) else {
        return 0;
    };
    let mut count = 0;
    for group in groups.iter() {
        let Some(handlers) = group.get("hooks").and_then(|item| item.as_array_of_tables()) else {
            continue;
        };
        for handler in handlers.iter() {
            if handler
                .get("command")
                .and_then(|item| item.as_str())
                .is_some_and(|command| {
                    command.contains(EVENT_ENDPOINT)
                        && command.contains("X-FormaDeck-Source: codex-cli")
                        && command.contains(&format!("X-FormaDeck-Hook: {event}\""))
                })
            {
                count += 1;
            }
        }
    }
    count
}

fn png_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 24 || &bytes[..8] != b"\x89PNG\r\n\x1a\n" || &bytes[12..16] != b"IHDR" {
        return None;
    }
    let width = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let height = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    Some((width, height))
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in bytes {
        crc ^= byte as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                0xEDB8_8320 ^ (crc >> 1)
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

fn adler32(bytes: &[u8]) -> u32 {
    const MODULUS: u32 = 65_521;
    let mut a = 1u32;
    let mut b = 0u32;
    for &byte in bytes {
        a = (a + byte as u32) % MODULUS;
        b = (b + a) % MODULUS;
    }
    (b << 16) | a
}

/// Validate PNG chunk CRCs, chunk order, and the stored-block zlib stream.
/// Returns `(dimensions, decoded raw byte length)`.
fn decode_png_strict(bytes: &[u8]) -> ((u32, u32), usize) {
    assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n", "PNG signature");
    let mut offset = 8usize;
    let mut kinds: Vec<String> = Vec::new();
    let mut dims = None;
    let mut idat: Vec<u8> = Vec::new();
    while offset < bytes.len() {
        let len = u32::from_be_bytes(bytes[offset..offset + 4].try_into().expect("len")) as usize;
        let kind = &bytes[offset + 4..offset + 8];
        let data = &bytes[offset + 8..offset + 8 + len];
        let expected_crc = u32::from_be_bytes(
            bytes[offset + 8 + len..offset + 12 + len]
                .try_into()
                .expect("crc bytes"),
        );
        let mut crc_input = Vec::with_capacity(4 + len);
        crc_input.extend_from_slice(kind);
        crc_input.extend_from_slice(data);
        assert_eq!(
            crc32(&crc_input),
            expected_crc,
            "chunk CRC for {}",
            String::from_utf8_lossy(kind)
        );
        let kind_name = String::from_utf8_lossy(kind).into_owned();
        if kind == b"IHDR" {
            dims = Some((
                u32::from_be_bytes(data[0..4].try_into().expect("width")),
                u32::from_be_bytes(data[4..8].try_into().expect("height")),
            ));
            assert_eq!(data[8], 4, "bit depth");
            assert_eq!(data[9], 3, "indexed color type");
        }
        if kind == b"IDAT" {
            idat.extend_from_slice(data);
        }
        kinds.push(kind_name);
        offset += 12 + len;
        if kind == b"IEND" {
            break;
        }
    }
    assert_eq!(offset, bytes.len(), "trailing bytes after IEND");
    assert_eq!(kinds.first().map(String::as_str), Some("IHDR"));
    assert_eq!(kinds.last().map(String::as_str), Some("IEND"));
    assert!(kinds.iter().any(|kind| kind == "PLTE"));
    assert!(kinds.iter().any(|kind| kind == "tRNS"));

    assert_eq!(&idat[..2], &[0x78, 0x01], "zlib header");
    let mut pos = 2usize;
    let mut raw: Vec<u8> = Vec::new();
    loop {
        let header = idat[pos];
        pos += 1;
        assert_eq!(header & 0x06, 0, "stored deflate blocks only");
        let len = u16::from_le_bytes([idat[pos], idat[pos + 1]]) as usize;
        pos += 2;
        let nlen = u16::from_le_bytes([idat[pos], idat[pos + 1]]);
        pos += 2;
        assert_eq!(!(len as u16), nlen, "NLEN check");
        raw.extend_from_slice(&idat[pos..pos + len]);
        pos += len;
        if header & 1 == 1 {
            break;
        }
    }
    let expected_adler = u32::from_be_bytes(idat[pos..pos + 4].try_into().expect("adler"));
    pos += 4;
    assert_eq!(pos, idat.len(), "no extra bytes after adler32");
    assert_eq!(adler32(&raw), expected_adler, "adler32 checksum");
    (
        dims.expect("IHDR present"),
        raw.len(),
    )
}

const CLAUDE_EVENTS: &[&str] = &[
    "UserPromptSubmit",
    "PreToolUse",
    "PermissionRequest",
    "PostToolUse",
    "Stop",
];
const CODEX_EVENTS: &[&str] = &[
    "UserPromptSubmit",
    "PreToolUse",
    "PermissionRequest",
    "PostToolUse",
    "Stop",
];
const GEMINI_EVENTS: &[&str] = &[
    "SessionStart",
    "BeforeAgent",
    "BeforeTool",
    "AfterTool",
    "AfterAgent",
    "SessionEnd",
];

#[tokio::test]
async fn claude_golden_preserves_user_hooks_and_is_idempotent() {
    let home = TempHome::new("claude-golden");
    let settings = home.write(".claude/settings.json", CLAUDE_FIXTURE);
    let adapter = ClaudeCodeAdapter::with_home(home.path());
    let theme = theme();

    let first_plan = adapter.apply_theme(&theme).await.expect("first apply");
    let after_first = fs::read_to_string(&settings).expect("read settings");
    assert_golden("claude_settings.expected.jsonc", &after_first);

    assert!(!first_plan.ops.is_empty(), "first apply must report ops");
    assert_eq!(first_plan.adapter_id, "claude-code");
    assert!(first_plan.backup_required);
    assert!(first_plan.preview_diff.contains("settings.json"));

    // Comments and unrelated user settings survive.
    assert!(after_first.contains("// Personal Claude Code settings - keep my hooks!"));
    assert!(after_first.contains("// Never let rm run unattended"));

    let parsed = parse_jsonc(&after_first);
    assert_eq!(parsed["theme"], "formadeck-obsidian-slate");
    assert_eq!(
        parsed["statusLine"]["command"],
        "~/.claude/uiflow-statusline.sh"
    );
    assert_eq!(parsed["statusLine"]["type"], "command");
    assert_eq!(parsed["model"], "claude-sonnet-5");
    assert_eq!(parsed["permissions"]["allow"][0], "Bash(npm run lint)");

    let commands = hook_commands(&parsed);
    for existing in [
        "~/.claude/hooks/remember.sh",
        "~/.claude/hooks/block-rm.sh",
        "~/.claude/hooks/notify-permission.sh",
        "npx prettier --write --ignore-unknown \"$CLAUDE_FILE_PATH\"",
        "~/.claude/hooks/ding.sh",
    ] {
        assert!(
            commands.iter().any(|command| command == existing),
            "existing user hook was lost: {existing}"
        );
    }
    for event in CLAUDE_EVENTS {
        assert_eq!(managed_count(&parsed, event, "claude-code"), 1, "{event}");
        let managed: Vec<String> = parsed["hooks"][event]
            .as_array()
            .expect("hook event array")
            .iter()
            .filter_map(|group| group["hooks"].as_array())
            .flatten()
            .filter_map(|handler| handler["command"].as_str())
            .filter(|command| command.contains(EVENT_ENDPOINT))
            .map(str::to_string)
            .collect();
        assert_eq!(managed.len(), 1);
        assert_managed_command_shape(&managed[0], "claude-code", event);
    }

    // The status line script exists and matches the theme.
    let script_path = home.join(".claude/uiflow-statusline.sh");
    let script = fs::read_to_string(&script_path).expect("read statusline script");
    assert!(script.starts_with("#!/bin/sh\n"));
    assert!(script.contains("FormaDeck"));
    assert!(script.contains("theme: obsidian-slate"));
    assert!(script.contains("38;2;88;166;255")); // accent #58a6ff
    assert!(script.contains("38;2;230;237;243")); // foreground #e6edf3
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&script_path)
            .expect("script metadata")
            .permissions()
            .mode();
        assert_ne!(mode & 0o111, 0, "statusline script must be executable");
    }
    let script_before = script.clone();

    // Repeated apply never duplicates hooks or rewrites files.
    for round in 0..2 {
        let plan = adapter
            .apply_theme(&theme)
            .await
            .unwrap_or_else(|err| panic!("apply round {round} failed: {err}"));
        assert!(plan.ops.is_empty(), "repeat apply must be a no-op");
        assert!(plan.preview_diff.is_empty(), "repeat apply must show no diff");
        let after_repeat = fs::read_to_string(&settings).expect("read settings");
        assert_eq!(after_repeat, after_first, "settings changed on repeat apply");
        let parsed_repeat = parse_jsonc(&after_repeat);
        for event in CLAUDE_EVENTS {
            assert_eq!(managed_count(&parsed_repeat, event, "claude-code"), 1);
        }
        assert_eq!(
            managed_count(&parsed_repeat, "SessionStart", "claude-code"),
            0
        );
    }
    assert_eq!(
        fs::read_to_string(&script_path).expect("read script"),
        script_before
    );
}

#[tokio::test]
async fn claude_adds_managed_hooks_when_user_adds_more_after_apply() {
    let home = TempHome::new("claude-late-user");
    let settings = home.write(".claude/settings.json", CLAUDE_FIXTURE);
    let adapter = ClaudeCodeAdapter::with_home(home.path());
    let theme = theme();
    adapter.apply_theme(&theme).await.expect("apply");

    // User appends their own PreToolUse hook after FormaDeck applied.
    let text = fs::read_to_string(&settings).expect("read settings");
    let mut value = parse_jsonc(&text);
    value["hooks"]["PreToolUse"]
        .as_array_mut()
        .expect("PreToolUse array")
        .push(json!({
            "matcher": "Write",
            "hooks": [{ "type": "command", "command": "~/.claude/hooks/after-apply.sh" }]
        }));
    let updated = serde_json::to_string_pretty(&value).expect("serialize settings");
    fs::write(&settings, updated).expect("write settings");

    adapter.apply_theme(&theme).await.expect("re-apply");
    let after = fs::read_to_string(&settings).expect("read settings");
    let parsed = parse_jsonc(&after);
    let commands = hook_commands(&parsed);
    assert!(commands
        .iter()
        .any(|command| command == "~/.claude/hooks/after-apply.sh"));
    assert!(commands
        .iter()
        .any(|command| command == "~/.claude/hooks/block-rm.sh"));
    assert_eq!(managed_count(&parsed, "PreToolUse", "claude-code"), 1);
}

#[tokio::test]
async fn codex_golden_preserves_user_hooks_and_syncs_petdex_sprite() {
    let home = TempHome::new("codex-golden");
    let config = home.write(".codex/config.toml", CODEX_FIXTURE);
    let adapter = CodexAdapter::with_home(home.path());
    let theme = theme();

    let first_plan = adapter.apply_theme(&theme).await.expect("first apply");
    let after_first = fs::read_to_string(&config).expect("read config");
    assert_golden("codex_config.expected.toml", &after_first);
    assert!(!first_plan.ops.is_empty());
    assert_eq!(first_plan.adapter_id, "codex-cli");
    assert!(first_plan.backup_required);

    // Untouched user content remains.
    assert!(after_first.contains("# Personal Codex CLI configuration - keep my hooks and MCP servers."));
    assert!(after_first.contains("approval_policy = \"on-request\""));
    assert!(after_first.contains("[mcp_servers.docs]"));
    assert!(after_first.contains("@acme/docs-mcp"));

    let doc: DocumentMut = after_first.parse().expect("valid TOML");
    for event in CODEX_EVENTS {
        assert_eq!(codex_managed_count(&doc, event), 1, "{event}");
    }
    assert_eq!(codex_managed_count(&doc, "SessionStart"), 0);
    assert!(after_first.contains("~/.codex/hooks/block-rm.sh"));
    assert!(after_first.contains("~/.codex/hooks/ding.sh"));
    assert!(after_first.contains("python3 ~/.codex/hooks/session_start.py"));
    assert_eq!(
        doc.get("features")
            .and_then(|item| item.get("hooks"))
            .and_then(|item| item.as_bool()),
        Some(true)
    );
    for event in CODEX_EVENTS {
        let expected = hook_command("codex-cli", event);
        assert_managed_command_shape(&expected, "codex-cli", event);
    }

    // Petdex-compatible pet package written under ~/.codex/pets/uiflow-active/.
    let pet_json_path = home.join(".codex/pets/uiflow-active/pet.json");
    let pet_json: Value =
        serde_json::from_str(&fs::read_to_string(&pet_json_path).expect("read pet.json"))
            .expect("parse pet.json");
    assert_eq!(pet_json["id"], "uiflow-active");
    assert_eq!(pet_json["spritesheetPath"], "spritesheet.png");
    assert_eq!(pet_json["frame"]["width"], 192);
    assert_eq!(pet_json["frame"]["height"], 208);
    assert_eq!(pet_json["frame"]["columns"], 8);
    assert_eq!(pet_json["frame"]["rows"], 9);
    let sheet_path = home.join(".codex/pets/uiflow-active/spritesheet.png");
    let sheet_before = fs::read(&sheet_path).expect("read spritesheet");
    assert_eq!(png_dimensions(&sheet_before), Some((1536, 1872)));
    let ((png_width, png_height), raw_len) = decode_png_strict(&sheet_before);
    assert_eq!((png_width, png_height), (1536, 1872));
    assert_eq!(raw_len, (1 + 1536 / 2) * 1872, "4-bit scanline data size");
    let preview = &first_plan.preview_diff;
    assert!(preview.contains("spritesheet.png"));
    assert!(preview.contains("sha256"));

    // Repeated apply is fully idempotent (text and binary).
    for _ in 0..2 {
        let plan = adapter.apply_theme(&theme).await.expect("repeat apply");
        assert!(plan.ops.is_empty(), "repeat apply must be a no-op");
        assert!(plan.preview_diff.is_empty());
        assert_eq!(fs::read_to_string(&config).expect("read config"), after_first);
        assert_eq!(fs::read(&sheet_path).expect("read sheet"), sheet_before);
        let parsed: DocumentMut = fs::read_to_string(&config)
            .expect("read config")
            .parse()
            .expect("valid TOML");
        for event in CODEX_EVENTS {
            assert_eq!(codex_managed_count(&parsed, event), 1);
        }
    }
    assert!(
        fs::read(home.join(".codex/pets/uiflow-active/spritesheet.webp")).is_err(),
        "stale alternate spritesheet must not exist"
    );
}

#[tokio::test]
async fn codex_syncs_existing_petdex_package() {
    let seed_home = TempHome::new("codex-seed");
    let seed_adapter = CodexAdapter::with_home(seed_home.path());
    let theme = theme();
    seed_adapter.apply_theme(&theme).await.expect("seed apply");
    let sheet_bytes =
        fs::read(seed_home.join(".codex/pets/uiflow-active/spritesheet.png")).expect("seed sheet");

    let home = TempHome::new("codex-sync");
    home.write(
        ".uiflow/pets/petdex-nova/pet.json",
        &serde_json::to_string_pretty(&json!({
            "id": "petdex-nova",
            "displayName": "Nova",
            "description": "A tiny star companion",
            "spritesheetPath": "spritesheet.png",
            "frame": { "width": 192, "height": 208, "columns": 8, "rows": 9 },
            "spriteVersionNumber": 1
        }))
        .expect("serialize pet.json"),
    );
    fs::write(home.join(".uiflow/pets/petdex-nova/spritesheet.png"), &sheet_bytes)
        .expect("write source sheet");

    let adapter = CodexAdapter::with_home(home.path());
    let plan = adapter.apply_theme(&theme).await.expect("apply with source");
    let pet: Value = serde_json::from_str(
        &fs::read_to_string(home.join(".codex/pets/uiflow-active/pet.json"))
            .expect("read active pet"),
    )
    .expect("parse active pet");
    assert_eq!(pet["id"], "uiflow-active");
    assert_eq!(pet["displayName"], "Nova");
    assert_eq!(pet["description"], "A tiny star companion");
    assert_eq!(pet["spriteVersionNumber"], 1);
    assert_eq!(
        fs::read(home.join(".codex/pets/uiflow-active/spritesheet.png")).expect("active sheet"),
        sheet_bytes
    );
    assert!(plan
        .preview_diff
        .contains("spritesheet.png"));
    let repeat = adapter.apply_theme(&theme).await.expect("repeat");
    assert!(repeat.ops.is_empty());
}

#[tokio::test]
async fn codex_rejects_bad_petdex_sheet_and_unsafe_avatar_ids_fall_back() {
    let home = TempHome::new("codex-avatar");
    home.write(
        ".uiflow/pets/petdex-nova/pet.json",
        r#"{"displayName":"Nova","spritesheetPath":"../escape.png"}"#,
    );
    let adapter = CodexAdapter::with_home(home.path());
    let theme = theme();
    // Path traversal in the pet manifest is refused and nothing is written outside.
    let err = adapter
        .apply_theme(&theme)
        .await
        .expect_err("traversal must be rejected");
    assert!(err.to_string().contains("single relative file"));

    // Traversal in the avatar id is ignored (placeholder sprite is generated).
    let mut weird = theme.clone();
    weird.companion.avatar_id = Some("../../outside".into());
    let home2 = TempHome::new("codex-avatar-weird");
    let adapter2 = CodexAdapter::with_home(home2.path());
    adapter2.apply_theme(&weird).await.expect("placeholder apply");
    assert!(home2.join(".codex/pets/uiflow-active/pet.json").is_file());
    assert!(!home2.path().parent().expect("parent").join("outside").exists());

    // Invalid PNG dimensions in a Petdex source package are rejected.
    let home3 = TempHome::new("codex-bad-png");
    home3.write(
        ".uiflow/pets/petdex-nova/pet.json",
        r#"{"displayName":"Nova","spritesheetPath":"spritesheet.png"}"#,
    );
    fs::write(
        home3.join(".uiflow/pets/petdex-nova/spritesheet.png"),
        b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR\x00\x00\x00\x10\x00\x00\x00\x10\x08\x06\x00\x00\x00",
    )
    .expect("write tiny png");
    let adapter3 = CodexAdapter::with_home(home3.path());
    let err = adapter3
        .apply_theme(&theme)
        .await
        .expect_err("wrong dimensions must fail");
    assert!(err.to_string().contains("1536x1872"));
}

#[tokio::test]
async fn gemini_golden_preserves_user_hooks_and_custom_themes() {
    let home = TempHome::new("gemini-golden");
    let settings = home.write(".gemini/settings.json", GEMINI_FIXTURE);
    let adapter = GeminiAdapter::with_home(home.path());
    let theme = theme();

    let first_plan = adapter.apply_theme(&theme).await.expect("first apply");
    let after_first = fs::read_to_string(&settings).expect("read settings");
    assert_golden("gemini_settings.expected.jsonc", &after_first);
    assert!(!first_plan.ops.is_empty());
    assert_eq!(first_plan.adapter_id, "gemini-cli");
    assert!(first_plan.backup_required);

    assert!(after_first.contains("// Gemini CLI user settings - keep my hooks and custom themes!"));
    let parsed = parse_jsonc(&after_first);
    assert_eq!(parsed["general"]["vimMode"], true);
    assert_eq!(parsed["ui"]["theme"], "FormaDeck Obsidian Slate");
    let custom = parsed["ui"]["customThemes"]
        .as_object()
        .expect("customThemes object");
    assert!(custom.contains_key("MyCustomTheme"), "user theme was wiped");
    let ours = custom
        .get("FormaDeck Obsidian Slate")
        .expect("FormaDeck theme missing");
    assert_eq!(ours["name"], "FormaDeck Obsidian Slate");
    assert_eq!(ours["type"], "custom");
    assert_eq!(ours["background"]["primary"], "#0b0f14");
    assert_eq!(ours["text"]["primary"], "#e6edf3");
    assert_eq!(ours["status"]["error"], "#f85149");
    assert_eq!(ours["border"]["default"], "#263041");

    let commands = hook_commands(&parsed);
    for existing in [
        "$GEMINI_PROJECT_DIR/.gemini/hooks/block-secrets.sh",
        "npx prettier --write .",
        "~/.gemini/hooks/goodbye.sh",
    ] {
        assert!(
            commands.iter().any(|command| command == existing),
            "existing Gemini user hook was lost: {existing}"
        );
    }
    for event in GEMINI_EVENTS {
        assert_eq!(managed_count(&parsed, event, "gemini-cli"), 1, "{event}");
        assert_managed_command_shape(
            &hook_command("gemini-cli", event),
            "gemini-cli",
            event,
        );
    }

    for _ in 0..2 {
        let plan = adapter.apply_theme(&theme).await.expect("repeat apply");
        assert!(plan.ops.is_empty());
        assert!(plan.preview_diff.is_empty());
        let after_repeat = fs::read_to_string(&settings).expect("read settings");
        assert_eq!(after_repeat, after_first);
        let parsed_repeat = parse_jsonc(&after_repeat);
        for event in GEMINI_EVENTS {
            assert_eq!(managed_count(&parsed_repeat, event, "gemini-cli"), 1);
        }
        assert!(parsed_repeat["ui"]["customThemes"]
            .get("MyCustomTheme")
            .is_some());
    }
}

#[tokio::test]
async fn opencode_patches_theme_and_generates_plugin() {
    let home = TempHome::new("opencode");
    let config = home.write(
        ".config/opencode/cli.json",
        "{\n  // my personal OpenCode config\n  \"model\": \"acme/model-1\",\n  \"theme\": \"tokyo-night\",\n  \"autoupdate\": true,\n}\n",
    );
    let adapter = OpenCodeAdapter::with_home(home.path());
    let theme = theme();

    // JSONC trailing comma + comment must survive.
    let plan = adapter.apply_theme(&theme).await.expect("apply");
    let text = fs::read_to_string(&config).expect("read cli.json");
    assert!(text.contains("// my personal OpenCode config"));
    assert!(text.contains("\"model\": \"acme/model-1\""));
    assert!(text.contains("\"autoupdate\": true"));
    let parsed = parse_jsonc(&text);
    assert_eq!(parsed["theme"], "formadeck-obsidian-slate");
    assert!(!plan.ops.is_empty());

    let theme_path = home.join(".config/opencode/themes/formadeck-obsidian-slate.json");
    let theme_json: Value =
        serde_json::from_str(&fs::read_to_string(&theme_path).expect("read theme"))
            .expect("parse theme json");
    assert_eq!(theme_json["theme"]["background"], "#0b0f14");
    assert_eq!(theme_json["theme"]["primary"], "#58a6ff");
    assert_eq!(theme_json["theme"]["error"], "#f85149");

    let plugin_path = home.join(".config/opencode/plugins/uiflow-bridge.ts");
    let plugin = fs::read_to_string(&plugin_path).expect("read plugin");
    assert!(plugin.contains("Plugin.define"));
    assert!(plugin.contains(EVENT_ENDPOINT));
    assert!(plugin.contains(".uiflow"));
    assert!(plugin.contains("\"state\", \"token\""));
    assert!(plugin.contains("X-FormaDeck-Source"));
    assert!(plugin.contains("\"opencode\""));
    assert!(plugin.contains("obsidian-slate"));
    assert!(plugin.contains("Authorization"));

    let repeat = adapter.apply_theme(&theme).await.expect("repeat apply");
    assert!(repeat.ops.is_empty());
    assert_eq!(fs::read_to_string(&config).expect("cli"), text);
    assert_eq!(fs::read_to_string(&plugin_path).expect("plugin"), plugin);

    // Reset removes only FormaDeck theme/plugin files and the managed theme key.
    adapter.reset().await.expect("reset");
    assert!(!plugin_path.exists());
    assert!(!theme_path.exists());
    let after_reset = parse_jsonc(&fs::read_to_string(&config).expect("cli after reset"));
    assert!(after_reset.get("theme").is_none());
    assert_eq!(after_reset["model"], "acme/model-1");
}

#[tokio::test]
async fn freebuff_exports_theme_hooks_and_pty_guide() {
    let home = TempHome::new("freebuff");
    let adapter = FreebuffAdapter::with_home(home.path());
    let theme = theme();

    let plan = adapter.apply_theme(&theme).await.expect("apply");
    assert!(!plan.ops.is_empty());
    assert_eq!(plan.adapter_id, "freebuff");
    assert!(!plan.backup_required, "new generated files need no backup");
    assert_eq!(
        Path::new(&plan.target_path),
        home.join(".uiflow").join("generated").join("freebuff-theme.json")
    );

    let theme_export_path = home.join(".uiflow/generated/freebuff-theme.json");
    let theme_export: Value =
        serde_json::from_str(&fs::read_to_string(&theme_export_path).expect("read export"))
            .expect("parse export");
    assert_eq!(theme_export["format"], "formadeck-freebuff-theme@1");
    assert_eq!(theme_export["theme"]["id"], "obsidian-slate");
    assert_eq!(theme_export["theme"]["name"], "Obsidian Slate");
    assert_eq!(theme_export["theme"]["colors"]["background"], "#0b0f14");
    assert_eq!(theme_export["theme"]["colors"]["accent"], "#58a6ff");
    assert_eq!(theme_export["theme"]["ansi"].as_array().map(Vec::len), Some(16));
    assert_eq!(theme_export["manifest"]["schema_version"], "1.0.0");

    let hooks_path = home.join(".uiflow/generated/freebuff-hooks.json");
    let hooks_text = fs::read_to_string(&hooks_path).expect("read hooks");
    let hooks: Value = serde_json::from_str(&hooks_text).expect("parse hooks");
    for event in ["PreToolUse", "PostToolUse"] {
        let groups = hooks["hooks"][event].as_array().expect("group array");
        let handler = &groups[0]["hooks"][0];
        let command = handler["command"].as_str().expect("command");
        assert_managed_command_shape(command, "freebuff", event);
        let mut keys: Vec<&str> = handler
            .as_object()
            .expect("handler object")
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        assert_eq!(keys, vec!["command", "timeout", "type"]);
        assert_eq!(handler["timeout"], 5);
        assert_eq!(handler["type"], "command");
    }
    for event in ["SessionStart", "UserPromptSubmit", "Stop"] {
        assert!(hooks["hooks"].get(event).is_some(), "missing {event}");
    }

    let guide = fs::read_to_string(home.join(".uiflow/generated/freebuff-hooks.md"))
        .expect("read guide");
    assert!(guide.contains("Freebuff Desktop"));
    assert!(guide.contains("PTY fallback"));
    assert!(guide.contains("formadeck run --pty -- freebuff"));
    assert!(guide.contains("no hook runner"));
    assert!(guide.contains("~/.agents/hooks.json"));
    assert!(guide.contains("~/.uiflow/state/token"));
    assert!(guide.contains("Obsidian Slate"));

    let repeat = adapter.apply_theme(&theme).await.expect("repeat apply");
    assert!(repeat.ops.is_empty());
    assert!(repeat.preview_diff.is_empty());
    assert_eq!(fs::read_to_string(&hooks_path).expect("hooks"), hooks_text);

    adapter.reset().await.expect("reset");
    assert!(!theme_export_path.exists());
    assert!(!hooks_path.exists());
    assert!(!home.join(".uiflow/generated/freebuff-hooks.md").exists());
}

async fn assert_detection(home: &TempHome, marker: &str, adapter: &dyn TargetAdapter) {
    assert!(!adapter.detect().await.expect("detect before"), "{marker}");
    fs::create_dir_all(home.join(marker)).expect("create marker dir");
    assert!(adapter.detect().await.expect("detect after"), "{marker}");
}

#[tokio::test]
async fn register_exposes_five_agent_adapters_with_detection() {
    let adapters = register();
    let ids: Vec<String> = adapters.iter().map(|adapter| adapter.id().to_string()).collect();
    assert_eq!(
        ids,
        vec!["claude-code", "opencode", "codex-cli", "gemini-cli", "freebuff"]
    );
    assert_eq!(adapters.len(), 5);
    for adapter in &adapters {
        assert_eq!(adapter.kind(), TargetKind::Agent);
        assert!(!adapter.display_name().is_empty());
    }
    assert_eq!(
        uiflow_adapters::AdapterBundle::discover_all().agents.len(),
        5
    );

    let claude_home = TempHome::new("detect-claude");
    let claude = ClaudeCodeAdapter::with_home(claude_home.path());
    assert_detection(&claude_home, ".claude", &claude).await;

    let opencode_home = TempHome::new("detect-opencode");
    let opencode = OpenCodeAdapter::with_home(opencode_home.path());
    assert_detection(&opencode_home, ".config/opencode", &opencode).await;

    let codex_home = TempHome::new("detect-codex");
    let codex = CodexAdapter::with_home(codex_home.path());
    assert_detection(&codex_home, ".codex", &codex).await;

    let gemini_home = TempHome::new("detect-gemini");
    let gemini = GeminiAdapter::with_home(gemini_home.path());
    assert_detection(&gemini_home, ".gemini", &gemini).await;

    let freebuff_home = TempHome::new("detect-freebuff");
    let freebuff = FreebuffAdapter::with_home(freebuff_home.path());
    assert_detection(&freebuff_home, ".freebuff", &freebuff).await;
}

#[tokio::test]
async fn duplicate_or_stale_managed_hooks_are_updated_in_place() {
    let theme = theme();
    let legacy_command = "curl -fsS -X POST \"http://127.0.0.1:17777/v1/event\" -H \"X-FormaDeck-Source: claude-code\" -H \"X-FormaDeck-Hook: PreToolUse\" -H \"X-Legacy: 1\"";
    let claude_settings_text = json!({
        "theme": "formadeck-old-theme",
        "hooks": {
            "PreToolUse": [
                {
                    "matcher": "Bash",
                    "hooks": [
                        { "type": "command", "command": "~/.claude/hooks/block-rm.sh" },
                        { "type": "command", "command": legacy_command }
                    ]
                },
                {
                    "matcher": "*",
                    "hooks": [ { "type": "command", "command": legacy_command } ]
                }
            ]
        }
    });
    let claude_home = TempHome::new("claude-dedupe");
    let claude_settings = claude_home.write(
        ".claude/settings.json",
        &serde_json::to_string_pretty(&claude_settings_text).expect("serialize"),
    );
    let claude = ClaudeCodeAdapter::with_home(claude_home.path());
    claude.apply_theme(&theme).await.expect("claude apply");
    let claude_out = fs::read_to_string(&claude_settings).expect("read claude");
    let parsed = parse_jsonc(&claude_out);
    assert_eq!(managed_count(&parsed, "PreToolUse", "claude-code"), 1);
    let commands = hook_commands(&parsed);
    assert!(commands.iter().any(|c| c == "~/.claude/hooks/block-rm.sh"));
    assert!(commands
        .iter()
        .any(|c| c == &hook_command("claude-code", "PreToolUse")));
    assert!(commands.iter().all(|c| c != legacy_command), "stale hook kept");
    assert!(!claude_out.contains("X-Legacy"));
    let repeat = claude.apply_theme(&theme).await.expect("claude repeat");
    assert!(repeat.ops.is_empty());

    let legacy_codex = "curl -fsS -X POST \"http://127.0.0.1:17777/v1/event\" -H \"X-FormaDeck-Source: codex-cli\" -H \"X-FormaDeck-Hook: PreToolUse\" -H \"X-Legacy: 1\"";
    let codex_fixture = format!(
        "approval_policy = \"never\"\n\n[[hooks.PreToolUse]]\nmatcher = \"Bash\"\n\n[[hooks.PreToolUse.hooks]]\ntype = \"command\"\ncommand = \"~/.codex/hooks/block-rm.sh\"\n\n[[hooks.PreToolUse.hooks]]\ntype = \"command\"\ncommand = '{legacy_codex}'\n\n[[hooks.PreToolUse]]\n\n[[hooks.PreToolUse.hooks]]\ntype = \"command\"\ncommand = '{legacy_codex}'\n"
    );
    let codex_home = TempHome::new("codex-dedupe");
    let codex_config = codex_home.write(".codex/config.toml", &codex_fixture);
    let codex = CodexAdapter::with_home(codex_home.path());
    codex.apply_theme(&theme).await.expect("codex apply");
    let codex_out = fs::read_to_string(&codex_config).expect("read codex");
    let doc: DocumentMut = codex_out.parse().expect("valid toml");
    assert_eq!(codex_managed_count(&doc, "PreToolUse"), 1);
    assert!(codex_out.contains("~/.codex/hooks/block-rm.sh"));
    assert!(codex_out.contains(&hook_command("codex-cli", "PreToolUse")));
    assert!(!codex_out.contains("X-Legacy"), "stale codex hook kept");
    assert!(codex_out.contains("approval_policy = \"never\""));
    let codex_repeat = codex.apply_theme(&theme).await.expect("codex repeat");
    assert!(codex_repeat.ops.is_empty());
}

#[cfg(unix)]
#[tokio::test]
async fn write_path_preserves_unix_mode_and_symlink() {
    use std::os::unix::fs::{symlink, PermissionsExt};

    let home = TempHome::new("claude-symlink");
    let dotfiles = home.join("dotfiles");
    fs::create_dir_all(&dotfiles).expect("dotfiles dir");
    let real_settings = dotfiles.join("claude-settings.json");
    fs::write(&real_settings, CLAUDE_FIXTURE).expect("write real settings");
    fs::set_permissions(&real_settings, fs::Permissions::from_mode(0o600))
        .expect("chmod 0600");
    fs::create_dir_all(home.join(".claude")).expect(".claude dir");
    let link = home.join(".claude/settings.json");
    symlink("../dotfiles/claude-settings.json", &link).expect("symlink settings");

    let adapter = ClaudeCodeAdapter::with_home(home.path());
    let theme = theme();
    adapter.apply_theme(&theme).await.expect("apply through symlink");

    let meta = fs::symlink_metadata(&link).expect("link metadata");
    assert!(meta.file_type().is_symlink(), "symlink was replaced");
    assert_eq!(
        fs::read_link(&link).expect("read link"),
        PathBuf::from("../dotfiles/claude-settings.json")
    );
    let mode = fs::metadata(&real_settings)
        .expect("real metadata")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, 0o600, "user config permissions changed");
    let content = fs::read_to_string(&real_settings).expect("read real settings");
    assert_eq!(content, {
        // Same deterministic output as the golden fixture path (comments preserved).
        let expected = fs::read_to_string(
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("src/agents/fixtures/claude_settings.expected.jsonc"),
        )
        .expect("read golden");
        expected
    });
    let script_mode = fs::metadata(home.join(".claude/uiflow-statusline.sh"))
        .expect("script metadata")
        .permissions()
        .mode();
    assert_ne!(script_mode & 0o111, 0, "script must be executable");

    adapter.reset().await.expect("reset through symlink");
    assert!(fs::symlink_metadata(&link)
        .expect("link metadata after reset")
        .file_type()
        .is_symlink());
    let mode_after = fs::metadata(&real_settings)
        .expect("real metadata after reset")
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode_after, 0o600);
    let after_reset = fs::read_to_string(&real_settings).expect("read after reset");
    assert!(!after_reset.contains(EVENT_ENDPOINT));
    assert!(after_reset.contains("~/.claude/hooks/block-rm.sh"));
}

#[tokio::test]
async fn malformed_configs_are_rejected_without_overwrite() {
    let theme = theme();

    let claude_home = TempHome::new("bad-claude");
    let claude_settings = claude_home.write(".claude/settings.json", "{ \"hooks\": ");
    let claude = ClaudeCodeAdapter::with_home(claude_home.path());
    assert!(claude.apply_theme(&theme).await.is_err());
    assert_eq!(
        fs::read_to_string(&claude_settings).expect("read"),
        "{ \"hooks\": "
    );
    assert!(!claude_home.join(".claude/uiflow-statusline.sh").exists());

    let claude_shape_home = TempHome::new("bad-claude-shape");
    let shape_settings = claude_shape_home.write(".claude/settings.json", "{\"hooks\": []}");
    let claude_shape = ClaudeCodeAdapter::with_home(claude_shape_home.path());
    assert!(claude_shape.apply_theme(&theme).await.is_err());
    assert_eq!(
        fs::read_to_string(&shape_settings).expect("read"),
        "{\"hooks\": []}"
    );

    let gemini_home = TempHome::new("bad-gemini");
    let gemini_settings = gemini_home.write(".gemini/settings.json", "[1, 2, 3]");
    let gemini = GeminiAdapter::with_home(gemini_home.path());
    assert!(gemini.apply_theme(&theme).await.is_err());
    assert_eq!(
        fs::read_to_string(&gemini_settings).expect("read"),
        "[1, 2, 3]"
    );

    let codex_home = TempHome::new("bad-codex");
    let codex_config = codex_home.write(".codex/config.toml", "[hooks\nbroken = true");
    let codex = CodexAdapter::with_home(codex_home.path());
    assert!(codex.apply_theme(&theme).await.is_err());
    assert_eq!(
        fs::read_to_string(&codex_config).expect("read"),
        "[hooks\nbroken = true"
    );
    assert!(!codex_home.join(".codex/pets/uiflow-active").exists());

    let opencode_home = TempHome::new("bad-opencode");
    let cli = opencode_home.write(".config/opencode/cli.json", "{ not jsonc ");
    let opencode = OpenCodeAdapter::with_home(opencode_home.path());
    assert!(opencode.apply_theme(&theme).await.is_err());
    assert_eq!(fs::read_to_string(&cli).expect("read"), "{ not jsonc ");
    assert!(!opencode_home
        .join(".config/opencode/plugins/uiflow-bridge.ts")
        .exists());
}

#[tokio::test]
async fn claude_creates_settings_from_scratch_and_reset_keeps_user_hooks() {
    let home = TempHome::new("claude-scratch");
    let adapter = ClaudeCodeAdapter::with_home(home.path());
    let theme = theme();
    let plan = adapter.apply_theme(&theme).await.expect("apply scratch");
    assert!(plan.ops.len() >= 2, "config + statusline script");
    assert!(
        !plan.backup_required,
        "new files do not require a backup"
    );
    let settings = home.join(".claude/settings.json");
    let parsed = parse_jsonc(&fs::read_to_string(&settings).expect("read"));
    for event in CLAUDE_EVENTS {
        assert_eq!(managed_count(&parsed, event, "claude-code"), 1);
    }
    // Reset on a fresh install removes managed values and generated script.
    adapter.reset().await.expect("reset");
    assert!(!home.join(".claude/uiflow-statusline.sh").exists());
    let after_reset = parse_jsonc(&fs::read_to_string(&settings).expect("read"));
    assert!(after_reset.get("theme").is_none());
    assert!(after_reset.get("statusLine").is_none());
    for command in hook_commands(&after_reset) {
        assert!(!command.contains(EVENT_ENDPOINT));
    }
}

#[tokio::test]
async fn reset_cleans_managed_entries_but_keeps_user_config() {
    let theme = theme();

    // Claude
    let claude_home = TempHome::new("reset-claude");
    let claude_settings = claude_home.write(".claude/settings.json", CLAUDE_FIXTURE);
    let claude = ClaudeCodeAdapter::with_home(claude_home.path());
    claude.apply_theme(&theme).await.expect("claude apply");
    claude.reset().await.expect("claude reset");
    let parsed = parse_jsonc(&fs::read_to_string(&claude_settings).expect("read"));
    let commands = hook_commands(&parsed);
    assert!(commands.iter().any(|command| command == "~/.claude/hooks/block-rm.sh"));
    assert!(commands.iter().any(|command| command == "~/.claude/hooks/remember.sh"));
    assert!(commands.iter().all(|command| !command.contains(EVENT_ENDPOINT)));
    assert!(parsed.get("theme").is_none());
    assert!(parsed.get("statusLine").is_none());
    assert!(!claude_home.join(".claude/uiflow-statusline.sh").exists());

    // Codex
    let codex_home = TempHome::new("reset-codex");
    let codex_config = codex_home.write(".codex/config.toml", CODEX_FIXTURE);
    let codex = CodexAdapter::with_home(codex_home.path());
    codex.apply_theme(&theme).await.expect("codex apply");
    assert!(codex_home.join(".codex/pets/uiflow-active/pet.json").is_file());
    codex.reset().await.expect("codex reset");
    let after = fs::read_to_string(&codex_config).expect("read codex");
    assert!(!after.contains(EVENT_ENDPOINT));
    assert!(after.contains("~/.codex/hooks/block-rm.sh"));
    assert!(after.contains("~/.codex/hooks/ding.sh"));
    assert!(after.contains("python3 ~/.codex/hooks/session_start.py"));
    assert!(after.contains("approval_policy = \"on-request\""));
    assert!(!codex_home.join(".codex/pets/uiflow-active").exists());

    // Gemini
    let gemini_home = TempHome::new("reset-gemini");
    let gemini_settings = gemini_home.write(".gemini/settings.json", GEMINI_FIXTURE);
    let gemini = GeminiAdapter::with_home(gemini_home.path());
    gemini.apply_theme(&theme).await.expect("gemini apply");
    gemini.reset().await.expect("gemini reset");
    let parsed = parse_jsonc(&fs::read_to_string(&gemini_settings).expect("read"));
    let commands = hook_commands(&parsed);
    assert!(commands
        .iter()
        .any(|command| command == "$GEMINI_PROJECT_DIR/.gemini/hooks/block-secrets.sh"));
    assert!(commands.iter().all(|command| !command.contains(EVENT_ENDPOINT)));
    assert!(parsed["ui"]["customThemes"].get("MyCustomTheme").is_some());
    assert!(parsed["ui"]["customThemes"]
        .get("FormaDeck Obsidian Slate")
        .is_none());
    assert!(parsed["ui"].get("theme").is_none());
    assert_eq!(parsed["general"]["vimMode"], true);
}
