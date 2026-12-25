# Agent C Handoff — Coding Agent Adapters (`feat/w1-adapters-agents`)

Owned paths: `crates/uiflow-adapters/src/agents/**`, `crates/uiflow-adapters/tests/agents_golden.rs`, `docs/handoffs/C.md`.

Implements `TargetAdapter` for all five AI harnesses: **Claude Code**, **OpenCode**, **Codex CLI**, **Gemini CLI**, and **Freebuff**. Every generated hook points at `http://127.0.0.1:17777/v1/event` and reads the bearer token from `~/.uiflow/state/token`. The adapter never runs shell commands; it only writes configuration, scripts, plugins, and pet assets.

## (a) Public Entrypoints & Constructors for Wave 2

### Registration

```rust
use uiflow_adapters::agents; // module owned by Agent C
use uiflow_core::TargetAdapter;

let adapters: Vec<std::sync::Arc<dyn TargetAdapter>> = agents::register();
// Also available through the pre-wired bundle:
let bundle = uiflow_adapters::AdapterBundle::discover_all();
assert_eq!(bundle.agents.len(), 5);
```

`register()` returns adapters in this order: `claude-code`, `opencode`, `codex-cli`, `gemini-cli`, `freebuff`. All have `kind() == TargetKind::Agent`.

### Adapter types (`uiflow_adapters::agents::*`)

| Adapter | Constructors | Path helpers | Files written on `apply_theme` |
| --- | --- | --- | --- |
| `ClaudeCodeAdapter` | `new()`, `with_home(path)` | `settings_path()`, `statusline_script_path()` | `~/.claude/settings.json` (JSONC patch: `theme`, `statusLine`, hooks), `~/.claude/uiflow-statusline.sh` (executable on Unix) |
| `OpenCodeAdapter` | `new()`, `with_home(path)` | `config_path()`, `plugin_path()`, `theme_path(&theme)` | `~/.config/opencode/cli.json` (JSONC patch: `theme`), `~/.config/opencode/themes/formadeck-<id>.json`, `~/.config/opencode/plugins/uiflow-bridge.ts` |
| `CodexAdapter` | `new()`, `with_home(path)`, `with_petdex_source(path)` | `config_path()`, `pets_active_dir()` | `~/.codex/config.toml` (TOML patch: inline `[[hooks.*]]` + `features.hooks = true`), `~/.codex/pets/uiflow-active/pet.json`, `~/.codex/pets/uiflow-active/spritesheet.{png,webp}` |
| `GeminiAdapter` | `new()`, `with_home(path)` | `settings_path()` | `~/.gemini/settings.json` (JSONC patch: `ui.customThemes["FormaDeck <name>"]`, `ui.theme`, hooks) |
| `FreebuffAdapter` | `new()`, `with_home(path)` | `theme_export_path()`, `hooks_export_path()`, `guide_path()` | `~/.uiflow/generated/freebuff-theme.json`, `~/.uiflow/generated/freebuff-hooks.json`, `~/.uiflow/generated/freebuff-hooks.md` |

All constructors are infallible; `new()` resolves the home directory from `HOME`, `USERPROFILE`, or `HOMEDRIVE`+`HOMEPATH`. If no home can be resolved, async calls return `CoreError::Adapter`. Tests and portable installs should use `with_home(...)`.

Shared helpers re-exported from `uiflow_adapters::agents`:

- `EVENT_ENDPOINT: &str` = `"http://127.0.0.1:17777/v1/event"`
- `TOKEN_PATH_TILDE: &str` = `"~/.uiflow/state/token"`
- `MANAGED_THEME_PREFIX: &str` = `"formadeck-"`
- `STATUSLINE_SCRIPT_REL: &str` = `".claude/uiflow-statusline.sh"`
- `hook_command(source: &str, event: &str) -> String` — shell hook command used in generated configs.
- `managed_theme_label(theme: &ThemeManifest) -> String` — `"formadeck-<theme.id>"`.

### `TargetAdapter` behaviour

- `detect()` checks for the harness config directory below home: `~/.claude`, `~/.config/opencode`, `~/.codex`, `~/.gemini`, and for Freebuff `~/.freebuff`, `~/.agents/hooks.json`, or an existing generated theme export.
- `apply_theme(&theme)` validates the theme first, builds all changes in memory, then writes atomically. Malformed existing configs return `CoreError::Adapter` and are **not overwritten**. Invalid Petdex packages are rejected before any Codex file is written.
- **Idempotent**: repeated `apply_theme` returns an empty `ops` list and an empty `preview_diff`, and does not rewrite files.
- `PatchPlan` semantics:
  - `adapter_id` = adapter id; `target_path` = primary config file (Freebuff: theme export JSON; absolute path).
  - `backup_required` = `true` when an existing file was changed, `false` for fresh installs.
  - `ops` = `PatchOp::ReplaceFile { content }` for each changed UTF-8 text file (config, script, plugin, theme JSON, `pet.json`, Freebuff exports). Generated files are listed too.
  - `preview_diff` = line diff per text file; the Codex spritesheet is binary, so its write is reported in `preview_diff` as `[binary file written: N bytes, sha256 <hex>]` (binary content cannot go in `PatchOp::ReplaceFile`).
- `reset()` removes only FormaDeck-managed hooks/theme keys/generated files (and the `uiflow-active` pet directory). User hooks, comments, unrelated settings, and other custom themes remain. Reset does not restore the previous user `theme`/`statusLine` values that `apply_theme` replaced.

### Hook event names and matchers

- **Claude Code** (`~/.claude/settings.json`, hooks format): `UserPromptSubmit`, `PreToolUse` (`matcher: "*"`), `PermissionRequest` (`matcher: "*"`), `PostToolUse` (`matcher: "*"`), `Stop`. Handler shape: `{ "type": "command", "command": "..." }`. Existing matcher groups and comments are preserved; a separate FormaDeck matcher group is appended per event.
- **Codex CLI** (`~/.codex/config.toml`, inline `[[hooks.<Event>]]` + `[[hooks.<Event>.hooks]]`): same five events. Sets `[features] hooks = true`. Existing `[hooks]` groups and other tables (`[tui]`, `[mcp_servers.*]`, `notify`, `approval_policy`) are preserved.
- **Gemini CLI** (`~/.gemini/settings.json`): `SessionStart`, `BeforeAgent`, `BeforeTool` (`matcher: "*"`), `AfterTool` (`matcher: "*"`), `AfterAgent`, `SessionEnd`. Handler shape includes `"name": "formadeck-uiflow"`. Custom theme keys are prefixed `FormaDeck <theme.name>`; `ui.theme` is set to that name.
- **OpenCode**: config `theme` = `formadeck-<id>` and a generated `@opencode/plugin` V2 plugin (`Plugin.define`, `ctx.event.subscribe`, `ctx.tool.hook("execute.before"/"execute.after")`) posts events to the control plane and never throws into OpenCode.
- **Freebuff**: `~/.uiflow/generated/freebuff-hooks.json` is a copy-ready `{"hooks": {...}}` file in Freebuff/Claude hooks format with `PreToolUse`/`PostToolUse` (run today by Freebuff Desktop) plus `SessionStart`, `UserPromptSubmit`, `Stop` (parsed for forward compatibility). Handlers contain only `type`, `command`, and `timeout` (Freebuff's strict allowed keys). Users copy it into `~/.agents/hooks.json` and approve hooks in Freebuff Desktop Settings → Hooks. `freebuff-hooks.md` documents the PTY fallback for the Freebuff CLI (no hook runner there; run under `formadeck run --pty -- freebuff`).

### Hook HTTP contract for `uiflow-control` (`/v1/event`)

- Method/URL: `POST http://127.0.0.1:17777/v1/event`
- Headers on every request:
  - `Authorization: Bearer <contents of ~/.uiflow/state/token>`
  - `Content-Type: application/json`
  - `X-FormaDeck-Source: claude-code | codex-cli | gemini-cli | freebuff | opencode`
  - `X-FormaDeck-Hook: <event name>` (e.g. `PreToolUse`, `SessionStart`, `tool.execute.before`)
- Body:
  - CLI harness hooks (Claude/Codex/Gemini/Freebuff) forward the harness's native hook JSON from stdin verbatim (`--data-binary @-`).
  - OpenCode plugin sends `{ "source": "opencode", "hook": "<type>", "theme_id": "<id>", "payload": <event> }`.
- Timeout: `curl -m 2` and `|| true`; events are best-effort and must never block or fail an agent tool call. `PermissionRequest` hooks do not emit a decision and therefore leave approvals unchanged.
- Managed-hook detection: commands contain the endpoint and both `X-FormaDeck-Source: <source>` and `X-FormaDeck-Hook: <event>` headers, so repeated apply replaces/deduplicates only FormaDeck entries.

### Freebuff theme export format (`~/.uiflow/generated/freebuff-theme.json`)

`format: "formadeck-freebuff-theme@1"`, `source: "formadeck"`, `theme: { id, name, appearance, colors: {...camelCase tokens...}, ansi: [16], typography: {...} }`, and `manifest: <full ThemeManifest>` for lossless re-import.

## (b) Test Summary

Test file: `crates/uiflow-adapters/tests/agents_golden.rs` (13 tests run and pass on Windows; one additional `#[cfg(unix)]` test for mode/symlink preservation compiles only on Unix and was not executed in this Windows environment). Fixtures live in `crates/uiflow-adapters/src/agents/fixtures/`.

| Test | What it proves |
| --- | --- |
| `claude_golden_preserves_user_hooks_and_is_idempotent` | Golden `claude_settings.jsonc` → `claude_settings.expected.jsonc`; comments and user hooks for all 5 events survive; exactly one managed hook per event; status line script generated with theme colors; 3× apply yields identical file and empty ops/diff; no managed hook for `SessionStart`. |
| `claude_adds_managed_hooks_when_user_adds_more_after_apply` | User hook appended after apply is kept; no duplicate managed hooks. |
| `codex_golden_preserves_user_hooks_and_syncs_petdex_sprite` | Golden `codex_config.toml` → `codex_config.expected.toml`; user hooks (`PreToolUse`, `Stop`, `SessionStart`), `notify`, `[tui]`, `[mcp_servers.docs]` survive; one managed hook per event; `features.hooks = true`; placeholder `pet.json` + 1536×1872 PNG generated; repeat apply is byte-identical with empty ops. |
| `codex_syncs_existing_petdex_package` | Real Petdex package in `~/.uiflow/pets/<avatar_id>/` is copied into `~/.codex/pets/uiflow-active/` with `id` rewritten to `uiflow-active` and display name/description kept. |
| `codex_rejects_bad_petdex_sheet_and_unsafe_avatar_ids_fall_back` | `../escape.png` spritesheet path rejected; `../../outside` avatar id ignored (placeholder generated, nothing escapes); wrong sprite dimensions rejected. |
| `gemini_golden_preserves_user_hooks_and_custom_themes` | Golden `gemini_settings.jsonc` → `gemini_settings.expected.jsonc`; user hooks and `MyCustomTheme` survive; FormaDeck custom theme + `ui.theme` set; one managed hook per lifecycle event; repeat apply identical. |
| `opencode_patches_theme_and_generates_plugin` | JSONC comment + trailing comma preserved; `theme` patched; custom theme JSON + `uiflow-bridge.ts` generated with endpoint/token/Authorization; repeat apply no-op; reset removes only managed files/theme key. |
| `freebuff_exports_theme_hooks_and_pty_guide` | Theme export, hooks file (strict `type`/`command`/`timeout` handler keys, endpoint + token path), and guide with Desktop instructions + CLI PTY fallback; repeat apply no-op; reset deletes exports. |
| `duplicate_or_stale_managed_hooks_are_updated_in_place` | Pre-existing legacy FormaDeck hooks and duplicate managed entries in Claude and Codex configs are de-duplicated to exactly one current hook, keeping user hooks and unrelated keys. |
| `write_path_preserves_unix_mode_and_symlink` (`cfg(unix)`) | A symlinked Claude settings file stays a symlink, the target is updated, and a `0600` mode is preserved across apply and reset. |
| `register_exposes_five_agent_adapters_with_detection` | `register()` returns 5 `TargetKind::Agent` adapters with expected ids; `AdapterBundle::discover_all().agents.len() == 5`; `detect()` flips false→true when each config directory appears. |
| `malformed_configs_are_rejected_without_overwrite` | Invalid JSONC/TOML and wrong `hooks` shape return errors and leave files byte-identical with no generated artifacts. |
| `claude_creates_settings_from_scratch_and_reset_keeps_user_hooks` | Fresh install writes config + script with `backup_required = false`; reset removes managed values and script. |
| `reset_cleans_managed_entries_but_keeps_user_config` | Reset on Claude/Codex/Gemini keeps all user hooks/keys/custom themes, removes every managed hook, removes Codex pet dir. |

Verify command (run from repo root, both green):

```bash
cargo test -p uiflow-adapters --test 'agents*' && cargo clippy -p uiflow-adapters -- -D warnings
```

Result on Windows: 13 passed, 0 failed; clippy exit 0 with zero rustc warnings from `src/agents/**` (cargo prints manifest warnings for `portable-pty` and `tracing` because Agent B's adapters also use those shared dependencies). `cargo clippy -p uiflow-adapters --all-targets -- -D warnings` is not green in the shared working tree because Agent B's in-progress `src/terminals/**` tests currently do not compile under test cfg; this is outside Agent C's owned paths. Golden fixtures can be regenerated after intentional changes with `UIFLOW_UPDATE_GOLDENS=1 cargo test -p uiflow-adapters --test agents_golden`.

## (c) NEON_INTEGRATION_NOTES

- **Shared manifest edit (`crates/uiflow-adapters/Cargo.toml`)**: enabled the `cst` feature on the already-approved workspace dependency: `jsonc-parser = { workspace = true, features = ["cst"] }`. This is required for format-preserving JSONC edits (`jsonc_parser::cst`). No new crates and no `uiflow-core`/`schemas`/root `Cargo.toml` changes. Agent B can share the same CST feature if its patchers need it.
- **`Cargo.lock`**: not modified by this branch (the `cst` feature adds no packages). Any lock changes in the shared working tree come from other agents' crates.
- **`uiflow-core` helpers used**: `hex_decode`, `sha256_hex`, `ThemeManifest::validate`. To avoid new dependencies, the following local helpers exist in `src/agents/` and may be promoted to `uiflow-core` later if useful: `common::preview_diff` (line LCS preview diff), `png::render_petdex_spritesheet` (pure-Rust 4-bit palette PNG encoder), `jsonc::JsoncDocument` (CST-preserving hook merge).
- **Agent E (`uiflow-control`)**: implement `POST /v1/event` on `127.0.0.1:17777` with bearer auth using `~/.uiflow/state/token` and normalize events using `X-FormaDeck-Source` / `X-FormaDeck-Hook` headers as described above. Harness payloads are heterogeneous (Claude/Codex/Gemini/Freebuff stdin JSON, OpenCode envelope). Hooks are best-effort and may arrive with no control plane running.
- **Agent H (`uiflow-app`)**: call `agents::register()` or `AdapterBundle::discover_all().agents` and invoke `TargetAdapter::apply_theme`/`reset`. Surface `PatchPlan.preview_diff` in CLI output so the binary sprite sync line is visible. The Freebuff CLI fallback requires a PTY runner (`formadeck run --pty -- freebuff`) that streams normalized events to `/v1/event`; this is documented in `~/.uiflow/generated/freebuff-hooks.md` but the PTY runner itself belongs to the app/terminal work, not this crate.
- **Agent G (`uiflow-studio`)**: display `PatchPlan.ops` (`ReplaceFile` contents) and `preview_diff`; `backup_required` tells the UI whether an existing file was modified.
- **Codex pets**: default output is a generated valid 1536×1872 8×9 placeholder (`spritesheet.png`, `frame {192,208,8,9}`, `spriteVersionNumber: 1`). Real Petdex packages are picked up from `~/.uiflow/pets/<avatar_id>/` or `~/.petdex/pets/<avatar_id>/` (or `CodexAdapter::with_petdex_source`); PNG sheets must be 1536×1872. `avatar_id` is sanitized to a single path component.
- **Write path**: `common::write_bytes_atomic` follows symlinks (up to 8 hops) to the link target and preserves existing Unix permission bits; new files use `0644` (`0755` for executable scripts). Binary Petdex WebP sources are copied without dimension validation (PNG sources are checked for 1536x1872).
- **Freebuff**: the adapter does not edit `~/.agents/hooks.json` directly because Freebuff Desktop requires explicit per-hook user approval in Settings. Generated hooks include `SessionStart`/`UserPromptSubmit`/`Stop` for forward compatibility, but Freebuff Desktop currently runs only `PreToolUse` and `PostToolUse`; the Freebuff CLI has no hook runner (PTY fallback).
- **Traits not in this BUILD scope**: `EventSource` and `SkillCompiler` (listed in the Agent C row of `CONTRACTS.md`) were not part of this branch's BUILD list. Agent events reach the engine through the `/v1/event` HTTP bridge wired here. No `unsafe`, no `unwrap()` in library code, and no shell execution of generated hooks or user packs.
- **Claude Code theme value**: Claude settings receive `"theme": "formadeck-<id>"` plus the generated `statusLine` script. If a Claude Code release only accepts built-in theme names, the `statusLine` script still renders FormaDeck colors; `theme` is the documented FormaDeck-managed label used for reset detection.
