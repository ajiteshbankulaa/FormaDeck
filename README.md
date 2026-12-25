# FormaDeck

Unified workspace theming (`L1_THEME`), Avatar Model Hub companion overlays, declarative agent workflows (`L2_WORKFLOW` / opt-in `L3_SHIM`), and Ed25519-signed HOOTL governance.

> Internal Rust crates and the Studio app use the `uiflow-*` namespace (`crates/uiflow-*`, `apps/uiflow-studio`). See [CONTRACTS.md](CONTRACTS.md) for Wave 0 frozen contracts and Agent A–J ownership rules.

## Architecture

| Path | Responsibility |
| --- | --- |
| `schemas/` | 6 frozen Draft 2020-12 JSON Schemas (`theme`, `avatar`, `workflow`, `org-policy`, `registry`, `audit-entry`) |
| `crates/uiflow-core` | Frozen types, 10 object-safe traits, error enum, Ed25519/SHA-256/ChaCha20-Poly1305 crypto, OSS stubs, testing fixtures |
| `crates/uiflow-engine` | Declarative mode state machine, event→action rule engine, runner (Agent A) |
| `crates/uiflow-adapters` | Pre-wired `terminals/`, `editors/`, `patchers/` (Agent B) and `agents/` (Agent C) |
| `crates/uiflow-assets` | Theme/avatar catalogs and signed static registry client (Agent D) |
| `crates/uiflow-control` | Signed HOOTL policy evaluator, hash-chained audit ledger, escalation, `axum` API (Agent E) |
| `crates/uiflow-overlay` | Transparent `winit` + `softbuffer` desktop companion overlay (Agent F) |
| `crates/uiflow-app` | CLI and daemon wiring all workspace crates (Agent H) |
| `apps/uiflow-studio` | Tauri v2 + React 19 + TypeScript + Tailwind Studio app (Agent G) |

## Quickstart

```bash
cargo test -p uiflow-core
cargo check --workspace
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

```bash
cd apps/uiflow-studio
npm install
npm run test
npm run build
```

## License

Apache-2.0
