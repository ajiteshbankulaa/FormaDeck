# Agent G — Wave 2 handoff: `uiflowd` daemon, `uiflow` CLI, headless container

Branch: `feat/w2-daemon-cli`
Owned paths touched: `crates/uiflow-app/**`, `deploy/**`, `docs/handoffs/G.md` (plus the `uiflow-app` dependency edges in `Cargo.lock`; root `Cargo.toml` untouched).

## What shipped

| Deliverable | Location |
| --- | --- |
| Daemon binary `uiflowd` (headless + optional desktop overlay) | `crates/uiflow-app/src/bin/uiflowd.rs` |
| CLI binary `uiflow` (clap v4) | `crates/uiflow-app/src/main.rs`, `crates/uiflow-app/src/cli.rs` |
| Daemon orchestration (IPC, control API, policy gate, workflow runner, watcher, overlay bridge) | `crates/uiflow-app/src/daemon.rs` |
| Local JSON-RPC IPC (Unix domain socket / Windows named pipe) | `crates/uiflow-app/src/ipc/{mod.rs,unix.rs,windows.rs}` |
| Apply / diff / undo engine glue | `crates/uiflow-app/src/apply.rs` |
| Policy gate (fail-closed Ed25519 org policy) | `crates/uiflow-app/src/policy.rs` |
| Self-write FS suppression + polling watcher | `crates/uiflow-app/src/watcher.rs` |
| Tray menu model + actions | `crates/uiflow-app/src/tray.rs` |
| State files (`state/*.json`, apply sidecars) | `crates/uiflow-app/src/state.rs` |
| Packs, hub, encrypted export, modes, doctor, paths, logging | `crates/uiflow-app/src/{packs,hub,export,modes,doctor,paths,logging}.rs` |
| Multi-stage distroless image running `uiflowd --headless` | `deploy/Dockerfile.headless` |
| End-to-end CLI/daemon tests | `crates/uiflow-app/tests/cli_flow.rs` |

Cargo features in `crates/uiflow-app/Cargo.toml`:

- `default = ["desktop"]`, `desktop = ["dep:uiflow-overlay"]`, `uiflow-overlay` optional.
- `cargo check -p uiflow-app --no-default-features --all-targets` builds both binaries with zero GUI/tray/overlay dependencies (verified).
- New direct dependencies: `serde` (workspace), `ureq = { version = "3", default-features = false, features = ["rustls"] }`. `Cargo.lock` only gains those two edges on the `uiflow-app` package.

`uiflow` subcommands: `doctor`, `diff <pack>`, `apply <pack> [--dry-run] [--headless] [--policy <url|path>]`, `undo [tx-id]`, `mode <name>`, `skills sync [--target <agent>]... [--allow-modified-overwrite]`, `hub search <query>`, `hub install <pkg> [--version <v>]`, `hub import <path>`, `mcp serve`, `emit <state>`, `wrap -- <cmd...>`, `audit verify [--path <file>]`, `export --encrypted [--output <path>] [--passphrase-env <ENV>]`, `daemon start [--headless] [--policy <url|path>] [--control-addr <addr>] [--no-watch]`, `daemon stop`, `daemon status`. Global flags: `--json`, `--home <DIR>`.

## (a) Public entrypoints and constructors (Wave 2)

Everything below is exported from the `uiflow_app` library crate (`crates/uiflow-app/src/lib.rs`).

### `uiflow_app::paths`

- `AppPaths::{new, discover}`; accessors `uiflow_home`, `user_home`, `state_dir`, `audit_dir`, `audit_ledger`, `token_path`, `admin_token_path`, `daemon_state_file`, `active_pack_file`, `workspace_state_file`, `offline_events_file`, `socket_path`, `policy_file`, `trust_file`, `packs_dir`, `themes_dir`, `workflows_dir`, `avatars_dir`, `exports_dir`, `backups_dir`, `agent_backups_dir`, `applies_dir`, `staging_dir`, `daemon_default_endpoint`.
- `RuntimeEnv::{discover, new, for_home}` (fields: `paths`, `adapter_dirs: EnvDirs`, `bundled_packs_dir`, `endpoint`, `control_addr`).
- Free functions: `user_home`, `absolutize`, `adapter_env_dirs_for_home`, `normalize_endpoint`, `default_endpoint_for`.
- Constants: `IPC_SOCKET_FILE = "uiflowd.sock"`, `PIPE_NAME_PREFIX = \\.\pipe\formadeck-uiflowd-`, `DEFAULT_CONTROL_FALLBACK = "127.0.0.1:17777"`.

### `uiflow_app::policy`

- `PolicySource::{parse, label, load}`, `resolve_policy_source(explicit, paths)`, `pinned_key_from_env()`.
- `PolicyGate::{oss_default, from_evaluator, from_text, load, load_resolved, is_configured, source_label, load_error, active_policy, audit_required, evaluator, evaluate_action, require_allow, summary}`; implements `uiflow_core::PolicyEvaluator` (usable by `WorkflowRunner::with_policy`).
- Constants: `ENV_POLICY = "UIFLOW_POLICY"`, `ENV_POLICY_URL = "UIFLOW_POLICY_URL"`, `ENV_POLICY_PUBLIC_KEY = "UIFLOW_POLICY_PUBLIC_KEY"`, `MAX_POLICY_BYTES`.
- Resolution precedence: explicit `--policy` > `UIFLOW_POLICY` > `UIFLOW_POLICY_URL` > `<uiflow_home>/policy/org-policy.json`. Optional public-key pin via `UIFLOW_POLICY_PUBLIC_KEY`. Any configured source that fails to load/verify produces `state: "load_failed"` and **fails closed** (all governed actions denied). When nothing is configured the OSS default applies (L1/L2 allow, L3 escalate).
- Governed target labels: `theme.apply` → `terminal` / `editor` / `agent` (L1); `mode.switch` → `workflow:<id>` (L2); shim execution → L3.

### `uiflow_app::apply`

- `ApplyOptions { dry_run, headless }`, `ApplyReport`, `TargetApplyReport`, `UndoReport`.
- `apply_pack(env, pack_spec, &options)` / `apply_pack_with(env, pack_spec, &options, &gate, &audit, &patcher, &actor)`.
- `diff_pack(env, pack_spec)` / `diff_pack_with(env, pack_spec, &gate)`.
- `undo_transaction(env, Option<&AuditService>, &actor, Option<&str> tx_id)`.
- `watch_paths_for_theme(env, &theme)`, `cli_actor()`, `daemon_actor()`, `display_path`, `resolve_display_path`, `MAX_AGENT_SNAPSHOT_FILE_BYTES`.
- Semantics: policy preflight over every detected target before any write (all-or-nothing; `Deny` entries audited). Terminals/editors: `plan(&theme)` → final bytes → one WAL `ConfigPatcher::apply_transaction` together with `state/active-pack.json`. Agents: snapshotted in memory first (`state/applies/<tx_id>.json` + `backups/agent-applies/<tx_id>/<sha>.bak`), compensated on failure, restored on undo only if `post_sha256` still matches. `state/workspace.json` is written outside the WAL (the daemon updates it legitimately) and its pre-apply bytes live in the sidecar so undo restores it exactly. Re-applying the active, unchanged pack is a no-op (`changed:false`, no tx). `--headless` skips detected agent targets (`status:"skipped"`). `--dry-run` writes nothing, reports `changed` = any detected target `would_apply`, and does not fail on denied targets. Pack content is data only — no shell/hook/shim is executed.

### `uiflow_app::modes`

- `switch_mode(env, &gate, &audit, &actor, mode)` → JSON (`pack_id, workflow_id, mode_id, mode_label, from, theme_id, avatar_state, applied_actions, workspace_state, policy`); `list_modes(env)` → JSON (`modes`, `current_mode_id`, ...). Mode entry/exit actions drive `workspace.json` and the avatar state.

### `uiflow_app::daemon`

- `DaemonOptions { headless, env, workspace_root, control_addr, policy_override, watch_enabled, watch_interval }`; `DaemonOptions::{discover(headless, home, ipc, packs_dir), for_tests(env, control_addr)}`.
- `Daemon::{start(opts, overlay, shutdown), run(opts, overlay, shutdown), handle_rpc(&Arc<Self>, method, params), shutdown_services, fs_tick, register_self_writes, after_state_change, paths, env, gate, suppression, is_headless}`.
- `OverlayBridge` (alias `DaemonOverlay`): `none()`, `from_handle(uiflow_overlay::OverlayHandle)`, `is_available`, `set_state`, `set_suspended`, `load_avatar`, `show_escalation`, `shutdown`. Headless mode uses `none()`; desktop mode wires the overlay window on the main thread and runs the daemon on a worker thread (falls back to headless when no display is available).
- `daemon_status_snapshot(env)` — IPC status with fallback to `state/daemon.json`.

### `uiflow_app::ipc`

- Wire protocol: newline-delimited JSON-RPC 2.0, one request per connection, 1 MiB frame cap (`MAX_MESSAGE_BYTES`), `JSONRPC_VERSION`, error codes `PARSE_ERROR`, `INVALID_REQUEST`, `METHOD_NOT_FOUND`, `INVALID_PARAMS`, `INTERNAL_ERROR`, `POLICY_DENIED (-32003)`, `NOT_FOUND (-32004)`, `UNAVAILABLE (-32005)`; `DEFAULT_CALL_TIMEOUT = 5s`.
- Types/helpers: `RpcError::{new, with_data, invalid_params, method_not_found, unavailable, from_core, to_value}` (`From<CoreError>`, `From<serde_json::Error>`), `RpcHandlerFn`, `handle_rpc_value`, `handle_raw_line`, `serve_connection`, `IpcServer::{endpoint, shutdown}`, `start_ipc_server(endpoint, handler, stop)`, `ShutdownSignal::{new, shutdown, is_shutdown, subscribe}`.
- Client: `ipc_call(endpoint, method, params, timeout)`, `ipc_call_wait(endpoint, method, params, wait, call_timeout)`, `IpcError::{Unavailable, Remote, Protocol}`.
- Default endpoints: Unix `<uiflow_home>/state/uiflowd.sock`; Windows `\\.\pipe\formadeck-uiflowd-<first 16 hex of sha256(uiflow_home)>`. Override with `--ipc` / `UIFLOW_IPC_ENDPOINT`.

Daemon RPC methods (`Daemon::handle_rpc`):

| Method | Params | Result |
| --- | --- | --- |
| `daemon.ping` | `{}` | `pong, pid, version, headless, started_at_rfc3339` |
| `daemon.status` | `{}` | full snapshot: pid, endpoint, control_api, pack_id, mode_id, theme_id, avatar_state, paused, overlay, policy, packs, audit, events_handled, fs, can_undo, transaction_count |
| `daemon.shutdown` | `{}` | `shutting_down` (signals shutdown after a 120 ms flush delay) |
| `daemon.reload` | `{}` | `reloaded, status` |
| `daemon.undo` | `{ tx_id? }` | `UndoReport` JSON |
| `daemon.pause` | `{ paused? }` | `paused, overlay_available, overlay_applied` |
| `packs.list` | `{}` | `packs[], active_pack` |
| `pack.diff` | `{ pack }` | diff report (`targets[]` with `status: would_apply/unchanged/not_detected/denied`) |
| `pack.apply` | `{ pack, dry_run? }` | `ApplyReport` JSON |
| `mode.list` | `{}` | `list_modes` JSON |
| `mode.switch` | `{ mode }` (or `name`) | `switch_mode` JSON |
| `overlay.status` | `{}` | `available, paused, state` |
| `overlay.set_state` | `{ state }` | `state, overlay_available` |
| `policy.status` | `{}` | `PolicyGate::summary()` |
| `audit.verify` | `{}` | `ok, entries, head_hash, ledger` |
| `event.emit` | `{ state? \| kind?, source?, payload? }` | `event_id, kind, handled, workflow, avatar_state` (handled synchronously under the state lock) |
| `fs.status` | `{}` | `enabled, interval_ms, tracked, tracked_paths, events, suppressed, pending_suppressions, ttl_ms` |
| `tray.menu` | `{}` | `TrayMenu` (`items`, `paused`, `mode_id`, `mode_label`, `can_undo`) |
| `tray.invoke` | `{ action }` | `TrayInvocation` (`action, performed, message, detail`) |

Daemon concurrency/state: one `tokio::sync::Mutex` (`state_lock`) serializes state mutations (apply, undo, mode switch, event handling, tray actions); `WorkflowRunner::dispatch_detailed` is async and shared. The daemon subscribes to `plane.event_bus` for external HTTP events, never executes shims (logs + audits `shim.execute` with `executed:false`), and reloads the active pack avatar/overlay/watcher/runner after every state change.

### `uiflow_app::watcher`

- `SelfWriteTable::{new, record_write[_at], record_delete[_at], record_digest[_at], check_and_consume[_at], is_suppressed, prune, clear, len, is_empty, absorbed}` keyed by normalized `(path, sha256|DELETED_DIGEST)` with `SELF_WRITE_TTL = 2s`, consumed once.
- `FsWatcher::{new, track, track_if_absent, untrack, is_tracked, tracked, scan(&SelfWriteTable, now)}` → `FsChange { path, kind: Created|Modified|Deleted, sha256 }`.
- Daemon glue: `register_self_writes(&[PathBuf])` records digests/deleted sentinels and `track_if_absent`; the background tick every 250 ms absorbs self writes (`fs.suppressed`) and publishes external changes as `fs.changed` events on the control plane event bus.

### `uiflow_app::tray`

- `TrayAction::{ALL, id, label, parse}` with stable ids `pause_overlay`, `switch_mode`, `open_studio`, `undo_last`, `quit`; labels `Pause Overlay`, `Switch Mode`, `Open Studio`, `Undo Last`, `Quit`.
- `tray_menu(paused, Option<(mode_id, mode_label)>, can_undo) -> TrayMenu`, `TrayMenuItem { id, label, enabled, checked }`, `TrayInvocation { action, performed, message, detail }::to_json`.
- Desktop builds intentionally avoid a native `tray-icon` dependency (Linux CI only installs X11 headers); the menu model is exposed over IPC so any shell can render it. `Open Studio` spawns `UIFLOW_STUDIO_BIN`, or opens `UIFLOW_STUDIO_URL` via `cmd /C start` / `open` / `xdg-open`, otherwise returns `performed:false`.

### `uiflow_app::packs`, `hub`, `export`, `state`, `doctor`, `logging`, `cli`

- `packs`: `load_packs_in_dir`, `load_available_packs`, `resolve_pack`, `copy_pack_to(pack, dest_root, overwrite)`, `pack_summary`, `install_theme`, `install_workflow`, `install_avatar`, `install_package_bytes`, `install_local_path`, `hub_search`, `hub_install`. Bounded copy (depth/files/bytes), symlink rejection, safe file stems.
- `hub`: `ENV_REGISTRY_URL`, `default_registry_url`, `build_hub`, `search`, `install`, `import`. (`hub search|install` uses the `uiflow-assets` `RegistryHub`; `hub import` accepts a pack directory, a theme/workflow/avatar manifest JSON, tinted YAML, or a `.zip` archive.)
- `export`: `EXPORT_FORMAT = "uiflow.export.v1"`, `EXPORT_KDF = "pbkdf2-hmac-sha256"`, `ENV_EXPORT_PASSPHRASE`, `ExportFile`, `ExportPayload`, `EncryptedExportEnvelope`, `collect_export_files`, `create_encrypted_export(paths, passphrase) -> (PathBuf, EncryptedExportEnvelope)`, `decrypt_export(&envelope, passphrase)`, `read_encrypted_export(path, passphrase)`, `export_summary`. ChaCha20-Poly1305 (`uiflow_core::LocalE2eCipher`) with passphrase-derived key; collects `skills, commands, packs, themes, workflows, avatars, trust.json, state/active-pack.json, state/workspace.json, state/applies/*.json`; excludes tokens, audit ledger, daemon state, events, backups, staging, exports.
- `state`: `ActivePackState`, `WorkspaceStateFile`, `DaemonStateFile`, `AgentFileRecord` (with `post_sha256`), `AgentApplyRecord`, `StatePreImage`, `ApplyRecord`; `write_json`, `read_json`, `read/write_active_pack`, `read/write_workspace_state`, `read/write_daemon_state`, `apply_record_path`, `agent_backup_dir`, `read_apply_record`, `parse_avatar_state`, `avatar_state_label`. Schemas: `uiflow.active-pack.v1`, `uiflow.workspace-state.v1`, `uiflow.daemon-state.v1`, `uiflow.agent-apply.v1`.
- `doctor`: `run_doctor(env)` → JSON (`ok`, `checks`, `adapters{detected,total,items}`, `packs`, `policy`, `audit`, `daemon`, `active_pack`, `workspace`, `ipc_endpoint`, homes). Read-only.
- `logging`: `init_stderr_logging()` — minimal `tracing` subscriber writing key=value lines to stderr, honors `RUST_LOG` (off/error/warn/info/debug/trace); no extra crate needed.
- `cli`: `Cli`, `Command`, `run(cli) -> i32`.

### Environment variables

| Variable | Use |
| --- | --- |
| `UIFLOW_HOME` / `--home` | FormaDeck home (default `~/.uiflow`) |
| `UIFLOW_IPC_ENDPOINT` / `--ipc` | IPC socket/pipe override |
| `UIFLOW_POLICY`, `UIFLOW_POLICY_URL`, `UIFLOW_POLICY_PUBLIC_KEY`, `--policy` | Org policy source and optional key pin |
| `UIFLOW_PACKS_DIR` / `--packs-dir` | Bundled pack directory |
| `UIFLOW_REGISTRY_URL` | Hub registry index (`--registry-url` overrides) |
| `UIFLOW_STUDIO_BIN`, `UIFLOW_STUDIO_URL` | `Open Studio` tray action target |
| `UIFLOWD_BIN` | Daemon binary used by `uiflow daemon start` (default: sibling `uiflowd`) |
| `UIFLOW_EXPORT_PASSPHRASE` (or `--passphrase-env`) | Passphrase source for `export --encrypted` |
| `RUST_LOG` | `uiflowd` stderr log level |

### CLI notes

- `emit <state>`: validates the avatar state (`idle, thinking, working, success, warning, error, waiting_approval, sleeping`), then 1) daemon IPC `event.emit`, 2) HTTP `POST <control_api>/v1/event` with bearer token from `state/token` (`{kind:"avatar.state", source:"uiflow-cli", payload:{state}}`), 3) offline queue `<uiflow_home>/state/events.jsonl`.
- `undo` / `mode`: try daemon IPC first (`daemon.undo` / `mode.switch`), fall back to local `undo_transaction` / `switch_mode`, then best-effort `daemon.reload`.
- `daemon start`: spawns `uiflowd` with `--home/--headless/--policy/--control-addr/--no-watch`, redirects stdio to `<uiflow_home>/state/uiflowd.log`, polls `daemon.ping` up to 8 s. `daemon stop`: `daemon.shutdown`, waits for ping to fail (`stopped:false` when nothing was running). `daemon status`: IPC `daemon.status` with fallback to `state/daemon.json`.
- `wrap -- <cmd>`: `uiflow_control::wrap(WrapOptions::from_command_line(...))`, propagates the child exit code.
- `deploy/Dockerfile.headless`: builder `rust:1-bookworm` (`cargo build --release --locked -p uiflow-app --no-default-features --bin uiflowd`), runtime `gcr.io/distroless/cc-debian12:nonroot`, copies binary + `/packs` → `/usr/share/formadeck/packs`, env `UIFLOW_HOME=/home/nonroot/.uiflow`, `UIFLOW_PACKS_DIR=/usr/share/formadeck/packs`, `RUST_LOG=info`, `EXPOSE 17777`, `ENTRYPOINT ["/usr/local/bin/uiflowd","--headless"]`. Control API/IPC remain container-local (loopback); use a sidecar or shared network namespace rather than exposing the control port.

## (b) Test summary

Verified on this Windows host (2026-12-26), from the `feat/w2-daemon-cli` worktree:

| Command | Result |
| --- | --- |
| `cargo test -p uiflow-app` | **42 passed, 0 failed** — 27 lib unit tests (`cli` parse coverage, `ipc` server/client round-trips, `watcher` suppression/TTL, `packs` copy/import/resolve, `policy` signed/denied/tampered fail-closed, `export` round-trip, `state`, `tray`, `apply` display paths), 2 `uiflowd` arg-parser tests, 13 `tests/cli_flow.rs` end-to-end tests |
| `cargo check -p uiflow-app --no-default-features --all-targets` | passed, 0 warnings (headless build without `uiflow-overlay`) |
| `cargo clippy -p uiflow-app --all-targets -- -D warnings` | passed, 0 warnings |

`tests/cli_flow.rs` spawns the real `uiflow` / `uiflowd` binaries against hermetic temp homes (`UIFLOW_HOME`, `HOME`/`USERPROFILE`, `XDG_CONFIG_HOME`, `APPDATA`, `LOCALAPPDATA`) and covers:

- `doctor` read-only snapshot (16 adapters, 5 bundled packs, unconfigured policy, audit chain, daemon stopped).
- `diff` and `apply --dry-run` read-only (no target/state/audit writes), preview contains `formadeck`, claude target `would_apply`.
- `apply` + `undo` round-trip with Ghostty config + `.claude/settings.json`: per-target statuses, state files, apply sidecar, idempotent second apply (no tx), idempotent second undo, exact byte restore of terminal/editor/agent files, audit chain valid.
- `apply --headless` skips agents while applying terminals + state.
- Signed org policy: valid policy allows and records `policy_id`; editor-only policy denies the detected terminal target (all-or-nothing, nothing written); tampered signature fails closed; dry-run with denied target stays read-only and reports `denied`.
- `mode` local switch persistence, unknown-mode validation error, auto-discovered signed policy denying L2 `workflow:<id>` switch, doctor/audit reflection.
- `skills sync` projection into `~/.claude/skills/...`, idempotent re-run, default 5-target fan-out, invalid target rejection.
- `hub import` of a pack directory, single theme manifest and missing path error; imported pack visible to `diff`.
- `export --encrypted`: rejects missing `--encrypted`/passphrase; envelope encrypted on disk (no plaintext/secret markers); manifest includes skills/pack/state and excludes tokens/audit/events; decrypts with right passphrase, fails with wrong one; custom `--output` leaves no default export behind.
- `emit` validation + offline queue (`state/events.jsonl`) with no daemon.
- `wrap` exit-code propagation (Unix only — `#[cfg(unix)]`, matching `uiflow-control`'s own ConPTY caveat).
- `daemon start|status|stop` via CLI: sibling `uiflowd` spawn, log file written (`uiflowd ready` / `uiflowd shutting down`), direct IPC ping, status snapshot, `emit` delivered over IPC, stop removes `state/daemon.json`, second stop is a no-op.
- Direct `uiflowd` RPC: `packs.list`, `pack.diff`, `pack.apply`, `mode.list`, `mode.switch` (+ `NOT_FOUND` for unknown mode), `overlay.status`, `overlay.set_state`, `daemon.pause`, `tray.menu` (exact 5 labels/order + state flags), `tray.invoke` pause/switch_mode/open_studio/quit, `event.emit` (explicit avatar state + `agent.prompt.submitted` matching `on-prompt-submitted` → `working`), `audit.verify`, `policy.status`, `fs.status` self-write suppression (`suppressed >= 1`, `events == 0`), external `workspace.json` edit detected (`events >= 1`), `daemon.reload`, `daemon.undo` after mode switches/events (workspace pre-image restored), quit via tray.
- Daemon policy over IPC: active policy info + `POLICY_DENIED` preflight (audited), tampered policy `load_failed` fail-closed, valid HOOTL policy apply succeeds while L2 `mode.switch` is denied.

Not verified in this environment:

- **RSS < 12 MB** for headless `uiflowd` was **not measured** (no memory profiler run here); the headless binary is feature-gated to exclude `uiflow-overlay` and desktop-only code paths.
- `deploy/Dockerfile.headless` was **not built** here (no Docker build run); the inner build command (`cargo build --release --locked -p uiflow-app --no-default-features --bin uiflowd`) was not executed in release mode either.
- Desktop mode overlay launch was not exercised on a real display (the `desktop` feature compiles and clippy passes; `uiflowd` falls back to headless when the overlay runtime is unavailable).

## (c) NEON_INTEGRATION_NOTES

1. **Dependency/lockfile delta.** Root `Cargo.toml`, `crates/uiflow-core`, `schemas/`, `crates/uiflow-adapters/src/lib.rs` and other agents' files were not edited. `Cargo.lock` changed only by adding `serde` and `ureq` to the `uiflow-app` package's dependency list (`ureq 3.6.0` was already in the lock via `uiflow-assets`; `default-features = false, features = ["rustls"]`). When merging with other Wave 2 branches, take the union of `Cargo.lock` and run `cargo check --locked` (the Dockerfile uses `--locked`).
2. **Integration surface for Studio/Neon.** Talk to `uiflowd` over the local JSON-RPC IPC endpoint (`ipc_call` / `ipc_call_wait` from `uiflow_app::ipc`, or a raw line-delimited JSON-RPC 2.0 client on the socket/pipe). `daemon.status` is the single-call snapshot (active pack, workspace, avatar state, policy, audit, packs, fs counters, `can_undo`). `tray.menu` / `tray.invoke` expose the tray model for a native shell since no `tray-icon` crate is linked. Error codes: `-32003` policy denied/escalation, `-32004` not found, `-32005` unavailable.
3. **Control API.** `uiflowd` still starts `uiflow_control`'s loopback control HTTP API (`serve_control_api`; `--control-addr 127.0.0.1:0` is supported for tests and the actual URL is written to `state/daemon.json` as `control_api`, falling back to `DEFAULT_CONTROL_FALLBACK = 127.0.0.1:17777`). `emit` uses `POST /v1/event` with the bearer token from `state/token` when IPC is unreachable. The daemon subscribes to `plane.event_bus` so HTTP-posted events are dispatched through the workflow runner and audit ledger.
4. **Policy fail-closed contract.** A configured policy that cannot be fetched, parsed, or verified makes `policy.status.state = "load_failed"`; governed actions (`theme.apply`, `mode.switch`, governed workflow actions) are denied with `POLICY_DENIED` and audited. The daemon still starts and answers `daemon.ping`/`daemon.status` so operators can inspect the failure. `mode.switch` is evaluated as L2 with target `workflow:<id>`; note that default HOOTL policies with `allowed_targets = [terminal, editor, agent]` do not list `workflow:*`, so mode switches are denied unless the org policy includes them.
5. **State & filesystem ownership.** Daemon-owned files under `<uiflow_home>`: `state/active-pack.json` (written inside the WAL tx), `state/workspace.json` (written outside the WAL; pre-apply bytes kept in the apply sidecar), `state/journal.jsonl` + `backups/<tx>/` (WAL), `state/applies/<tx>.json` + `backups/agent-applies/<tx>/` (agent + workspace undo sidecar), `state/daemon.json` (removed on shutdown), `state/events.jsonl` (offline emit queue), `audit/ledger.jsonl`, `state/token`, `state/admin-token`, `state/sessions/*.jsonl` (wrap), `policy/org-policy.json` (auto-discovered policy, optional), `packs/<id>/` (installed pack copy). The WAL rollback refuses transactions whose files changed after commit; `workspace.json` was deliberately moved out of the WAL because mode switches/emits update it legitimately, and `undo_transaction` restores it from the sidecar pre-image.
6. **Self-write suppression contract.** Anything in the daemon that writes tracked files must call `register_self_writes(&paths)` (records `(normalized path, sha256)` or deleted sentinel with a 2 s TTL and `track_if_absent`) so the 250 ms polling watcher consumes the change instead of emitting `fs.changed`. External changes are published to `plane.event_bus` as `fs.changed` events and dispatched like any other event.
7. **Windows daemonizing quirk.** `uiflow daemon start` spawns `uiflowd` via `std::process::Command`. On Windows, a detached child inherits the CLI's *inheritable* pipe handles (Rust std does not restrict the inherited handle set), so a caller that captures `daemon start` stdout through a pipe (e.g. `Command::output()` in tests/scripts) will not see pipe EOF until the daemon exits. The test harness therefore captures CLI output through files. `daemon stop` + `daemon status` are unaffected. If this becomes a problem for real Windows scripts, a future change can spawn via a launcher that calls `CreateProcessW` with an explicit handle list (needs `windows-sys`/FFI, which was out of scope here because the crate stays `unsafe`-free).
8. **Wrap / PTY.** `uiflow wrap` delegates to `uiflow_control::wrap`; the end-to-end wrap test is `#[cfg(unix)]` for the same ConPTY-in-sandbox reason as `uiflow-control/tests/events_pty.rs`.
9. **Desktop vs headless.** `--headless` never imports overlay code; desktop `uiflowd` opens the overlay on the main thread and runs the daemon on a 2-worker Tokio runtime, falling back to headless when the overlay cannot start or when `--headless` is passed. `deploy/Dockerfile.headless` builds `--no-default-features` and is distroless (`cc-debian12:nonroot`); HTTPS policy/registry fetches use `ureq` with rustls (bundled roots), so no OS CA bundle is required in the image.
10. **Known gaps / follow-ups.** RSS target not measured; Docker image not built; no `.dockerignore` was added (outside owned paths) so the build context should exclude `.worktrees/` and `target/` when building the image; `tray.menu` is a model only (native shell rendering is external); `Open Studio` requires `UIFLOW_STUDIO_BIN` or `UIFLOW_STUDIO_URL`; shims are never executed by the daemon (audited as escalated with `executed:false`).
