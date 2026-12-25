# Agent I — Wave 2 Security Audit Handoff

Branch: `fix/w2-security-audit` (from `origin/main`)

Scope audited: `crates/uiflow-assets`, `crates/uiflow-engine`, `crates/uiflow-control`, `.github/workflows/`.

## Confirmed fixes (High/Critical)

### Control plane (`crates/uiflow-control`)

- **Fail-closed bearer auth**: `bearer_authorized` now rejects an empty/whitespace expected token and an
  empty presented token. Previously a router built with an empty token (`build_event_router`,
  `build_control_router`, `build_mcp_http_router`) accepted `Authorization: Bearer ` because both sides
  compared as empty. Regression test in `crates/uiflow-control/tests/mcp_control.rs`
  (`control_router_fails_closed_for_empty_tokens_and_foreign_hosts`) and unit tests in
  `events/server.rs`.
- **DNS-rebinding defense on `:17777`**: all loopback event, MCP HTTP, and admin routes (and `/health`)
  now reject a non-loopback `Host` header with `403 forbidden_host`. Allowed hosts are `127.0.0.1`,
  `localhost`, and `[::1]` (with optional numeric port). Middleware lives in
  `crates/uiflow-control/src/events/server.rs` (`require_loopback_host`) and is layered onto
  `build_event_router`, `mcp::server::http_router`, and `build_control_router`.
- Verified invariants with no change needed: MCP tools cannot resolve escalations or mutate org policy
  (admin routes require a distinct `admin_token`), L3 shims always escalate, policy signatures are
  Ed25519-verified, OTLP queue is a bounded ring buffer, and the ledger verifies the full chain at open.

### Assets (`crates/uiflow-assets`)

- **Executable smuggling in archives (`registry/archive.rs`)**:
  - Expanded `FORBIDDEN_EXTENSIONS` (`.mjs`, `.cjs`, `.lua`, `.pl`, `.pm`, `.rb`, `.php`, `.psm1`,
    `.psd1`, `.tcl`, `.vbe`, `.hta`, `.pif`, `.scf`, `.reg`, `.inf`, `.url`, `.desktop`, `.AppImage`,
    `.apk`, `.deb`, `.rpm`, `.dmg`, `.pkg`, `.sys`, `.drv`, `.ocx`, `.msc`, `.cpl`).
  - `has_forbidden_extension` now also rejects versioned shared objects (`libevil.so.1`, `.so.1.2`).
  - ZIP validation rejects regular entries with executable permission bits (`0o111`) and entries whose
    content starts with a `#!` shebang.
  - Regression test: `extract_zip_rejects_shebang_exec_bits_and_extra_script_formats`.
- **Encoded URL traversal (`registry/mod.rs`)**: `resolve_url` now rejects dot segments and
  encoded slash/backslash in any letter case (`%2E%2E`, `.%2e`, `%2E.`, `..%2f`, `..%5c`), for both
  absolute and relative download URLs. Regression unit test: `resolve_url_rejects_encoded_traversal_in_any_case`.
  Note: ureq 3 with default config (`RedirectAuthHeaders::Never`) never forwards `Authorization` on
  redirects, and `download_verified_checked` still requires the download URL to share the index origin
  for bearer-authenticated private registries.
- **Windows device names (`paths.rs`)**: `is_windows_reserved` now rejects `CONIN$` and `CONOUT$` in
  addition to `CON`/`PRN`/`AUX`/`NUL`/`CLOCK$`/`COM1-9`/`LPT1-9`. Regression test in `paths.rs`.
- **Bounded, symlink-safe reads (`pack.rs`, `avatars.rs`, `importers/shader.rs`)**:
  - New `pack::read_bounded_file` uses `symlink_metadata`, rejects symlinks and non-regular files, and
    caps the actual read (`take(max_bytes + 1)`) so a FIFO/device or growing file cannot exhaust memory.
  - `read_manifest_file`, `read_limited_file`, and `verify_avatar_integrity` (previously unbounded
    `fs::read`) now use it. `validate_shader_file` applies the same symlink + 16 KiB bounded-read guard.
- **Shader validation (`importers/shader.rs`)**: rejects backslash-newline line continuations, closing
  token-splicing bypasses around `#include`/forbidden-identifier checks. Regression unit test in
  `shader.rs` (`rejects_line_continuation_and_spliced_include_bypasses`).
- Verified invariants with no change needed: unmanaged files are never overwritten by
  `SkillCompiler`/`ManagedFile` (managed-header + sha256 check), workflow manifests are validated and
  rendered with `yaml_scalar`/single-pass `{{event.*}}` interpolation, and no shell execution path
  exists for packs/registry packages.

### CI (`.github/workflows/ci.yml`)

- Added top-level `permissions: contents: read` and `persist-credentials: false` on both checkouts
  (least-privilege `GITHUB_TOKEN`). Action SHA pinning is tracked as a separate security issue (see below).

## Public entrypoints / constructors for Wave 2 (`uiflow-app`, `uiflow-studio`)

### `uiflow-assets`

- Packs: `StarterPack::load_dir(&Path)`, `StarterPack::load_bundled()`, `StarterPack::verify_assets()`,
  `load_starter_packs(&Path)`, `bundled_packs_dir()`.
- Avatars: `AvatarCatalog::bundled()`, `AvatarCatalog::load_pack_dir(&Path)`,
  `AvatarCatalog::load_packs_root(&Path)`, `verify_avatar_integrity(&AvatarManifest, &Path)`.
- Registry: `StaticRegistryClient::new(url)`, `community(id, url)`, `private_org(id, url, token)`,
  `.with_pinned_keys(..)`, `.with_signature_requirement(..)`, `.fetch_index_with_meta()`,
  `.download_verified_checked(&RegistryPackage)`, `.download_and_extract(&RegistryPackage, &Path)`;
  `RegistryHub::new()`, `public_community(url)`, `register(..)`, `fetch_all()`, `search(q)`,
  `find_package(id)`, `install(registry_id, pkg, dest)`;
  `extract_zip(bytes, dest, &ArchiveLimits)`, `has_forbidden_extension(name)`, `FORBIDDEN_EXTENSIONS`.
- Importers: `validate_shader_file(&Path)`, `validate_shader(source, path)`,
  `validate_shader_bytes(bytes, path)`, `validate_media(..)`.
- Path guards: `ensure_safe_relative_path`, `ensure_bare_filename`, `resolve_under`,
  `is_windows_reserved`.

### `uiflow-control`

- Control API: `serve_default_control_api(Arc<ControlPlane>)`,
  `serve_control_api(plane, token, admin_token, bind_addr)`,
  `build_control_router(plane, token, admin_token)`.
  Tokens must be non-empty (and `serve_control_api` requires ≥32 chars and distinct admin token).
  Clients must send a loopback `Host` header (`127.0.0.1:<port>`, `localhost:<port>`, or `[::1]:<port>`).
- Event server: `EventServer::new(EventServerConfig)`, `EventServer::bind()`,
  `load_or_create_token(&Path)`, `build_event_router(bus, token, max_body_bytes)`.
- MCP server: `McpServer::new(Arc<ControlPlane>)`, `build_mcp_http_router(server, token)`,
  `McpServer::serve_stdio()`, `McpServer::serve_io(reader, writer)`.
- Audit: `HashChainedLedger::open(path)`, `hash_chain.verify_chain()`, `verify_chain(path)`,
  `AuditService`, `OtelExporter`.
- Escalation: `EscalationBroker`, `LocalEscalationStub`, `WebhookEscalationTransport`, `render_webhook_payload`.

### `uiflow-engine`

- Skills: `SkillCompiler::new(home)`, `SkillCompiler::default_home()`, `compile(target)`,
  `compile_all(targets)`, `project(target)`, `project_with_options(target, &ProjectOptions)`,
  `compile_workflow(target, &WorkflowManifest)`, `validate_slug(slug)`.
- Patchers: `ConfigPatcher::new(uiflow_dir)`, `apply_transaction(&[FileOperation])`, `undo(tx_id)`,
  `JsoncPatcher`, `TomlPatcher`, `MarkerBlock::hash()/lua()`, `MarkerBlock::inject(original)`.
- Workflows: `WorkflowRunner`, `load_workflow_manifest`, `validate_workflow`,
  `evaluate_condition`, `interpolate_event_fields`.

## Test summary

- `cargo test --workspace` → **pass** (exit 0), including new tests:
  - `crates/uiflow-assets/tests/registry_test.rs::extract_zip_rejects_shebang_exec_bits_and_extra_script_formats`
  - `crates/uiflow-assets/src/registry/mod.rs::tests::resolve_url_rejects_encoded_traversal_in_any_case`
  - `crates/uiflow-assets/src/paths.rs::tests::rejects_windows_console_device_names`
  - `crates/uiflow-assets/src/importers/shader.rs::tests::rejects_line_continuation_and_spliced_include_bypasses`
  - `crates/uiflow-control/src/events/server.rs::tests::bearer_authorized_rejects_empty_tokens_and_empty_expected`
  - `crates/uiflow-control/src/events/server.rs::tests::loopback_host_validation_allows_only_local_authorities`
  - `crates/uiflow-control/tests/mcp_control.rs::control_router_fails_closed_for_empty_tokens_and_foreign_hosts`
- `cargo clippy -p uiflow-assets -p uiflow-control -p uiflow-engine --all-targets -- -D warnings` → **pass** (exit 0).
- `cargo clippy --workspace -- -D warnings` → **fails outside Agent I owned paths** in
  `crates/uiflow-adapters` (e.g. `terminals/patchkit.rs`: unused variable `mode`;
  `agents/common.rs` / `terminals/patchkit.rs`: `clippy::io_other_error`). Those files are owned by
  another workstream and were being modified concurrently in the shared checkout; Agent I did not
  touch them. Re-run workspace clippy after the adapters workstream lands.

## NEON_INTEGRATION_NOTES

- **Registry index signing**: `registry.v1.json` is still unsigned; package signatures only help
  after the index is trusted. Pinned keys are opt-in (`with_pinned_keys`) and the default community
  client trusts keys supplied by the index itself (TOFU). Needs Neon/core decision on a detached
  Ed25519 signature over the index plus pinned root keys, and an allowlist for cross-origin download
  URLs (currently `resolve_url` only strips traversal; ureq never forwards `Authorization` on
  redirects by default).
- **Ledger external anchoring**: `HashChainedLedger` verifies the chain at open, but tail truncation
  or full-file rollback between runs is undetectable without an external checkpoint. Needs core/Neon
  decision on signing or anchoring the head hash (e.g., Ed25519 checkpoint or append-only remote).
- **CI supply chain**: `ci.yml` actions are pinned to tags/branches (`actions/checkout@v4`,
  `actions/setup-node@v4`, `dtolnay/rust-toolchain@stable`, `Swatinem/rust-cache@v2`). Pinning to
  commit SHAs needs Neon-owned release automation/Dependabot configuration.
- **Shared path helpers**: `crates/uiflow-assets/src/paths.rs` (`ensure_safe_relative_path`,
  `is_windows_reserved`, `resolve_under`) is local to `uiflow-assets`; if `uiflow-core` later exposes
  a canonical path guard, migrate pack/registry callers to it.
- `read_bounded_file` and loopback `Host` validation helpers are local to their crates; promote to
  `uiflow-core` only if other crates need identical semantics.
