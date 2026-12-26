# Agent J — Patcher / Adapter / Overlay Safety & Perf Audit

Branch: `fix/w2-patcher-perf-audit`

Scope audited: `crates/uiflow-engine/src/patcher`, `crates/uiflow-adapters`, `crates/uiflow-overlay`.

## Invariant audit results

1. **Config mutation safety / comment preservation**
   - `uiflow-engine/src/patcher` (`atomic.rs`, `transaction.rs`, `jsonc.rs`, `toml.rs`, `markers.rs`, `managed.rs`): reviewed; WAL journal, backups, atomic rename, JSONC/TOML comment preservation and rollback paths are sound. No engine edits were needed.
   - **Fixed** in adapters: `terminals/patchkit.rs::apply_file_patch` and the `reset_sync` paths of Ghostty, Kitty, WezTerm, Neovim and Windows Terminal wrote directly with `fs::write` (truncate-in-place, no Windows lock retry, broke symlinks and Unix modes).
   - Added `patchkit::write_file_atomic`: follows symlinks (up to 8 hops), preserves existing Unix mode, writes a sibling temp file, `fsync`s it, renames with retry/backoff on transient Windows errors (5 / 32 / 33 + Interrupted), `fsync`s the parent directory on Unix, and removes the temp file on failure.
   - **Fixed** in `agents/common.rs::write_bytes_atomic`: temp file is now `fsync`ed, rename uses the same Windows retry/backoff, and the old non-atomic in-place overwrite fallback was removed (on persistent failure the previous config stays intact). Parent directory is fsynced on Unix.
   - **Fixed** in `agents/jsonc.rs`: when a stale/duplicate managed hook existed, `merge_managed_hooks` rewrote the whole event array with `set_value`, dropping comments inside it. `merge_managed_hooks` now updates the first managed handler in place, removes duplicate managed handlers, and drops emptied groups without touching sibling groups/comments/whitespace. `remove_managed_hooks` now removes only managed handlers/groups via the CST instead of rewriting each event array.

2. **Hook merge vs overwrite (Claude Code, Codex CLI, Gemini CLI)**
   - Existing user hooks/groups/matchers and comments are preserved; managed handlers are identified by `X-FormaDeck-Source` / `X-FormaDeck-Hook` headers and replaced/deduplicated in place, or appended if absent. Verified by existing golden tests plus new comment-preservation unit tests. No overwrite bug found in Codex/Gemini adapters.

3. **Platform paths / locks / Linux guards**
   - Windows Terminal Store vs Unpackaged detection and variant selection: correct, covered by existing tests. Direct reset write now goes through the atomic retrying writer.
   - Windows file-lock retry: added to both adapter atomic writers (see item 1).
   - macOS XDG vs Application Support paths: correct (VSCode family/iTerm2 use Application Support; Ghostty/Neovim/Zed/WezTerm use XDG `.config`).
   - **Fixed** in `uiflow-overlay/src/platform/linux.rs`:
     - `LayerShellConfig::plan_for(Some(card))` returned `input_region: None` when the default `click_through_input` flag was `true`, so the escalation card got `click_through: false` but no Wayland input region. It now always returns the supplied card region as `input_region`.
     - `set_click_through(window, false)` on Linux only called `set_cursor_hittest(true)` and never reset a previous X11 empty input shape, leaving the window click-through on X11. It now applies a full-window X11 input-shape rectangle before the winit fallback.

4. **Overlay memory / frames / suspended timers**
   - Zero-idle suspend behavior (`PowerManager`, `CompanionController::render_next`, `about_to_wait`) was verified by existing tests: no timers/deadlines while suspended.
   - **Fixed** in `uiflow-overlay/src/app.rs`: render/present errors left the expired deadline in place, so `about_to_wait` immediately requested another redraw in a tight failure loop. Errors now schedule a 500 ms retry via `defer_after_frame_error`.
   - **Fixed** in `uiflow-overlay/src/renderers/animated_frames.rs`: removed the per-frame `Vec` allocation in `frame_index_for_elapsed` by computing PingPong sequence positions arithmetically (`sequence_len` / `sequence_frame`).
   - Not changed (reported for Neon review): decoded frames are still retained uncompressed at target size for the lifetime of the loaded avatar (bounded by the asset, no growth/leak across loads because loaders replace the frame list); APNG decoding may hold transient canvas clones for dispose-op 2.

## (a) Public entrypoints / constructors for Wave 2

### `uiflow-adapters`
- `patchkit::write_file_atomic(path: &Path, bytes: &[u8]) -> CoreResult<()>` — new public helper; use this for any adapter-side config/artifact write.
- Existing adapter plan/apply/reset APIs are unchanged:
  - `terminals::patchkit::{apply_ops, apply_file_patch, apply_file_patch_set, preview_diff}`
  - `ClaudeCodeAdapter`, `CodexAdapter`, `GeminiAdapter`, `OpencodeAdapter`, `FreebuffAdapter`
  - `GhosttyAdapter`, `KittyAdapter`, `WezTermAdapter`, `WindowsTerminalAdapter`, `NeovimAdapter`
  - `TargetAdapter::{plan, apply_theme, reset}` signatures unchanged.
- `agents::common::write_bytes_atomic` remains crate-private.

### `uiflow-overlay`
- `platform::linux::{LayerShellConfig::plan_for, set_click_through}` semantics corrected; public signatures unchanged.
- `AnimatedFramesRenderer::{new, from_frames, set_webp_decoder, frame_count, loop_mode, container}` unchanged.
- `OverlayRuntime`, `OverlayHandle`, `OverlayCommand`, `CompanionController`, `PowerManager`, `OverlayWindowConfig` unchanged.

### `uiflow-engine`
- No public API changes. Existing `ConfigPatcher`, `JsoncPatcher`, `TomlPatcher`, `MarkerBlock`, `ManagedFile` remain the WAL/backup entrypoints.

## (b) Test summary

- `cargo test --workspace` — all workspace tests pass.
- `cargo clippy --workspace --all-targets -- -D warnings` — clean for all crates (only pre-existing cargo unused-dependency manifest warnings in `uiflow-adapters` / `uiflow-app` Cargo.toml, outside this branch's owned edits).
- Added regression tests:
  - `terminals::patchkit::tests::atomic_write_replaces_content_without_temp_leftovers`
  - `terminals::patchkit::tests::atomic_write_follows_symlink_and_preserves_mode` (`cfg(unix)`)
  - `agents::jsonc::tests::merge_updates_stale_managed_hook_without_dropping_array_comments`
  - `agents::jsonc::tests::remove_drops_only_managed_hooks_and_keeps_comments`
  - `platform::linux::tests::layer_shell_plan_defaults_to_overlay_click_through` extended to assert default click-through config still supplies `input_region` for an active card.

## (c) NEON_INTEGRATION_NOTES

- Adapter writes are now atomic, symlink-safe, permission-preserving and retry on Windows locks, but adapter `apply_theme`/`reset_sync` paths do **not** create a per-transaction WAL journal or `backups/<tx>/` snapshot like `ConfigPatcher`. Wave 2 callers that need full WAL+backup semantics for adapter-mediated config writes should either route those file operations through `uiflow_engine::ConfigPatcher::apply_transaction` or have adapters emit `FilePatchSet`s for the app layer to commit transactionally. Decision needed from Neon before adding a heavier `uiflow-engine` dependency to `uiflow-adapters`.
- `uiflow-overlay` still retains decoded animation frames uncompressed in memory (`Vec<RgbaImage>` in `AnimatedFramesRenderer`). Consider a frame-count/size budget or on-demand decoding if large avatars become a memory concern.
- No new dependencies were added; `crates/uiflow-adapters/src/lib.rs` was not edited.
