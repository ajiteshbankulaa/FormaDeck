# FormaDeck — Architecture & Core Contracts

> **Brand ↔ Crate Namespace Mapping**: The product and GitHub repository are named **`FormaDeck`** (`ajiteshbankulaa/FormaDeck`). All Rust crates and the Studio app use the internal `uiflow-*` path/package namespace (`crates/uiflow-*`, `apps/uiflow-studio`).

---

## Adapter Layout (`crates/uiflow-adapters`)

`crates/uiflow-adapters/src/lib.rs` exports and aggregates:
- `pub mod terminals;` → `terminals::register()`
- `pub mod editors;` → `editors::register()`
- `pub mod patchers;` → `patchers::register()`
- `pub mod agents;` → `agents::register()`

---

## Contracts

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
7. `AuditSink` *(extension point; OSS local/in-memory stubs included)*
8. `RegistryClient`
9. `SyncProvider` *(extension point; `NoopSyncProvider` OSS stub included)*
10. `EscalationTransport`

---

## Verification Gate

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
