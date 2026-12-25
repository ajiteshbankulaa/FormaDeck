# FormaDeck — Wave 0 Contracts & Agent Ownership

> **Brand ↔ Crate Namespace Mapping**: The product and GitHub repository are named **`FormaDeck`** (`ajiteshbankulaa/FormaDeck`). All Rust crates and the Studio app retain the internal `uiflow-*` path/package namespace (`crates/uiflow-*`, `apps/uiflow-studio`) so parallel Wave 1–3 agents have zero path churn.

---

## 🔒 Wave 1 Freeze Law (STRICT)

**NEVER modify `uiflow-core`, `schemas/`, or root `Cargo.toml` during Wave 1.**

Specifically frozen files & directories:
- `crates/uiflow-core/**`
- `schemas/**`
- `Cargo.toml` (root workspace)
- `Cargo.lock`
- `rust-toolchain.toml`
- `.github/workflows/ci.yml`
- `crates/uiflow-adapters/src/lib.rs` *(pre-wired in Wave 0 so Agent B and Agent C never collide)*

If a Wave 1 agent discovers a genuine contract defect, it must **stop and comment on the Launch Tracker issue** rather than editing a frozen file.

---

## Pre-Wired Isolation Guarantee (`crates/uiflow-adapters`)

`crates/uiflow-adapters/src/lib.rs` already exports and aggregates:
- `pub mod terminals;` → `terminals::register()` (Agent B)
- `pub mod editors;` → `editors::register()` (Agent B)
- `pub mod patchers;` → `patchers::register()` (Agent B)
- `pub mod agents;` → `agents::register()` (Agent C)

**Neither Agent B nor Agent C touches `crates/uiflow-adapters/src/lib.rs`.**

---

## Frozen Contracts

### JSON Schemas (`schemas/`, Draft 2020-12, `schema_version = "1.0.0"`)
| Schema | Purpose |
| --- | --- |
| `schemas/theme.v1.json` | `L1_THEME` semantic tokens, ANSI palette, typography, shaders, wallpapers, ergonomics, companion config |
| `schemas/avatar.v1.json` | Avatar Model Hub (`sprite_sheet_8x9` Petdex, `clawd_theme`, `animated_frames` WebP/APNG, `vector_lottie`, `vrm_3d`, `live2d`) |
| `schemas/workflow.v1.json` | `L2_WORKFLOW` declarative modes & event→action rules + opt-in `L3_SHIM` commands |
| `schemas/org-policy.v1.json` | Ed25519-signed HOOTL enterprise policy, autonomy ceilings, escalation channels, audit config |
| `schemas/registry.v1.json` | GitHub-hosted static index with SHA-256, Ed25519 signatures, capability tier, marketplace tier |
| `schemas/audit-entry.v1.json` | SHA-256 hash-chained audit ledger entry with optional Ed25519 signature |

### Core Traits (`crates/uiflow-core/src/traits.rs`)
All 10 traits are `Send + Sync` and object-safe (`BoxFuture<'a, T>`):
1. `TargetAdapter`
2. `ConfigPatcher`
3. `SkillCompiler`
4. `EventSource`
5. `AvatarRenderer`
6. `PolicyEvaluator`
7. `AuditSink` *(Freemium extension point; OSS local/in-memory stubs included)*
8. `RegistryClient`
9. `SyncProvider` *(Freemium extension point; `NoopSyncProvider` OSS stub included)*
10. `EscalationTransport`

---

## Agent Ownership Matrix (Agents A–J)

| Wave | Agent | Branch | Owned Paths (Exclusive) | Primary Traits / Deliverables |
| --- | --- | --- | --- | --- |
| 1 | **A** | `wave1/agent-a-engine` | `crates/uiflow-engine/**` | Workspace mode state machine, rule matcher, cooldown scheduler, async `WorkflowRunner` |
| 1 | **B** | `wave1/agent-b-terminals-editors` | `crates/uiflow-adapters/src/terminals/**`, `crates/uiflow-adapters/src/editors/**`, `crates/uiflow-adapters/src/patchers/**` | `TargetAdapter`, `ConfigPatcher` (`jsonc-parser`, `toml_edit`, `portable-pty`) |
| 1 | **C** | `wave1/agent-c-agents` | `crates/uiflow-adapters/src/agents/**` | `TargetAdapter`, `EventSource`, `SkillCompiler` for coding agents |
| 1 | **D** | `wave1/agent-d-assets` | `crates/uiflow-assets/**` | Theme catalog, Avatar Model Hub loader, `RegistryClient` (SHA-256 + Ed25519 verification) |
| 1 | **E** | `wave1/agent-e-control` | `crates/uiflow-control/**` | `PolicyEvaluator` (signed HOOTL), `AuditSink`, `EscalationTransport`, `axum` local API |
| 1 | **F** | `wave1/agent-f-overlay` | `crates/uiflow-overlay/**` | `AvatarRenderer`, `winit` + `softbuffer` transparent click-through companion overlay |
| 2 | **G** | `wave2/agent-g-studio` | `apps/uiflow-studio/**` | Tauri v2 + React 19 + TypeScript + Tailwind Studio UI wired to `uiflow-control` |
| 2 | **H** | `wave2/agent-h-app-cli` | `crates/uiflow-app/**` | Full CLI/daemon orchestration connecting engine, adapters, assets, control, and overlay |
| 3 | **I** | `wave3/agent-i-e2e-security` | `tests/e2e/**`, `docs/security/**` | End-to-end integration tests, signature/tamper test matrix, L3 opt-in audit verification |
| 3 | **J** | `wave3/agent-j-release-registry` | `registry/**`, `docs/release/**`, `.github/workflows/release.yml` | Static GitHub registry bootstrap, packaging, docs, and release automation |

---

## Pre-PR Verification Gate

Every PR targeting `main` must pass:

```bash
cargo check --workspace
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

And for changes in `apps/uiflow-studio`:

```bash
cd apps/uiflow-studio
npm ci
npm run test
npm run build
```
