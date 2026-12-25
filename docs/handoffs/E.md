# Agent E Handoff — Control Plane (`crates/uiflow-control`, branch `feat/w1-control-plane`)

Wave 1 Agent E delivers the headless control plane: authenticated loopback event ingestion, a `portable-pty` wrapper with an OSC 133 / spinner state machine and JSONL session tailer, an agent-first MCP server (stdio + Streamable HTTP), an Ed25519-verified HOOTL policy evaluator, pluggable escalation transports (local IPC broker + HMAC-signed webhooks) wired into the live `request_escalation` flow, and a hash-chained audit ledger with non-blocking OTLP/HTTP export. The crate has **zero GUI dependencies** and builds cleanly for headless Linux.

Scope: this branch changes only `crates/uiflow-control/**` and `docs/handoffs/E.md`. `crates/uiflow-core/`, `schemas/`, root `Cargo.toml`, and other agents' crates are untouched. `crates/uiflow-control/Cargo.toml` adds only `portable-pty.workspace = true` (already a workspace dependency in the frozen lockfile). `Cargo.lock` is not part of this branch's commit; the next workspace build adds the `portable-pty` dependency edge for `uiflow-control`.

---

## (a) Public entrypoints / constructors for Wave 2 (`uiflow-app` & `uiflow-studio`)

### Control plane + MCP

| Item | Signature / notes |
| --- | --- |
| `ControlPlane` | `ControlPlane::new(workspace_root, SignedPolicyEvaluator, AuditService, EscalationBroker)`; `ControlPlane::local_default(workspace_root)` (OSS defaults); builders `with_webhook_poster(Arc<dyn HttpPoster>)` (TLS poster for `https://` policy webhook targets) and `with_webhook_timeout(Duration)`; fields: `workspace_root`, `evaluator`, `audit`, `broker`, `dispatcher` (`EscalationDispatcher`), `swarm`, `leases`, `skills`, `visual`, `event_bus`, `started_at_rfc3339` |
| `McpServer` | `McpServer::new(Arc<ControlPlane>)`; `serve_stdio(self: Arc<Self>) -> CoreResult<()>`; `serve_io(reader, Box<dyn AsyncWrite + Unpin + Send>) -> CoreResult<()>`; `handle_value(Value) -> Option<Value>`; `read_resource(uri)`; `call_tool(name, arguments)` |
| MCP HTTP | `uiflow_control::mcp::http_router(Arc<McpServer>, token: &str) -> Router` (re-exported as `build_mcp_http_router`); endpoint `POST /mcp` (+ `DELETE /mcp`, `GET /mcp` → 405), header `Mcp-Session-Id` |
| Combined API | `build_control_router(Arc<ControlPlane>, token: &str, admin_token: &str) -> Router`; `serve_control_api(plane, token, admin_token, bind_addr) -> CoreResult<ControlApiHandle>` (both tokens ≥ 32 chars and distinct); `serve_default_control_api(plane)` binds `127.0.0.1:17777` with `~/.uiflow/state/token` (event + MCP) and `~/.uiflow/state/admin-token` (trusted admin); `ControlApiHandle { addr, base_url(), mcp_url(), shutdown() }` |
| MCP resources | `uiflow://workspace/context`, `uiflow://swarm/topology`, `uiflow://skills/installed`, `uiflow://policy/active` (all JSON, read-only) |
| MCP tools | `swarm_register`, `swarm_heartbeat`, `lease_paths`, `release_paths`, `equip_skills`, `request_escalation`, `set_visual_signal` |
| MCP helpers | `control_plane.swarm`, `.leases`, `.skills`, `.visual` (`VisualSignalState::subscribe() -> watch::Receiver<Option<VisualSignal>>` for the overlay), `plane.active_policy_view()`, `plane.workspace_context().await` |

Control API routes:

| Route | Credential |
| --- | --- |
| `GET /health` | public |
| `POST /v1/event`, `POST /petdex/event` | control token (64 KiB body cap) |
| `POST /mcp`, `DELETE /mcp` (`GET /mcp` → 405) | control token (256 KiB body cap) |
| `GET /v1/escalations/pending` | **admin token** |
| `POST /v1/escalations/{id}/resolve` | **admin token** |
| `GET /v1/policy/active`, `GET /v1/audit/head`, `GET /v1/visual-signal` | **admin token** |

- Tokens are 256-bit hex values created by `load_or_create_token` (mode 0600 on Unix). The path helpers are `uiflow_control::util::default_token_path()` (`~/.uiflow/state/token`) and `default_admin_token_path()` (`~/.uiflow/state/admin-token`); `UIFLOW_HOME` overrides `~/.uiflow`.
- **Credential separation:** MCP/event clients only receive the control token. Admin routes reject the control token (401), and `/mcp` + event routes reject the admin token (401). Studio (trusted local UI) reads `~/.uiflow/state/admin-token` to list/resolve escalations and read policy/audit state. `serve_control_api` refuses identical tokens.
- `GET /v1/escalations/pending` → `{ count, pending: [{ request, created_at_rfc3339, seconds_remaining }] }`; `request.metadata.agent_id` identifies the requesting agent, and `request.timeout_secs` is the effective policy timeout.
- `POST /v1/escalations/{id}/resolve` body `{ "approved": bool, "responder"?: string, "note"?: string }`. **This is the only resolution path** (trusted local human/Studio); a resolve race after expiry returns 404.

MCP tool request/response shapes (all return `{ content: [{type:"text",text}], structuredContent, isError }`):

- `swarm_register { agent_id, role?, capabilities?, parent_id?, pid? }` → `{ registration, instructions }`.
- `swarm_heartbeat { agent_id }` → `{ registration, swarm: { total, alive } }`.
- `lease_paths { agent_id, paths[], ttl_secs?, reason? }` → `{ granted, lease, conflicts[] }` (advisory, normalized prefixes, default TTL 60 s, max 3600 s).
- `release_paths { agent_id, lease_id?, paths? }` → `{ released, remaining_leases }`.
- `equip_skills { agent_id, skills: [{ id, name, description?, version?, capability_tier?, content? }] }` → `{ equipped[], total, note }` (metadata + SHA-256 only; never executes; L3 skills `executable: false`).
- `request_escalation { agent_id, action, target, reason, capability_tier?="L3_SHIM", severity?="warn", timeout_secs?, metadata? }` → `{ escalated, request_id, approved, responder, note, responded_at_rfc3339, policy_verdict, policy_id, effect }` or `{ escalated:false, approved:false, outcome:"denied_by_policy", ... }`. Awaits human resolution; the matched policy channel's `timeout_secs` and `fallback_effect` always apply, so an agent's `timeout_secs` hint can neither shorten nor lengthen the wait. Deny fallback is the default.
- `set_visual_signal { agent_id, state, label? }` → `{ visual_signal, note }` (never changes policy/approvals).

**Invariant:** there is no MCP tool to approve an escalation or write/override policy. Forbidden tool names (`approve_escalation`, `resolve_escalation`, `override_policy`, `set_policy`, …) and approval-like argument keys at any depth (`approved`, `approve`, `decision`, `resolution`, `resolve`, `self_approve`, `override`, `policy_override`, `set_policy`, `force_allow`) are rejected with `isError: true` and audited as `Deny`. The admin resolve route requires the separate admin token. `request_escalation` only returns what the human/broker decides.

MCP protocol versions: `2025-03-26` (Streamable HTTP) is the only supported/negotiated version; other requested versions (including `2025-06-18`) negotiate down to `2025-03-26`. `GET /mcp` returns 405; sessions are created by `initialize` and terminated by `DELETE`.

### Policy

- `SignedPolicyEvaluator::{default, new(Option<OrgPolicy>), from_policy(policy, Option<&str> trusted_key), from_signed_json(&str, Option<&str>), load_file(path, Option<&str>), install(&mut self, policy, Option<&str>)}`.
- `active_policy() -> Option<&OrgPolicy>`, `rejection_reason()`, `is_unconfigured()`, `evaluate_action(action, target, tier)`, `evaluate_at(action, target, tier, now_unix)`; implements `uiflow_core::PolicyEvaluator`.
- `PolicyVerdict { Allow, RequireEscalation, Deny }`; `PolicyEvaluation { verdict, effect, policy_id, org_id, policy_version, rule_id, reason, capability_tier, evaluated_at_rfc3339 }` with `to_decision()` / `to_json()`.
- Semantics: fail-closed on tampered/invalid/rejected/expired policy; FullLockdown denies all; tier ceiling and `allowed_targets` / `denied_targets` enforced; matching rules with glob `*`/`?` on action or `target:action`; priority Deny > Escalate > Allow; `ApproveL3` and `ObserveOnly` always require escalation for `L3_SHIM` (an allow rule cannot bypass it); unconfigured policy falls back to OSS defaults (L1/L2 allow, L3 escalate).

### Escalation

- `EscalationBroker::{new, wait_for_resolution(request, fallback_approved, responder_label), resolve(request_id, approved, responder, note), pending(), pending_count()}` (resolve after waiter expiry returns `NotFound`).
- `EscalationDispatcher::{new(broker), with_poster(Arc<dyn HttpPoster>), with_http_timeout(Duration), broker(), dispatch(Option<&OrgPolicy>, EscalationRequest, default_responder_label)}` routes an escalation via the active policy's matching channel (`select_escalation_channel(policy, severity)` picks the highest `severity_min <= severity`, first in policy order on ties).
  - `slack` / `webhook` / `pagerduty` channels → `WebhookEscalationTransport` with HMAC-SHA256 headers, then await the shared broker for the human decision. For `pagerduty`, a non-URL `target` is treated as the routing key and the canonical `https://events.pagerduty.com/v2/enqueue` URL is used; a URL target is posted as-is.
  - `local_prompt` / `email` channels, no matching channel, missing signing secret, or empty target → await the local broker directly (fail-closed default).
  - Signing secrets are not in signed policy JSON: `webhook_secret_for_channel(channel_id)` reads `UIFLOW_ESCALATION_SECRET_<NORMALIZED_CHANNEL_ID>` (see `escalation_secret_env_name`, e.g. `local-ui` → `UIFLOW_ESCALATION_SECRET_LOCAL_UI`) and falls back to `UIFLOW_ESCALATION_SECRET`.
- `LocalIpcEscalationTransport::new(channel_id, broker)` (+ `with_fallback_approved`, `broker()`), `Default` with channel `local-prompt`; alias `LocalEscalationStub` kept.
- `WebhookEscalationTransport::new(channel_id, WebhookProvider, url, secret)` + `with_poster(Arc<dyn HttpPoster>)`, `with_broker(EscalationBroker)`, `with_routing_key`, `with_http_timeout`, `with_fallback_approved`, `signed_headers(request_id, body, timestamp)`, `provider()`, `url()`.
  - With a broker: 2xx delivery awaits the broker; delivery failure/non-2xx also logs a warning and awaits the broker (local approval remains possible). Without a broker: 2xx JSON `{approved, responder?, note?}` resolves the escalation, anything else returns the fallback response immediately.
- `WebhookProvider::{Slack, Discord, Teams, PagerDuty, Generic}`, `WebhookProvider::from_channel_kind` (`Slack`→Slack, `Webhook`→Generic, `Pagerduty`→PagerDuty, `LocalPrompt`/`Email`→None); payload renderer `render_webhook_payload`; signing helpers `sign_webhook_body`, `build_signed_headers`, `verify_webhook_signature(secret, timestamp, body, signature_header, max_skew_secs)`.
- Signed webhook headers: `X-FormaDeck-Signature: sha256=<hmac(secret, "{timestamp}.{body}")>`, `X-FormaDeck-Timestamp`, `X-FormaDeck-Request-Id`, `X-FormaDeck-Channel-Id`.

### Audit

- `HashChainedLedger::open(path)` (verifies existing chain before appending), `append_entry`, `latest_hash`, `entries`, `verify_chain() -> ChainStatus`; implements `AuditSink`.
- `verify_chain(path) -> CoreResult<ChainStatus { entries, head_hash }>` — free tamper detector (detects modified fields, reordering, deletion, corrupt JSON).
- `AuditService::{default, new(Arc<dyn AuditSink>), with_ledger(path), with_otel(sink, Arc<OtelExporter>), record(entry), verify(), latest_hash()}`; implements `AuditSink`. `pending_entry(actor, action, target, tier, decision, policy_id, reason, metadata)` builds an unfinalized `AuditEntry`.
- `OtelConfig { endpoint, logs_path, service_name, max_queue_size, batch_size, flush_interval, request_timeout }`; `OtelExporter::{new, with_poster, try_enqueue, drain_batch, build_otlp_payload, flush_once, flush_all, start(Arc<Self>) -> JoinHandle<()>, stats() -> OtelStats, pending_len}`. Enqueue is non-blocking; when the bounded ring buffer is full the oldest entry is dropped (`stats().dropped`); failed batches are counted and dropped.
- Escalation audit metadata includes `request_id`, `severity`, `timeout_secs`, `fallback_approved`, `channel_id`, `channel_kind`, and the final `approved`/`responder`.

### Events, PTY wrapper, tailer

- `EventBus::{new(capacity), publish(event) -> usize, subscribe() -> broadcast::Receiver<Event>, receiver_count()}`.
- `EventServerConfig { bind_addr, token, token_path, max_body_bytes, bus_capacity }` (default `127.0.0.1:17777`, 64 KiB, `~/.uiflow/state/token`); `EventServer::{new, bind() -> EventServerHandle, router(), bus(), token(), token_path(), bind_addr(), max_body_bytes()}`; `EventServerHandle { addr, bus(), token(), event_url(), petdex_url(), shutdown() }`. `EventServer::new` rejects non-loopback addresses and weak explicit tokens.
- `load_or_create_token(path)` — 256-bit hex token, regenerates corrupt/short files, mode 0600 on Unix.
- PTY: `WrapOptions::{new(command, args), from_command_line(program, args), with_cwd, with_session_log, with_session_id, with_echo_stdout, with_spinner_idle_ms, with_env}`; `run_wrap(options, Option<Box<dyn FnMut(WrappedEvent) + Send>>) -> CoreResult<WrapExit>`; `wrap(options)` for `uiflow wrap`; `wrap_with_events(options, UnboundedSender<Event>) -> CoreResult<WrapExit>`; `WrapExit { session_id, exit_code, success, session_log, event_count }`; `WrappedEvent { session_id, timestamp_rfc3339, signal, event }`; `signal_to_event(session_id, &TerminalSignal)`.
- OSC 133 / spinner: `TerminalStateMachine::{new(spinner_idle_ms), feed(bytes, now_ms), tick(now_ms), finish(exit_code, now_ms), phase(), is_spinning(), saw_prompt()}`; `TerminalSignal::{PromptReady, CommandStart{command}, CommandFinished{exit_code}, SpinnerActive{label}, SpinnerIdle, TitleChanged{title}}`; `TerminalPhase::{Idle, Prompt, Running, Spinning}`. Handles BEL and `ESC \` OSC terminators, split reads, braille spinners, and CR-rewritten ASCII spinners.
- Session JSONL: `SessionRecord { session_id, timestamp_rfc3339, kind, payload }` (`kind`: `session.start`, `terminal.signal`, `session.end`); `append_session_record(path, &record)`; `JsonlSessionTailer::{new(path), with_session_filter(session_id), poll() -> CoreResult<Vec<SessionRecord>>, offset(), run(tx: mpsc::Sender<Event>, interval, shutdown: watch::Receiver<bool>)}`; `record_to_event(&SessionRecord) -> Event`. Tailer handles partial lines, file truncation, and skips malformed lines (warn log) without dropping valid records after them.
- CLI wiring for Agent H: `uiflow wrap -- <program> [args...]` → `uiflow_control::wrap(WrapOptions::from_command_line(program, args))` (or `run_wrap` with a callback to publish `WrappedEvent::event` to the engine bus), exit with `WrapExit.exit_code`.

### Utility (`uiflow_control::util`)

`now_unix`, `now_rfc3339`, `unix_to_rfc3339`, `parse_rfc3339`, `random_hex`, `random_bytes_32`, `constant_time_eq`, `hmac_sha256_hex`, `hmac_sha256_bytes`, `glob_match`, `parse_tier`, `parse_severity`, `severity_str`, `uiflow_home`, `default_token_path`, `default_admin_token_path`, `HttpPoster`, `TcpHttpPoster`, `HttpResponse { status, headers, body }` (+ `header(name)`), `http_request(method, url, headers, body, timeout)`.

---

## (b) Test summary

`cargo test -p uiflow-control` — **28 tests run and pass on Windows, 0 failed; 30 tests total on Unix** (the 2 PTY end-to-end tests are `#[cfg(unix)]`). `cargo clippy -p uiflow-control -- -D warnings` is clean, and `cargo clippy -p uiflow-control --all-targets -- -D warnings` is also clean.

- `src/policy/mod.rs` unit test (1): RFC 3339 roundtrip / offset parsing.
- `tests/policy_escalation.rs` (9): signed policy allow/escalate/deny, target allow/deny lists, expiry, key pinning, tamper fail-closed, strict JSON loader, `install` rejection/re-sign, HootlMode matrix (ceiling, lockdown, observe-only, approve-L3 cannot be bypassed by allow rule, bounded-autonomous allow rule, deny outranks allow), broker await/resolve/timeout fallback, local IPC transport, HMAC-signed webhooks for Slack/Discord/Teams/PagerDuty/Generic (signature/timestamp/tamper checks, provider payload shapes), webhook failure fallbacks and broker flow.
- `tests/audit_otel.rs` (5): hash chain append/reopen/verify, tamper/corruption/deletion detection, ledger-backed `AuditService`, OTLP batching + bounded ring buffer dropping oldest, resource/record attributes, background export loop, failure accounting with injected posters.
- `tests/events_pty.rs` (8 total, 6 run on Windows): token generation/reload, event server auth/wrong token/400s/413 body cap/non-loopback rejection, v1 + Petdex normalization and broadcast, OSC 133 + braille/ASCII spinner state machine (split sequences, BEL/ST, exit codes, title), JSONL tailer partial lines/filter/truncation/malformed-line resilience/event mapping/`run`, signal→event mapping, and on Unix a real `sh -c` PTY session (`echo`, exit 0 and exit 7) verifying session log start/end records.
- `tests/mcp_control.rs` (7): initialize negotiation (only `2025-03-26`), resources list/read, tools catalog (no approve/policy/override tools), swarm register/heartbeat/not-found, lease grant/conflict/parent-child overlap/release/filter/traversal rejection, equip skills digest + L3 non-executable, visual signal + watch broadcast, self-approval/override rejection (forbidden tool names and nested approval args), policy timeout wins over agent timeout hints in both directions, policy-denied short-circuit, audit decision trail + chain verification, control API over real HTTP with separate MCP/admin tokens (health, 401 cross-token checks, MCP session lifecycle, 400/404/405, 202 notifications, merged event route, pending escalation → trusted admin resolve → MCP tool result, agent self-approve via admin route rejected 401, admin endpoints, forbidden tool via HTTP), signed webhook dispatch for the highest-matching severity channel with HMAC verification, env-var secret lookup, and pending-broker resolution, stdio transport over duplex streams with concurrent requests and parse error, deterministic heartbeat/lease TTL expiry.
- PTY end-to-end tests were verified by compilation on Windows; the local ConPTY backend does not complete child startup inside this headless agent sandbox (a bare `portable-pty` spawn of `cmd /C exit 7` also stays alive), so those two tests are gated to Unix, matching the project's `ubuntu-latest` CI.

---

## (c) NEON_INTEGRATION_NOTES

1. **HTTPS webhooks / OTLP need an injected poster.** The frozen workspace dependency set has no TLS crate, so the built-in `TcpHttpPoster` (used by `EscalationDispatcher`/`WebhookEscalationTransport` and `OtelExporter` by default) speaks plain HTTP/1.1 to `http://` URLs and returns `CoreError::Unsupported` for `https://`. Production Slack/Discord/Teams/PagerDuty webhook URLs are HTTPS: inject a TLS-capable `Arc<dyn HttpPoster>` via `ControlPlane::with_webhook_poster(...)` (covers policy-driven escalations) or `WebhookEscalationTransport::with_poster(...)` / `OtelExporter::with_poster(...)` once a TLS client crate is approved (or front the endpoints with a local HTTP relay). Without a TLS poster, a policy webhook channel still keeps the escalation pending for local human resolution (fail-closed), and the warning is logged.
2. **Local helpers that could move into `uiflow-core` later:** RFC 3339 format/parse, HMAC-SHA256 (RFC 2104 over `sha2`), glob matcher, constant-time comparison, random hex (via `chacha20poly1305` `OsRng`), minimal HTTP client/`HttpPoster`, `AuditService::pending_entry`. Until then they live in `uiflow_control::util`.
3. **`EscalationRequest` has no `agent_id` field** (frozen core contract). MCP populates `request.metadata["agent_id"]` for pending views and records the agent as the audit actor on `escalation.requested` / `escalation.resolved`.
4. **Escalation resolution stays off MCP and behind the admin token.** Only `EscalationBroker::resolve` (exposed via the loopback `POST /v1/escalations/{id}/resolve`, authenticated with `~/.uiflow/state/admin-token`) can approve or deny. MCP HTTP and event ingestion use the separate `~/.uiflow/state/token`; `serve_control_api` rejects identical tokens. `request_escalation` awaits resolution until the policy channel timeout and then applies that channel's `fallback_effect` (default deny). The MCP HTTP transport handles requests concurrently, so a waiting escalation does not block other messages; the stdio transport spawns a task per request for the same reason.
5. **Policy rule matching:** `action_pattern` globs (`*`, `?`) are tested against `action` and `target:action`; rules only match their exact `capability_tier`. If no rule matches, L1/L2 allow within the ceiling and L3 requires escalation. Provide `SignedPolicyEvaluator::from_signed_json`/`load_file` with an optional pinned public key in Studio/app startup; invalid or expired policies deny everything. For EscalationChannel routing, the channel with the highest `severity_min <= severity` wins regardless of array order; its `timeout_secs` and `fallback_effect` are authoritative for MCP escalations.
6. **Event ingestion defaults:** bind `127.0.0.1:17777`, token file `~/.uiflow/state/token` (override base dir with `UIFLOW_HOME`), 64 KiB body cap. `POST /petdex/event` accepts `{ state, agent, ... }` and normalizes to `petdex.<state>` with `source: "petdex"` (severity derived from state/kind). `EventServer` (standalone) and `serve_default_control_api` (combined events + MCP + local admin) both default to the same port/token; use one of them per daemon.
7. **Audit wiring:** construct `AuditService::with_ledger(path)` and attach `.with_otel(...)` if `org-policy.v1.json` sets `audit.remote_sink_url`. Start the exporter with `Arc<OtelExporter>::start()`; call `flush_all().await` on shutdown. `AuditEntry.signature_ed25519` is left `None`; attestation signing can be added by a Wave 2 wrapper if required by policy.
8. **Visual signal for the overlay:** `plane.visual.subscribe()` yields a `watch::Receiver<Option<VisualSignal>>`; `VisualSignal.state` uses the core `AvatarState` enum so Agent F can map it directly to renderer states.
9. **Webhook secrets live in env, not in policy JSON:** `UIFLOW_ESCALATION_SECRET_<NORMALIZED_CHANNEL_ID>` (preferred) or `UIFLOW_ESCALATION_SECRET`. Policy channel kinds map as `slack`→Slack, `webhook`→Generic, `pagerduty`→PagerDuty; Discord/Teams payloads are available through `WebhookEscalationTransport::new(..., WebhookProvider::Discord/Teams, ...)` but the frozen `EscalationChannelKind` schema has no dedicated Discord/Teams variants, so policy channels for them use `kind: "webhook"` (Generic payload) unless a Wave 2 wrapper maps them explicitly.
10. **`uiflow-control` has no CLI binary:** `uiflow wrap` is wired by Agent H in the app crate via `uiflow_control::wrap(WrapOptions::from_command_line(program, args))`.
