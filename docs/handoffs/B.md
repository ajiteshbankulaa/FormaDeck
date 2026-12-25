# Agent B Handoff — Terminals & Editors (`feat/w1-adapters-term-ed`)

Wave 1 Agent B delivers 11 pure `TargetAdapter` implementations (6 terminals + 5 editors) that plan format-preserving configuration patches. **Planning never mutates user files.** Every adapter exposes `plan(&theme) -> CoreResult<FilePatchSet>` and implements the frozen `uiflow_core::TargetAdapter` trait.

## (a) Public Entrypoints & Constructors for Wave 2 (`uiflow-app`, `uiflow-studio`)

### Module registration
- `uiflow_adapters::terminals::register() -> Vec<Arc<dyn TargetAdapter>>` — 6 adapters:
  - `terminal.ghostty` (`GhosttyAdapter`)
  - `terminal.wezterm` (`WezTermAdapter`)
  - `terminal.kitty` (`KittyAdapter`)
  - `terminal.alacritty` (`AlacrittyAdapter`)
  - `terminal.windows-terminal` (`WindowsTerminalAdapter`)
  - `terminal.iterm2` (`Iterm2Adapter`)
- `uiflow_adapters::editors::register() -> Vec<Arc<dyn TargetAdapter>>` — 5 adapters:
  - `editor.vscode` (`VSCodeFamilyAdapter` with `VSCodeBrand::VsCode`)
  - `editor.cursor` (`VSCodeFamilyAdapter` with `VSCodeBrand::Cursor`)
  - `editor.windsurf` (`VSCodeFamilyAdapter` with `VSCodeBrand::Windsurf`)
  - `editor.zed` (`ZedAdapter`)
  - `editor.neovim` (`NeovimAdapter`)

`AdapterBundle::discover_all()` now returns 6 terminal + 5 editor adapters (plus Agent C's agents).

### Multi-file patch API (`terminals::patchkit`)
The frozen `TargetAdapter::apply_theme` returns a single `PatchPlan` (one `target_path`). Multi-file targets (managed configs, shaders, theme extensions, dynamic profiles) need the richer plan types:

```rust
use uiflow_adapters::terminals::patchkit::{
    apply_file_patch, apply_file_patch_set, apply_ops, ConfigFormat, EnvDirs, FilePatch,
    FilePatchSet, Platform,
};

let set: FilePatchSet = adapter.plan(&theme)?;      // read-only planning
let primary: uiflow_core::PatchPlan = set.primary_plan()?; // what apply_theme() returns
let preview: String = set.combined_preview_diff();  // all files
// Honor each file's `backup_required` flag before writing (create a backup).
apply_file_patch_set(&set)?;                        // writes artifacts, then primary
```

- `FilePatch { path, format: ConfigFormat::{Text, Jsonc, Toml}, backup_required, ops: Vec<PatchOp>, preview_diff }`
- `FilePatchSet { adapter_id, primary, artifacts }` with `all_files()`, `primary_plan()`, `combined_preview_diff()`
- `apply_ops(format, current, &ops) -> CoreResult<String>` for in-memory patching
- `apply_file_patch(&FilePatch)` / `apply_file_patch_set(&FilePatchSet)` for disk writes (no implicit backup; caller checks `backup_required`)
- `env_dirs_from_env() -> EnvDirs { home, config_home, app_data, local_app_data, platform }`
- `TargetAdapter::apply_theme` returns `set.primary_plan()` (the user-facing config). Use `plan()` + `apply_file_patch_set()` to also write shaders/modules/theme files.
- `TargetAdapter::detect()` only checks path existence; `TargetAdapter::reset()` removes FormaDeck-owned artifacts and marker blocks (or leaves user settings intact where they are patched in place).

### Adapter constructors (explicit paths for tests / Studio previews, plus env defaults)
All adapters provide `new(explicit paths…)`, `from_env()`, and `from_env_dirs(&EnvDirs)`.

| Adapter | Constructor fields | Default path helpers |
| --- | --- | --- |
| `GhosttyAdapter` | `new(user_config_path, managed_dir)` | `ghostty::{default_user_config_path, default_managed_dir}` — macOS `~/Library/Application Support/com.mitchellh.ghostty/config`, else `$XDG_CONFIG_HOME/ghostty/config`; managed `$XDG_CONFIG_HOME/formadeck/ghostty/{ghostty.conf,uiflow.glsl}` |
| `WezTermAdapter` | `new(config_path, module_path)` | `wezterm::{default_config_path, default_module_path}` — `$XDG_CONFIG_HOME/wezterm/{wezterm.lua,uiflow.lua}` |
| `KittyAdapter` | `new(user_config_path, managed_conf_path)` | `kitty::{default_user_config_path, default_managed_conf_path}` — `kitty/kitty.conf` includes `formadeck/kitty/kitty.conf`; `live_reload_argv()`, `LIVE_RELOAD_SIGNAL = "SIGUSR1"`, `send_live_reload()` (Unix only, runs `pkill -USR1 kitty`) |
| `AlacrittyAdapter` | `new(config_path)` | `alacritty::default_config_path` — `$XDG_CONFIG_HOME/alacritty/alacritty.toml` |
| `WindowsTerminalAdapter` | `new(settings_path, managed_dir)`, `store(&EnvDirs)`, `unpackaged(&EnvDirs)` | `windows_terminal::{store_settings_path, unpackaged_settings_path, detect_settings_path, default_managed_dir}` — Store (`Packages/Microsoft.WindowsTerminal_8wekyb3d8bbwe/LocalState/settings.json`) + Unpackaged (`Microsoft/Windows Terminal/settings.json`); HLSL at `<managed_dir>/uiflow.hlsl` |
| `Iterm2Adapter` | `new(profile_path)` | `iterm2::{default_profile_path, default_support_dir, preferences_plist_path}` — `~/Library/Application Support/iTerm2/DynamicProfiles/uiflow.json`; the binary `com.googlecode.iterm2.plist` is never read or written |
| `VSCodeFamilyAdapter` | `new(brand, settings_path, extensions_dir)`, `from_env(brand)` | `vscode_family::{default_settings_path, default_extensions_dir}` — per-brand `Code`/`Cursor`/`Windsurf` settings; `~/.vscode|.cursor|.windsurf/extensions`; live extension folder `formadeck.uiflow-theme-1.0.0` |
| `ZedAdapter` | `new(settings_path, themes_dir)` | `zed::{default_settings_path, default_themes_dir}` — `$XDG_CONFIG_HOME/zed/settings.json` + `zed/themes/uiflow.json` (Windows `%APPDATA%\Zed`) |
| `NeovimAdapter` | `new(init_path, generated_path)` | `neovim::{default_init_path, default_generated_path}` — `$XDG_CONFIG_HOME/nvim/init.lua` (Windows `%LOCALAPPDATA%\nvim\init.lua`) + `~/.uiflow/generated/neovim.lua` |

### Per-target behavior summary
- **Ghostty**: managed `ghostty.conf` (palette 0–15, cursor/cursor-text, selection, font, cursor style/blink, opacity, padding, scrollback, `adjust-cell-height`, `custom-shader`), generated GLSL shader (ShaderToy `mainImage` with uniform constants), user config gets idempotent marker block with `config-file = ?<managed ghostty.conf>`.
- **WezTerm**: managed `uiflow.lua` module (colors, cursor, tab bar, font, opacity, padding, scrollback, `M.apply(config)`). User `wezterm.lua` gets an idempotent marker block immediately before a trailing `return <var>` that runs `pcall(require, "uiflow")` and merges the theme with `<var> = __uiflow.apply(<var>)`; for configs with other return shapes (for example inline `return { ... }`) it falls back to a top-of-file marker containing `pcall(require, "uiflow")`.
- **Kitty**: managed `kitty.conf` (foreground/background/selection/cursor/palette/font/cursor_shape/cursor_blink_interval/background_opacity/window_padding_width/scrollback/ligatures), user `kitty.conf` gets marker block with `include <managed kitty.conf>`. `window_padding_width` uses one value when x == y, otherwise `vertical horizontal` (e.g. `8 10`). Live reload via Unix `SIGUSR1` (`send_live_reload`; not called by planning or apply).
- **Alacritty**: `toml_edit` `SetKey` ops only (`colors.primary`, `colors.cursor`, `colors.selection`, `colors.normal.*`, `colors.bright.*`, `font.normal.family`, `font.size`, `cursor.style.{shape,blinking}`, `window.{opacity,padding.{x,y}}`, `scrolling.history`). Comments and unrelated settings are preserved.
- **Windows Terminal**: JSONC `SetKey` ops for `schemes[name=FormaDeck]` + `profiles.defaults` (`colorScheme`, `font.face`, `font.size`, `opacity`, `padding`, `cursorShape`, `cursorColor`, `["experimental.pixelShaderPath"]`), plus generated HLSL shader (`cbuffer PixelShaderSettings`, `float4 main(float4 pos : SV_POSITION, float2 tex : TEXCOORD) : SV_TARGET`). When the theme has no enabled shader pass, the plan emits a `RemoveKey` op for `profiles.defaults["experimental.pixelShaderPath"]` and no shader artifact. Header comments, existing schemes, trailing commas and trailing comments are preserved.
- **iTerm2**: FormaDeck-owned Dynamic Profile JSON (`Profiles[0].Name = "FormaDeck"`, deterministic UUID `Guid` from theme id, all 16 ANSI colors, cursor/blink, ligatures, transparency, scrollback, fonts).
- **VS Code / Cursor / Windsurf**: shared parameterized adapter writes extension (`package.json`, `extension.js` live watcher, `themes/uiflow-color-theme.json`) and JSONC `settings.json` ops using **flat dotted keys** (`workbench.colorTheme`, `workbench.activityBar.location`, `workbench.sideBar.location`, `workbench.panel.defaultLocation`, `window.commandCenter`, `window.density.editorTabHeight`, `workbench.tree.indent`, `editor.fontFamily/fontSize/lineHeight/fontLigatures/tabSize/cursorStyle/minimap.enabled/wordWrap/padding.top`, `terminal.integrated.*`).
- **Zed**: JSONC `settings.json` ops (`theme`, `ui_font_*`, `buffer_font_*`, `buffer_line_height: { "custom": <line_height> }`, `buffer_font_features.liga`, `tab_size`, `cursor_shape`, `minimap.show`, `soft_wrap`, `project_panel/outline_panel/collaboration_panel/terminal.dock`, `status_bar.show`, `tab_bar.show`, `toolbar.breadcrumbs`) + generated theme family `themes/uiflow.json` (v0.2.0 schema, style keys, players, syntax).
- **Neovim**: generated `~/.uiflow/generated/neovim.lua` (termguicolors, background, guifont, tab/indent/wrap, signcolumn, statusline, tabline, cmdheight, split directions, guicursor, 16 `terminal_color_*`, highlight groups, `vim.g.colors_name = "formadeck"`), `init.lua` marker block registers `package.preload["uiflow"]` -> `dofile(generated)` then `pcall(require, "uiflow")`.

### Ergonomics mapping (layout / toolbar / density)
- Density (`ergonomics.chat.density`):
  - VS Code family: Compact -> `activityBar.location = "top"`, `editorTabHeight = "compact"`, `commandCenter = false`, `tree.indent = 8`; Comfortable -> `"default"`, `"default"`, `true`, `12`; Spacious -> `"default"`, `"default"`, `true`, `16`. `sideBar.location = "left"`, `panel.defaultLocation = "bottom"` always synced.
  - Zed: `toolbar.breadcrumbs` true except Compact; panels docked (`project_panel`/`outline_panel` left, `collaboration_panel` right, `terminal` bottom), `status_bar.show`, `tab_bar.show`.
  - Neovim: `showtabline` (Compact 1, else 2), `cmdheight` (Spacious 2, else 1), `laststatus = 2`, `splitright/splitbelow = true`, `signcolumn = "yes"`.
- Cursor styles: theme editor `line/block/underline` -> VS Code `line/block/underline`, Zed `bar/block/underline`, Neovim `guicursor` `ver25/block/hor20`; terminal `bar/block/underline` -> WezTerm `*Bar/*Block/*Underline`, Kitty `beam/block/underline`, Alacritty `Beam/Block/Underline`, Ghostty `bar/block/underline`, WT `bar/filledBox/underscore`, iTerm2 Cursor Type `1/2/0`.
- Appearance: VS Code `vs-dark/vs/hc-black`; Zed `dark/light`; Neovim background `dark/light`.

### Reset semantics
- Removes FormaDeck-owned files: Ghostty managed conf + shader; WezTerm `uiflow.lua`; Kitty managed conf; Windows Terminal HLSL shader; iTerm2 `uiflow.json`; VS Code-family extension folder; Zed `themes/uiflow.json`; Neovim generated lua.
- Strips the managed marker block from Ghostty/WezTerm/Kitty/Neovim user configs while leaving all other lines untouched.
- Windows Terminal reset also removes `profiles.defaults["experimental.pixelShaderPath"]` from `settings.json` and keeps all other settings.
- Leaves other in-place patched settings (`alacritty.toml`, VS Code family `settings.json`, Zed `settings.json`) untouched because prior user values are not stored; Wave 2 should restore from its own backup when `backup_required` was honored.

## (b) Test Summary

Commands (both green):

```bash
cargo test -p uiflow-adapters --test 'term_ed*'
cargo clippy -p uiflow-adapters -- -D warnings
```

- `tests/term_ed_golden.rs` — 11 golden fixture tests (one per target) with inline comment-rich fixtures: exact golden output comparison, comment/setting preservation, idempotency (second plan has zero ops across all files and second apply is byte-identical), plus generated artifact assertions (GLSL/HLSL shaders, VS Code-family extension + color theme, Zed theme family, iTerm2 profile fields + binary plist untouched, Neovim generated Lua).
- `tests/term_ed_terminals.rs` — 8 tests: registration/counts, default paths for macOS/XDG/Windows, Windows Terminal Store/Unpackaged detection priority, Kitty `SIGUSR1` argv contract, trait `apply_theme` == `plan().primary_plan()` + `detect()` behavior for all 6 terminals, fresh-file creation (WezTerm/Alacritty), Windows Terminal shader-disable cleanup, reset cleanup.
- `tests/term_ed_editors.rs` — 7 tests: registration, VS Code-family paths across brands/platforms, Zed/Neovim paths, VS Code-family density/layout/appearance + reset, Zed density/layout + reset, Neovim ergonomics + reset, missing-file creation, trait `apply_theme`/`detect`.
- `terminals::patchkit` unit tests (9): marker round-trip/shebang, JSONC comment preservation, inline object/nested creation, named array upsert, key removal, empty JSONC/TOML creation, TOML comment preservation, color helpers.
- `cargo test -p uiflow-adapters --lib` passes; `cargo clippy -p uiflow-adapters --all-targets -- -D warnings` passes.
- Total: 35 tests (9 unit + 11 golden + 8 terminals + 7 editors).
- No new dependencies added; `Cargo.toml`, root `Cargo.toml`, `Cargo.lock`, `uiflow-core`, `schemas/`, `uiflow-adapters/src/lib.rs`, `src/agents/**`, and `src/patchers/**` were not modified by this agent.

## (c) NEON_INTEGRATION_NOTES

- **`patchers` module untouched**: `crates/uiflow-adapters/src/patchers/mod.rs` was outside this task's owned paths, so `patchers::register()` still returns an empty list. The reusable format-preserving appliers live in `uiflow_adapters::terminals::patchkit` (`apply_ops`, `apply_jsonc_ops`, `apply_toml_ops`, `apply_file_patch`, `apply_file_patch_set`). Wave 2 can call `patchkit` directly or move/wrap these helpers into `patchers` with `ConfigPatcher` implementations later.
- **JSONC path syntax** used by `PatchOp::SetKey`/`RemoveKey` and supported by `patchkit::apply_jsonc_ops`:
  - `key.subkey` — nested objects (e.g. `profiles.defaults.font.face` for Windows Terminal, Zed settings);
  - `["literal.dotted.key"]` — flat literal key (e.g. `["editor.fontFamily"]` for VS Code settings, `profiles.defaults["experimental.pixelShaderPath"]`);
  - `[0]` — array index;
  - `[name=FormaDeck]` — find-or-append object in an array by its `name` property (used for Windows Terminal `schemes[]`).
  - Comment preservation is surgical (value-range replacement / property insertion); unrelated text is byte-preserved; existing files are parsed first and invalid JSONC returns `CoreError::Validation`.
- **TOML** ops are dotted paths applied with `toml_edit`, preserving key/value decor and inline comments. Newly created parent tables are implicit so only leaf tables get headers.
- **Marker blocks** use tags `>>> formadeck managed >>>` and `<<< formadeck managed <<<` with the target's comment prefix (`#` for Ghostty/Kitty, `--` for Lua). Wave 2/Studio can detect ownership by searching for these tags.
- **WezTerm merge**: for the common trailing `return <var>` config the marker block contains `pcall(require, "uiflow")`, checks the result, and applies `<var> = __uiflow.apply(<var>)` before the return. The fallback marker for other return shapes only contains `pcall(require, "uiflow")`; those configs must call `require("uiflow").apply(config)` themselves.
- **Neovim module resolution**: `init.lua` marker inserts `package.preload["uiflow"] = function() return dofile("<abs path>") end` immediately before `pcall(require, "uiflow")` so `require("uiflow")` resolves to `~/.uiflow/generated/neovim.lua` without runtimepath changes.
- **Windows Terminal pixel shader key**: stored as the flat literal key `"experimental.pixelShaderPath"` inside `profiles.defaults` (Windows Terminal requires the dot in the key name).
- **No `unsafe`**, no `unwrap()` in library code, no shell execution of pack content. Kitty `send_live_reload` spawns fixed argv `pkill -USR1 kitty` only on Unix when explicitly invoked by the app; it is never called by planning, applying, or tests.
- **Theme validation**: every `plan()` calls `ThemeManifest::validate()` and returns `CoreError::Validation` for out-of-range values or invalid hex colors.
