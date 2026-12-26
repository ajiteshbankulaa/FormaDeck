# Handoff H — Agent H: FormaDeck Studio (Wave 2)

Branch: `feat/w2-studio` (based on `origin/main` `822f995`).
Scope: `apps/uiflow-studio/**` and this file only. No frozen paths were modified.

FormaDeck Studio is the Wave 2 workspace: a thin Tauri v2 Rust bridge that reads
`uiflowd` state from loopback, plus a React 19 + TypeScript + Tailwind v4 UI with
five views. Outside Tauri (browser preview) the UI runs on deterministic seeds;
inside Tauri it polls the bridge and resolves live HOOTL escalations through
`uiflowd`.

## 1. Public entrypoints and constructors (Wave 2)

### 1.1 Desktop bridge (`apps/uiflow-studio/src-tauri/`)

Standalone Tauri v2 crate `uiflow-studio-tauri` (not a member of the root Cargo
workspace). Entry binary: `src/main.rs` → `uiflow_studio_tauri::run()`.

| Entrypoint | Location | Contract |
| --- | --- | --- |
| `uiflow_studio_tauri::run()` | `src-tauri/src/lib.rs` | Starts one window (label `main`), registers the two commands, and calls `app_handle().exit(0)` on `WindowEvent::CloseRequested`. No tray, no background task: closing the window ends the process (0 MB background RAM). |
| `uiflow_ipc_snapshot()` | Tauri command | Returns `DaemonSnapshot` (never rejects; offline errors are inside the snapshot). |
| `uiflow_resolve_escalation(request_id, approved, note)` | Tauri command | JS args `{ requestId, approved, note }`. Resolves one daemon escalation; returns the `uiflowd` JSON response or an error string. |
| `daemon::DaemonSnapshot` | `src-tauri/src/daemon.rs` | `{ connected, baseUrl, checkedAt, error?, health?, pending?, policy?, audit?, visualSignal? }` (camelCase on the wire). |
| `daemon::BridgeConfig` | `daemon.rs` | `{ ipc_endpoint, control_url, admin_token_path, admin_token }`. The admin token is never serialized or returned to the webview. |
| `daemon::load_config()` | `daemon.rs` | Resolves endpoints from env, `<home>/state/daemon.json`, and platform defaults; reads `<home>/state/admin-token`. |
| `daemon::snapshot()` / `snapshot_with(&BridgeConfig)` | `daemon.rs` | Pings IPC, then reads `/health` plus the admin snapshot routes. |
| `daemon::disconnected_snapshot(message)` | `daemon.rs` | Offline snapshot with `connected = false` and an error string. |
| `daemon::resolve_escalation(id, approved, note)` / `resolve_escalation_with(&BridgeConfig, ...)` | `daemon.rs` | `POST /v1/escalations/{id}/resolve` with `{ "approved", "responder": "studio@local", "note"? }`. |
| `daemon::ipc_ping(endpoint)` | `daemon.rs` | One newline-delimited JSON-RPC 2.0 call: `{"jsonrpc":"2.0","id":1,"method":"ipc.ping","params":{}}`, 700 ms deadline. |
| `daemon::uiflow_home()`, `default_ipc_endpoint(&Path)`, `normalize_endpoint(&str)`, `now_rfc3339()` | `daemon.rs` | Path/endpoint/timestamp helpers mirroring `crates/uiflow-app/src/paths.rs`. |

Bridge resolution rules (`daemon.rs`):

- `UIFLOW_HOME` → `HOME` → `USERPROFILE` → `HOMEDRIVE`+`HOMEPATH`; default `~/.uiflow`.
- IPC endpoint: `UIFLOW_IPC_ENDPOINT` → `daemon.json:endpoint` → platform default:
  Windows named pipe `\\.\pipe\formadeck-uiflowd-<sha256(uiflow_home)[..16]>`; Unix
  `<uiflow_home>/state/uiflowd.sock`. Bare Windows pipe names get the `\\.\pipe\` prefix.
- Control API base: `UIFLOW_CONTROL_URL` → `daemon.json:control_api` → `http://127.0.0.1:17777`.
- Admin token: `<uiflow_home>/state/admin-token`, trimmed, read in Rust only.
- HTTP routes: `GET /health` (public); `GET /v1/escalations/pending`,
  `GET /v1/policy/active`, `GET /v1/audit/head`, `GET /v1/visual-signal` with
  `Authorization: Bearer <admin-token>`; `POST /v1/escalations/{id}/resolve` with
  the same bearer plus JSON body. `Host` is always the loopback authority.
- Safety bounds: plain `http://` loopback targets only (`127.0.0.0/8` or `localhost`),
  700 ms IPC deadline, 1.5 s HTTP connect/read/write timeouts, 1 MiB IPC / 2 MiB HTTP
  response caps, request IDs restricted to `[A-Za-z0-9._:-]` (no path traversal), no
  redirects, no proxies, no shell execution. No `unwrap()` in library code; zero `unsafe`.
- Offline semantics: a public `/health` plus a 401/403 on `/v1/escalations/pending`
  is reported as `connected = false` with a token-mismatch error; missing token or
  unreachable control API also return `connected = false` with a human-readable hint.

### 1.2 Frontend (`apps/uiflow-studio/src/`)

Mount point: `src/main.tsx` renders `<App />`.

| Entrypoint / constructor | Location | Purpose |
| --- | --- | --- |
| `App` | `src/App.tsx` | Shell: `StudioProvider`, brand bar, five-view tablist (`role="tab"`/`tabpanel`), daemon pill, refresh button, status bar (`Schema v1.0.0`, `L1_THEME`, `L2_WORKFLOW`, `L3_SHIM`), toast host. |
| `StudioProvider`, `useStudio()` | `src/state/StudioContext.tsx` | Holds `StudioState` + `dispatch`, exposes `refreshDaemon()` and `resolveEscalation(id, approved, note?)`. Runs the 1 s simulation tick in every runtime (paused agents freeze heartbeats and lease TTLs; no-op ticks keep state identity) and a 4 s daemon poll only inside Tauri. |
| `studioReducer(state, action)` | `src/state/reducer.ts` | Pure reducer for all Studio actions (demo canvas, ergonomics/shaders, hub, skills, shims, swarm, escalations, WAL patches, undo, ledger verify, daemon snapshots, toasts). |
| `createInitialState()` | `src/lib/seed.ts` | Deterministic seeds: 10 avatar models (all 6 formats + Clawd), 4 shims, 6 agents (root `neon-architect` + `freebuff-worker` under `claude-code`), 5 leases, 3 escalations with diffs, 5 patch targets, 4-entry valid ledger, 5 shaders. |
| `sha256Hex(input)` | `src/lib/sha256.ts` | Dependency-free sync SHA-256. |
| `computeEntryHash`, `appendAudit`, `verifyLedger`, `GENESIS_HASH` | `src/lib/ledger.ts` | Hash-chain parity with `uiflow_core::AuditEntry::compute_hash`. |
| `diffLines`, `diffSummary` | `src/lib/diff.ts` | LCS line diff for escalation/patch previews. |
| `classifyDroppedFiles`, `parseBase16Yaml`, `SAMPLE_FILES` | `src/lib/importer.ts` | Local Petdex/Clawd/Base16 importer. |
| `compileSkill`, `validateSlug`, `shimDigest`, `shimDigestFor`, `TARGET_AGENTS` | `src/lib/skills.ts` | Compiles one SKILL.md/slash-command source to Claude Code, OpenCode, Codex CLI, Gemini CLI, Freebuff, and opt-in Cursor; digest binding for L3 shims. |
| `fetchDaemonSnapshot`, `resolveEscalationViaDaemon`, `isTauriRuntime`, `DEFAULT_DAEMON_URL` | `src/lib/daemon.ts` | Webview side of the bridge (`invoke("uiflow_ipc_snapshot")`, `invoke("uiflow_resolve_escalation", { requestId, approved, note })`). |
| `Companion`, `UnifiedDiff`, `DiffStat`, `Icon`, UI primitives | `src/components/` | Animated mascot (`data-testid="companion"` + `data-state`), diff renderer, inline SVG icons, buttons/sliders/segmented badges/panels. |
| View components | `src/views/` | `DemoStudio`, `AvatarHub`, `Workbench`, `MissionControl`, `SafetyAudit` (see below). |

Views:

- **Live Demo Studio** (`views/DemoStudio.tsx`): split canvas with Mock Terminal and
  Editor, live-movable/hideable Activity Bar / Sidebar / Panel (buttons + drag/drop
  docking), simulated state buttons for all 8 `AvatarState` values, Studio AI chat,
  animated Companion rail (also shows the `uiflowd` visual signal when connected).
  `data-testid="demo-canvas"` carries `data-activity-bar`, `data-sidebar`,
  `data-panel`. Every Workbench ergonomics control writes through: editor tab width,
  cursor, padding, minimap, wrap; terminal opacity, cursor, blink, padding, scrollback
  (line cap + header readout); chat density, bubble style, avatars, and inline
  code-block theme colors.
- **Avatar Model Hub** (`views/AvatarHub.tsx`): filter by source (local / GitHub
  registry) and format (`sprite_8x9`, `webp`, `apng`, `lottie`, `vrm_3d`, `live2d`,
  `clawd`), search, model cards + inspector, set companion, drag/drop + file picker +
  sample importer with import log and imported Base16 theme swatches.
- **UX & Skills Workbench** (`views/Workbench.tsx`): ergonomics sliders/toggles for
  editor, terminal, and chat; shader pass picker + enable switches + live CSS preview
  + uniform sliders; unified SKILL.md/slash-command editor with target toggles and
  compile preview; L3 shim approval table with Approve/Revoke and inline command/arg
  edit that recomputes the digest and auto-revokes approved shims.
- **Multi-Agent Mission Control** (`views/MissionControl.tsx`): swarm topology
  (orchestrator + workers, heartbeat/status styling), active path leases with TTL bars
  and Release, per-agent inspector with Pause/Resume and two-step Kill-switch, HOOTL
  escalation queue with unified diffs, decision note, Approve/Reject, empty state, and
  resolved-this-session list.
- **Safety, Policy & Audit** (`views/SafetyAudit.tsx`): target-by-target diff preview
  with Apply gated on every included target being previewed, one-click Undo timeline
  for WAL transactions, hash-chain ledger table + Verify chain, active policy summary,
  and non-intrusive OSS/Pro/Team sync status.

## 2. Test summary

Run from a clean checkout of this branch:

| Check | Command | Result |
| --- | --- | --- |
| Frontend tests | `cd apps/uiflow-studio && npm run test` | **46 passed / 0 failed** in 4 files: `src/lib/libs.test.ts` (17), `src/lib/daemon.test.ts` (3), `src/state/reducer.test.ts` (19), `src/App.test.tsx` (7). |
| Frontend build | `cd apps/uiflow-studio && npm run build` | Pass: `tsc --noEmit` clean and Vite production build succeeds. |
| Rust bridge tests | `cd apps/uiflow-studio/src-tauri && cargo test` | **13 passed / 0 failed**, 0 warnings (`daemon::tests::*` only; the binary has no other tests). |

What the tests cover:

- **libs (17)**: SHA-256 FIPS vectors and multi-block input; ledger chain append,
  tamper/link/genesis detection, metadata key-order determinism, empty chain; line
  diff and summary; importer classification of Petdex/Clawd/Base16 samples + parser
  validation + rejection logs; slug validation, SKILL.md/slash-command compilation
  (Markdown + Gemini TOML + managed hash header), shim digest sensitivity; seed
  completeness; browser-preview daemon adapter.
- **daemon adapter (3)**: connected snapshot normalization from the
  `uiflow_ipc_snapshot` result; plain-string Tauri rejections preserved for snapshot
  and resolve instead of the generic fallback; empty-string/Error fallbacks plus
  `{ requestId, approved, note }` argument mapping (`note: null` when blank).
- **reducer (19)**: avatar-state simulation and chat replies; dock/hide/reset layout;
  ergonomics/shaders; hub filters/companion/import + dedupe + ledger audit; skill and
  target edits; shim approve/revoke/auto-revoke and digest no-op; escalation
  approve/reject (incl. shim unlock, audit reason/metadata), pause/resume, kill-switch
  (leases + escalations + audit), lease release, tick (TTL expiry, paused-agent
  heartbeat + lease-TTL freeze, no-op identity, HOOTL timeout auto-deny);
  preview-gated apply/undo; ledger verification; daemon pending merge (replaces demo
  queue, filters resolved IDs) and toast trimming.
- **App (7)**: SSR shell check (`FormaDeck Studio`, tiers, schema); tab navigation
  across all five views; Demo Studio companion/terminal/chat/movable regions;
  Avatar Hub filtering/companion/import/sample + file upload; Workbench compile
  validation, targets, TOML output, shaders, ergonomics (incl. chat code-block theme
  and terminal scrollback writing through to the Demo canvas), shim approve + edit
  auto-revoke; Mission Control topology parent edge (`freebuff-worker` nested under
  `claude-code`), queue diffs, approve/reject, lease release, pause/resume,
  kill-switch and cross-view shim unlock; Safety apply gate, include toggles,
  transaction apply/undo, ledger verify + latest-8 label, sync cards and offline
  refresh.
- **Rust daemon module (13)**: RFC3339 formatter; loopback URL accept/reject matrix;
  request-ID validation; HTTP response parsing with `Content-Length` and chunked
  encoding; JSON-RPC result/error parsing; endpoint resolution precedence
  (defaults/daemon.json/overrides); Windows named-pipe name derivation; Unix socket
  path (plus a Unix-only `ipc.ping` round-trip test against a local `UnixListener`);
  snapshot against a mock loopback HTTP server (checks `Host`, bearer token on admin
  routes only, camelCase fields, token never serialized); missing token; 401 auth
  rejection; unreachable/non-loopback URLs; resolve POST body and 404/invalid-input
  paths. The Windows named-pipe transport itself is exercised only through its pure
  name/URL/parse tests (no pipe server in unit tests).

Notes on the requested VERIFY command: plain `pnpm` is not on PATH in this
environment, but `corepack pnpm --filter uiflow-studio test` and
`corepack pnpm --filter uiflow-studio build` both pass from the repository root
(46 tests, Vite build OK), as do `npm run test` and `npm run build` inside
`apps/uiflow-studio`. The repo root has no `package.json` or `pnpm-workspace.yaml`,
so pnpm resolves the filter against the package folder; if a fresh shell rejects
the filter, run the package scripts directly from `apps/uiflow-studio` (the path
documented in the repo README). Frontend test-only devDependencies added in
`apps/uiflow-studio/package.json`:
`jsdom`, `@testing-library/react`, `@testing-library/dom`, `@testing-library/user-event`,
`@testing-library/jest-dom` (with `src/test-setup.ts` and jsdom + 20 s timeout in
`vite.config.ts`). Rust dependency added only to `src-tauri/Cargo.toml`: `sha2 = "0.10"`.

## 3. NEON_INTEGRATION_NOTES

- **Two data planes.** The bridge uses the `uiflowd` local JSON-RPC IPC
  (`ipc.ping` over the named pipe / Unix socket, per `crates/uiflow-app/src/ipc/mod.rs`)
  for liveness, and the loopback admin control API from `crates/uiflow-control/src/api.rs`
  for data. `ipc.ping` is the only IPC method the bridge calls; if `uiflowd` later adds
  snapshot/resolve RPC methods, add them in `daemon.rs` next to `ipc_exchange` and keep
  the admin-token guard on the HTTP fallback. Today `ipc.ping` is proven only by the
  echo handler in the IPC module's tests; the production daemon RPC dispatch table did
  not register it yet in this tree. The bridge treats IPC ping as informational: a
  failed ping never blocks the HTTP snapshot when the control API answers. Once a real
  daemon registers `ipc.ping`, it lights up; the `control_api` value in `daemon.json`
  must be a full `http://host:port` origin without a path, or the bridge reports a
  loopback/URL configuration error.
- **`daemon.json` is advisory.** The bridge reads `<home>/state/daemon.json`
  (`endpoint`, `control_api`) when present and falls back to platform defaults plus
  `UIFLOW_IPC_ENDPOINT` / `UIFLOW_CONTROL_URL` when the daemon is stopped or the file
  is absent. `DaemonStateFile` in `daemon.rs` intentionally deserializes only those
  two fields, so new `daemon.json` fields do not break the bridge.
- **Admin token isolation.** Only `daemon.rs` reads
  `<UIFLOW_HOME>/state/admin-token`. It is sent only to loopback admin routes
  (`/v1/*`) as `Authorization: Bearer`, never to `/health`, and is never included in
  `DaemonSnapshot` (a unit test serializes the snapshot and asserts the token is
  absent). `responder` on resolve is fixed to `studio@local`.
- **Demo mode vs live mode.** `isTauriRuntime()` checks `__TAURI_INTERNALS__` /
  `__TAURI__`. In a browser the provider never invokes the bridge; every view uses
  seeds and the 1 s simulation tick still runs. Inside Tauri, `StudioProvider` polls
  `uiflow_ipc_snapshot` on mount, every 4 s, and on the header/sync Refresh buttons.
  The seeded swarm (topology, agents, heartbeats, path leases) is simulated; the
  topology nests each agent under its actual `parentId` (`freebuff-worker` under
  `claude-code`). If a connected snapshot includes
  `pending`, the UI maps it to `Escalation` (request fields + `seconds_remaining`;
  diff preview from optional metadata `preview_before` / `preview_after` arrays or
  `diff_path`; otherwise metadata lines are shown). Live pending requests replace the
  seeded queue, and IDs already resolved in Studio are filtered until `uiflowd` drops
  them from `/v1/escalations/pending`.
- **Resolution path.** For `source === "daemon"` escalations inside Tauri,
  `resolveEscalation` awaits `uiflow_resolve_escalation`; the local state transition
  and audit entry happen only after a 2xx response, then the snapshot refreshes. Local
  (demo) escalations resolve in the reducer. Approving `shim.run:<id>` also marks the
  matching L3 shim approved in Workbench. The review note is trimmed and sent as
  `note` only when non-empty. Tauri command rejections can be plain strings for
  `Result<_, String>`; `lib/daemon.ts` keeps both string and `Error` messages so the
  `uiflowd` 401/404 text reaches the toast instead of a generic fallback.
- **Not yet backed by daemon endpoints.** Swarm topology, agent heartbeats, path
  leases, seeded escalations, patch targets, and the client ledger are seeded
  simulations. Agent Pause/Resume, Kill-switch, lease release, staged patch
  Apply/Undo, shim approvals, and skill/theme projection writes are Studio-session
  simulations recorded in the client ledger. No such admin routes exist in
  `uiflow-control` today. Pause freezes the agent's heartbeat and its lease TTLs;
  other leases and HOOTL timeouts continue to tick. When routes land, add thin calls
  to `daemon.rs` and
  route them from `StudioContext`, mirroring `resolveEscalation`. Kill-switch in
  particular must not pretend to terminate a real process until the daemon exposes it.
- **Audit ledger parity.** `src/lib/ledger.ts` mirrors `HashableAuditEntry` in
  `crates/uiflow-core/src/types/audit.rs`: fixed field order
  `schema_version, seq, timestamp_rfc3339, actor{kind, id, session_id}, action, target,
  capability_tier, decision, policy_id, reason, metadata, prev_hash`; SHA-256 over
  compact JSON; recursively sorted metadata keys (matches `serde_json::Map` BTreeMap
  order while `serde_json`'s `preserve_order` feature is off). If `preserve_order` is
  enabled in the workspace, update `sortKeys` in `ledger.ts`. Genesis `prev_hash` is 64
  zeros. In live mode the Safety view still verifies the client ledger; `uiflowd`'s
  authoritative head/verified flag (`GET /v1/audit/head`) is shown alongside it. The
  ledger table renders the latest 8 rows and labels itself `Showing the latest N of M
  entries`; the verification always covers the full client ledger. Do not merge the
  two ledgers without a daemon read API for entries.
- **Apply gate and WAL simulation.** Apply is disabled until every included target is
  marked reviewed (`selectPatchTarget` on preview; "Preview all" marks all included);
  excluded targets do not block. Applying writes one `tx-NNNN` transaction, sets the
  targets `applied`, and appends one audit entry per target with `tx_id` metadata.
  Undo marks the transaction `undone` and restores target status locally; the real
  byte-for-byte backup restore belongs to the Rust WAL patcher and should replace the
  local branch in `applyPatches` / `undoTransaction`.
- **Shim safety.** Studio never executes shim commands. Digest input is canonical JSON
  over `{command, args, working_dir, env_allowlist, timeout_ms, opt_in_required,
  risk_level, sandbox_profile}`. Editing command/args recomputes the digest and an
  approved shim becomes `auto_revoked` with an audit entry. Real trust-store writes and
  execution remain in `uiflowd` (`~/.uiflow/trust.json` is simulated only).
- **Avatar Hub.** Registry cards are static seeds (verified official and unsigned
  community entries); there is no GitHub/network fetch in Wave 2. If live registry
  browsing is needed, expose a Tauri command that calls the existing `uiflow-assets`
  registry client and map results into `AvatarModel`. The local importer is offline:
  `.json` Petdex manifests (`meta` / `petdex` / `frames` keys or `pet.json`) paired
  with an optional sheet PNG/WebP, Clawd `theme.json` (or `states`/`palette` keys),
  and Base16/Base24 flat `palette:` YAML with at least 8 `baseXX` swatches; manifests
  are validated before entering the hub and accepted artifacts append audit entries.
- **Policy and sync panels.** When connected, the policy panel shows the
  `daemon.policy` id from `/v1/policy/active` (falls back to `oss-default`); other
  policy fields are the documented OSS defaults (loopback only, L3 HOOTL with 300 s
  fallback deny). OSS/Pro/Team sync cards are informational only — OSS is active,
  Pro/Team are opt-in and unconnected, and no cloud requests are made.
- **Packaging/Tauri details.** Window label `main` matches
  `src-tauri/capabilities/default.json` (permissions: `core:default` only). Generated
  app icons (`icons/32x32.png`, `icons/128x128.png`, `icons/icon.png`,
  `icons/icon.ico`) were added because `tauri-build` requires `icons/icon.ico` on
  Windows; `bundle.active` stays `false`. Webview CSP remains `null` from the
  scaffold. `tauri.conf.json` uses `npm run dev` / `npm run build` as
  `beforeDevCommand` / `beforeBuildCommand` and `frontendDist: "../dist"`.
  `apps/uiflow-studio/src-tauri/Cargo.lock` is included for reproducible desktop
  builds. The window-close handler calls `app_handle().exit(0)`, so no Studio process
  should remain after the window closes.
- **Known test limitation.** The desktop window itself was not launched interactively
  in this environment; verification is `npm run test`, `npm run build`, and
  `cargo test` in `src-tauri`. Visual inspection of the rendered UI in a running
  browser/Tauri window is still recommended for final polish.
