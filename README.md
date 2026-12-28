# FormaDeck

[Desktop quickstart, architecture and billing sandbox](STUDIO.md) · [Product strategy](PRODUCT-STRATEGY.md)

Unified workspace theming (`L1_THEME`), Avatar Model Hub companion overlays, declarative agent workflows (`L2_WORKFLOW` / opt-in `L3_SHIM`), and Ed25519-signed HOOTL governance.

> Internal Rust crates and the Studio app use the `uiflow-*` namespace (`crates/uiflow-*`, `apps/uiflow-studio`). See [CONTRACTS.md](CONTRACTS.md) for schema contracts, core traits, and verification commands.

## Architecture

| Path | Responsibility |
| --- | --- |
| `schemas/` | 6 Draft 2020-12 JSON Schemas (`theme`, `avatar`, `workflow`, `org-policy`, `registry`, `audit-entry`) |
| `crates/uiflow-core` | Core types, 10 object-safe traits, error enum, Ed25519/SHA-256/ChaCha20-Poly1305 crypto, OSS stubs, testing fixtures |
| `crates/uiflow-engine` | Config patcher, skill compiler, declarative mode state machine, event→action rule engine, runner |
| `crates/uiflow-adapters` | Target adapters for terminals, editors, and coding agents |
| `crates/uiflow-assets` | Theme/avatar importers, validators, starter packs, and signed static registry client |
| `crates/uiflow-control` | Event ingestion, PTY wrapper, MCP server, signed HOOTL policy evaluator, escalation transports, hash-chained audit ledger, `axum` API |
| `crates/uiflow-overlay` | Transparent `winit` + `softbuffer` desktop companion overlay |
| `crates/uiflow-app` | CLI and daemon wiring all workspace crates |
| `apps/uiflow-studio` | Tauri v2 + React 19 + TypeScript + Tailwind Studio app |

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

Existing code remains under [Apache-2.0](LICENSES/Apache-2.0.txt). New files explicitly marked SPDX-License-Identifier: MPL-2.0 are covered by [MPL-2.0](LICENSES/MPL-2.0.txt). When redistributing binaries, make the corresponding MPL source and any modifications available under MPL-2.0. Third-party material retains its own terms.
