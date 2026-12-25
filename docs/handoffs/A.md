# Agent A — Wave 1 Engine Handoff (`crates/uiflow-engine`)

Branch: `feat/w1-engine` (from `origin/main`). Owned paths touched: `crates/uiflow-engine/**`, `docs/handoffs/A.md`. `Cargo.lock` is updated only for the new `similar`/`bstr` entries required by `uiflow-engine`.

New crate dependencies (in `crates/uiflow-engine/Cargo.toml` only): `similar = "3"`, `jsonc-parser` and `toml_edit` (already in workspace dependencies). Removed unused `thiserror`/`tracing` from the engine crate.

## (a) Public entrypoints and constructors for Wave 2

Everything below is re-exported from the `uiflow_engine` crate root, except `JournalEntry`, `JournalRecord`, `TransactionSummary` and `ManagedInspection`, which are available from `uiflow_engine::patcher`.

### Patcher (`uiflow_engine::patcher`)

- `ConfigPatcher` — two-phase WAL configuration patcher.
  - `ConfigPatcher::new(root: impl Into<PathBuf>)` — `root` is the `~/.uiflow` directory; state goes to `<root>/state/journal.jsonl`, backups to `<root>/backups/<tx-id>/<sha256>.bak`.
  - `ConfigPatcher::default_home() -> CoreResult<Self>` — resolves the default `~/.uiflow`.
  - `with_retry_policy(retries: u32, base_delay: Duration) -> Self` — Windows share-lock rename/remove retry backoff (default 8 retries, 10 ms base, 1 s cap).
  - `root()`, `state_dir()`, `journal_path()`, `backups_dir()`, `backup_dir(tx_id)`.
  - `apply_transaction(&self, ops: &[FileOperation]) -> CoreResult<TransactionReceipt>` — 2-phase: back up originals + fsync staged temp files + append `begin`; rename/delete all targets; append `commit`. Failed commits compensate applied targets and append `abort`.
  - `rollback(&self, tx_id: &str) -> CoreResult<RollbackOutcome>` / `undo(&self, tx_id)` — byte-identical restore from verified backups, removes newly created files, appends `rollback`; idempotent (`already_rolled_back`). Refuses (`CoreError::Validation`) when a newer committed transaction touched the same path, when a target changed after the transaction (compare `new_sha256`), or when the transaction was aborted/compensated. Callers should undo newest-first.
  - `undo_last(&self) -> CoreResult<RollbackOutcome>` — undo the most recent committed, not-yet-undone transaction.
  - `recover_incomplete(&self) -> CoreResult<Vec<String>>` — call on startup; compensates transactions that have `begin` but no `commit`/`abort`/`rollback`.
  - `list_transactions()`, `journal_records() -> CoreResult<Vec<JournalRecord>>`.
  - `preview_diff(path_label, before, after) -> String`.
  - `write_managed_file(path, payload, allow_modified_overwrite) -> CoreResult<ManagedWriteOutcome>` — writes a managed file through a WAL transaction; refuses user-owned files and locally edited managed files unless forced.
- `FileOperation::write(path, impl Into<Vec<u8>>)`, `FileOperation::write_text(path, &str)`, `FileOperation::delete(path)`, `path()`.
- `JournalRecord` (tagged `phase`: `begin`, `commit`, `abort`, `rollback`), `JournalEntry`, `TransactionReceipt`, `RollbackOutcome`, `ManagedWriteOutcome`, `TxStatus`, `TransactionSummary`.
- `FormatPatcher` trait (`format_name`, `apply_ops`, `preview_diff`), implemented by:
  - `JsoncPatcher` (`new`, `apply_ops`, `set_key(current, path, &Value)`, `remove_key(current, path)`, `preview_diff`).
  - `TomlPatcher` (`new`, `apply_ops`, `set_key(current, path, &JsonValue)`, `remove_key(current, path)`, `preview_diff`).
  - Supported `PatchOp`s: `SetKey`, `RemoveKey`, `ReplaceFile`; dotted (`editor.fontSize`) and JSON-pointer (`/editor/fontSize`) paths. For JSONC, if the nested object does not exist but a flat dotted key (for example VS Code's `"editor.tabSize"`) does, that existing key is updated/removed in place instead of inserting a duplicate nested object.
- `MarkerBlock` (`new(style)`, `hash()`, `lua()`, `with_entries`, `with`, `push`, `set`, `render`, `inject(original)`, `preview_diff`, `has_block(text, style)`) with `MarkerStyle::{Hash, Lua}` and `KvEntry::{new, string, bool, integer, float, literal}` / `KvValue`. Markers are `# >>> uiflow >>>` / `-- >>> uiflow >>>`; injection is idempotent and preserves bytes outside the block.
- `ManagedFile` (`new`, `with_style`, `for_path`, `with_header_after_frontmatter`, `payload`, `payload_sha256`, `header_line`, `render`, `inspect(&str) -> ManagedInspection`, `plan_write`), `HeaderStyle::{HtmlComment, Hash, Lua, Semicolon}`, `ManagedPlan`.
- `atomic_write(path, bytes, retries, base_delay_ms)`, `unified_diff(path_label, before, after)`.

### Skills and trust (`uiflow_engine::skills`)

- `SkillCompiler` — projects canonical sources to coding agents.
  - `SkillCompiler::new(home: impl Into<PathBuf>)` (`home` contains `.uiflow`, `.claude`, `.agents`, …), `SkillCompiler::default_home()`, `home()`, `uiflow_dir()`, `trust_store()`.
  - `load_sources() -> CoreResult<Vec<SkillSource>>` — reads `~/.uiflow/skills/<slug>/SKILL.md` and `~/.uiflow/commands/<slug>.md`.
  - `compile(target) -> CoreResult<Vec<CompiledSkill>>` (in-memory), `compile_all(&[TargetAgent])`, `compile_workflow(target, &WorkflowManifest)`.
  - `project(target) -> CoreResult<ProjectionReport>`, `project_with_options(target, &ProjectOptions)` — writes all changes for one target in a single WAL transaction; returns `ProjectionReport { target, written, unchanged, skipped, tx_id, backup_dir }`. `skipped` entries are user-owned or locally edited files that were left untouched. Use `tx_id` with `ConfigPatcher::new(home.join(".uiflow")).undo(tx_id)` to undo a projection.
  - `project_all(&[TargetAgent], &ProjectOptions)`, `project_default_targets(&ProjectOptions)` — Claude Code, OpenCode, Codex CLI, Gemini CLI, Freebuff.
  - `TargetAgent::{ClaudeCode, OpenCode, CodexCli, GeminiCli, Freebuff, Cursor}`; `DEFAULT_TARGETS` excludes Cursor (`Cursor.requires_opt_in() == true`). Helpers: `target_layouts()`, `parse_target()`, `validate_slug()`.
  - Layouts: skills `<root>/<slug>/SKILL.md` (`SKILL.md` for Cursor is `.cursor/rules/<slug>.mdc`); commands: Claude `.claude/commands/<slug>.md`, OpenCode `.config/opencode/commands/<slug>.md`, Codex `.codex/prompts/<slug>.md`, Gemini `.gemini/commands/<slug>.toml`, Freebuff `.freebuff/commands/<slug>.md`, Cursor `.cursor/rules/<slug>.command.mdc`.
  - Markdown skills/commands and Cursor `.mdc` files start with YAML frontmatter (`---` on line 1); the `<!-- uiflow:managed sha256=... -->` header is inserted directly after the frontmatter block so harnesses parse `name`/`description` correctly. Gemini TOML commands use the hash-comment header on line 1. `validate_slug` enforces `[a-z0-9]+(-[a-z0-9]+)*` (lowercase, single hyphens, max 64 chars) so names are valid in every harness.
- `TrustStore` — L3 shim approval store at `~/.uiflow/trust.json` (`TRUST_SCHEMA_VERSION = 1`), keyed by shim id and bound to `shim_command_digest(shim)`. Every operation refreshes from the backing file first, so approvals/revocations made by another handle (or by editing the file) are observed.
  - `TrustStore::open(path)`, `at_uiflow_home(uiflow_home)`, `in_memory()`, `path()`.
  - `approve(&ShimCommand)` / `approve_at(&ShimCommand, rfc3339)` — refuses shims without `opt_in_required = true`; persists before returning.
  - `revoke(shim_id, reason)` / `revoke_at(...)`.
  - `check(&ShimCommand)` / `check_at(..., now_rfc3339)` → `TrustCheck { approved, digest, status }`; `TrustStatus::{Approved, NotApproved, Revoked, AutoRevoked}`. If the command/args/spec changed, the approval is auto-revoked and the revocation is persisted.
  - `entry(shim_id)`, `entries()`, `shim_command_digest(&ShimCommand) -> String`.

### Workflows, rules, runner (`uiflow_engine::workflows`, `rules`, `runner`, `state`)

- Loading/validation: `parse_workflow(&str)`, `load_workflow(path_or_dir)` (accepts a directory containing `workflow.v1.json`), `load_workflow_dir(root)` (sorted `<root>/<slug>/workflow.v1.json`), `validate_workflow(&WorkflowManifest)` — calls core `validate()` plus mode/rule reference checks (including mode enter/exit `run_shim` actions referencing declared shims), recursive mode-switch rejection, duplicate checks, shim/tier checks, template and `when` syntax checks. `SkillCompiler::compile_workflow` also uses this validator. Use it in Wave 2 instead of calling core `validate()` directly.
- Interpolation: `interpolate_template(template, &Event) -> CoreResult<String>`, `validate_template(template)`. Only whitelisted `{{event.*}}` fields are allowed: `id`, `kind`, `source`, `severity`, `timestamp` (alias of `timestamp_rfc3339`), `timestamp_rfc3339`, and `payload.<path>` (nested object keys). Values are never re-interpolated.
- Conditions: `Condition::parse(&str)`, `Condition::evaluate(&Event)`, `evaluate_when(Option<&str>, &Event)`. Safe language: `&&`, `||`, `!`, parentheses, comparisons (`== != > >= < <=`), `contains`, `starts_with`, `ends_with`, `in`, string/number/bool/null/list literals, bare `event.*` or `{{event.*}}` paths, semantic severity ordering.
- Modes: `ModeMachine::new()`, `ModeMachine::with_mode(id)`, `current_mode_id()`, `is_active(id)`, `exit()`, `switch(&manifest, target_mode_id) -> CoreResult<ModeTransition>`. `ModeTransition { from, to, theme_id, avatar_id, actions }` (exit actions of the old mode followed by enter actions of the new mode). Event matchers use `*`/`?` wildcards for `event_kind` and `source`.
- `RuleEngine`: `new()`, `match_event(&manifest, &event) -> Vec<WorkflowAction>` (stateless, compatibility), `match_rules(&manifest, &event) -> CoreResult<Vec<RuleMatch>>` (stateless), `take_matching(&manifest, &event, now_ms) -> CoreResult<Vec<RuleMatch>>` (cooldown-aware and records fire times), `reset_cooldowns()`. `RuleMatch { rule_id, actions, requires_tier, cooldown_ms }`.
- `WorkflowRunner`: `new()`, `with_trust_store(TrustStore)`, `with_policy(Arc<dyn PolicyEvaluator>)`, `with_state(WorkspaceState)`, `snapshot_state()`, `restore_state(state)`, `rule_engine()`.
  - `dispatch(&manifest, &event) -> CoreResult<usize>` — convenience: returns the number of auto-applied actions.
  - `dispatch_detailed(&manifest, &event) -> CoreResult<DispatchReport>` — uses wall clock.
  - `dispatch_at(&manifest, &event, now_ms) -> CoreResult<DispatchReport>` — deterministic cooldown tests/replay.
  - `DispatchReport { workflow_id, event_id, matched_rules, outcomes, notifications, escalations, approved_shims, blocked_l3, state }`, with `actions_executed()` and `has_blocked_l3()`.
  - `ActionOutcome { rule_id, action, tier, disposition }`, `ActionDisposition::{AutoApplied, EscalationRequested(EscalationRequest), ShimApproved { shim_id, digest }, Blocked { reason }, Failed { reason }}`, `Notification { rule_id, title, message }`, `ApprovedShim { rule_id, shim_id, digest }`.
  - Policy is evaluated with action names: `theme.apply`, `avatar.set_state`, `mode.switch`, `notify`, `shim.run:<shim_id>`, `workflow.escalate`; target is `workflow:<manifest.id>`.
  - Policy effects: `Allow` proceeds; `Deny` records `Blocked`; `Escalate` raises a HOOTL `EscalationRequest` (with `metadata.policy_id` when supplied). Without a policy, L1/L2 actions auto-apply, a trusted L3 shim is returned as `ShimApproved` (never executed), and an untrusted/changed/unknown shim is `Blocked` and counted in `blocked_l3`.
  - The runner never spawns processes. The host (`uiflow-app`) must execute an `ApprovedShim` itself after its own gate.
- `WorkspaceState { active_theme_id, active_mode_id, avatar_state }` with `new()` / `Default` — engine-local runtime state; reusable by Wave 2.

## (b) Test summary

Verify command (run in a clean worktree from `origin/main`):

```
cargo test -p uiflow-engine && cargo clippy -p uiflow-engine --all-targets -- -D warnings
```

Result: 86 unit tests + 8 integration tests pass, 0 failed; clippy 0 warnings.

Coverage highlights:

- Patcher unit tests: JSONC surgical edits (existing/new keys, trailing commas/comments, single-line/empty docs, removals, invalid input, replace-file, diff preview), TOML lossless edits (comments/decor preserved, nested tables/inline tables/arrays, pointer paths, removals, invalid input), marker blocks (hash/Lua, idempotency, CRLF preservation, duplicate/unterminated marker rejection, escaping), managed headers (all styles, frontmatter-first `.mdc`, tamper detection, user-file refusal), unified diff, atomic write, backoff.
- Integration tests (`tests/engine_integration.rs`): WAL begin/commit records, content-addressed backups (dedup by digest), byte-identical multi-file rollback, delete+restore, idempotent undo, `undo_last` sequence, missing/empty/duplicate op handling, rollback refusal for superseded/modified/aborted transactions, interrupted-transaction recovery plus torn journal-tail repair, managed file writer outcomes/policies/rollback, end-to-end workflow load → skill projection across all default targets (frontmatter on line 1, managed header after it) + Cursor opt-in → trust approval/denial/auto-revocation → OSS policy HOOTL escalation, format-engine diff preview + marker blocks applied through transactions, custom policy escalation metadata.
- Skills unit tests: frontmatter parsing/updating/truncation/fallback plus block-scalar normalization, strict slug validation, target layouts, lazy opt-in Cursor `.mdc`, default projections, idempotent reprojection, no-clobber rules, workflow-to-skill compilation, trust digest/approve/check/revoke/corruption/auto-revoke persistence and cross-handle refresh.
- Workflow/rule/runner unit tests: loader validation rules, interpolation safety and non-re-interpolation, condition parser/evaluator and unsafe-expression rejection, mode switching and recursive-switch rejection, cooldown behavior, L1/L2 application, ESCALATE action, invalid template resilience, L3 blocking/approval/revocation, policy deny/escalate, L2-manifest shim rejection.

Not checked: live Wave 2 callers, real Windows share-lock contention (backoff is unit-tested; rename retry path is exercised only on normal renames), real agent runtimes consuming projected files, and concurrent multi-process access to the same patcher root (see below).

## (c) NEON_INTEGRATION_NOTES

1. **`uiflow-core` untouched.** No core files, schemas, root manifest, or other agents' files were edited. Local helpers that Wave 2 may want to reuse but that live in the engine (not core): `uiflow_engine::validate_workflow` (stricter than core `WorkflowManifest::validate`), `WorkspaceState`, `RuleEngine`, `WorkflowRunner`, `ConfigPatcher::recover_incomplete`, `ModeMachine`.
2. **State gap in frozen core:** `WorkspaceState` has no avatar *id*, only `AvatarState`. `ModeMachine::switch` returns `avatar_id` in `ModeTransition`; if Wave 2 needs to persist the active avatar id, keep it in the app/studio state or request a core extension later.
3. **Adapters (Agent B) can reuse the engine patcher** instead of maintaining parallel format engines: `JsoncPatcher`, `TomlPatcher`, `MarkerBlock` and `ConfigPatcher` are public. No duplicate format engine in adapters is needed for Wave 1 features.
4. **JSONC implementation detail:** uses `jsonc_parser::parse_to_ast` byte ranges and surgical text replacement (comments, trailing commas and untouched formatting are preserved). It does not use the optional `cst` feature of `jsonc-parser`. Existing nested objects are preferred; if a missing parent would be created but a flat dotted key (for example `"editor.tabSize"`) exists at that level, the flat key is updated/removed instead. Malformed JSONC returns `CoreError::Validation`; every edit is re-parsed and rejected with `CoreError::Internal` if it would produce invalid JSONC.
5. **TOML preservation:** `toml_edit::DocumentMut` keeps untouched formatting; replacing an existing scalar copies the old value's decor so surrounding spacing and trailing comments survive. JSON objects become inline tables for values, and missing intermediate path segments become tables. `null` values are rejected (`Validation`).
6. **Managed header contract:** the SHA-256 covers the payload bytes with the header line removed. Markdown/HTML uses `<!-- uiflow:managed sha256=... -->`; for skill/command Markdown and Cursor `.mdc` it is placed directly after the leading YAML frontmatter so `---` stays on line 1 (Claude Code, OpenCode and the other harnesses ignore frontmatter that is not at the top). TOML uses `# uiflow:managed sha256=...` on line 1 (Gemini commands); Lua (`--`) and INI (`;`) styles are available through `HeaderStyle`. `ManagedFile::inspect` handles line 1 or after leading YAML frontmatter. Projection and `write_managed_file` never touch files without the managed header, and leave locally edited managed files untouched unless `allow_modified_overwrite` is enabled. Frontmatter block scalars (`|`, `>`, with `-`/`+` chomping) are decoded and normalized to single-line quoted scalars so rewrites cannot corrupt them.
7. **Freebuff command path is best-effort:** Freebuff skills use `~/.agents/skills/<slug>/SKILL.md` (shared with Codex; a second identical projection of that shared path reports `unchanged` rather than writing twice). Freebuff has no documented local command directory in our research, so the engine uses `~/.freebuff/commands/<slug>.md`; re-check against the installed Freebuff version before relying on commands there. Cursor is opt-in (`Cursor.requires_opt_in() == true`, not in `DEFAULT_TARGETS`) and uses `.cursor/rules/<slug>.mdc` / `<slug>.command.mdc`.
8. **Trust digest scope and keys:** `shim_command_digest` is SHA-256 over canonical JSON of `{command, args, working_dir, env_allowlist, timeout_ms, opt_in_required, risk_level, sandbox_profile}`. Changing any of these auto-revokes the approval, and the revocation is persisted on the next `check`/dispatch. `approve`/`revoke` write `~/.uiflow/trust.json` via `atomic_write`; each operation refreshes from disk first, so another handle or a manual edit to `trust.json` is observed (last writer wins for simultaneous writes). Entries are keyed by shim id only, so use globally unique shim ids across workflows (for example `<workflow-id>-<shim-id>`) until a composite key is added.
9. **Runner tier semantics:** `rule.requires_tier` is a rule-level gate checked against `manifest.capability_tier`; each action is policy-evaluated at its own inherent tier (`ApplyTheme` → L1; `SetAvatarState`/`SwitchMode`/`Notify`/`Escalate` → L2; `RunShim` → L3). This lets L2 actions in an L3 rule auto-apply while only the shim escalates/blocks. With `OssDefaultPolicyEvaluator`, an approved L3 shim escalates for HOOTL instead of being handed to the host; without a policy it is returned as `ApprovedShim`.
10. **Journal/WAL details for UI and recovery:** journal is append-only JSONL at `~/.uiflow/state/journal.jsonl`; records are tagged with `phase` (`begin`, `commit`, `abort`, `rollback`). Staged temp files are `.<name>.uiflow-<pid>-<millis>-<seq>.tmp` next to the target and are fsynced before the `begin` record. A torn trailing journal line is dropped and repaired before the next append; `recover_incomplete()` should be called once at app startup. Deletes of missing files are recorded no-ops and rolling them back removes nothing. `rollback`/`undo` check for newer committed transactions on the same paths and for files modified after the transaction (via the recorded `new_sha256`), returning `CoreError::Validation` instead of clobbering; aborted transactions are already compensated and cannot be rolled back. `recover_incomplete` compensates interrupted `begin` records directly and bypasses those conflict checks.
11. **Concurrency limitation and known gaps:** `ConfigPatcher` serializes threads with an in-process mutex but has no inter-process file lock; `TrustStore` refreshes on each operation but simultaneous writers are still last-writer-wins. Wave 1 assumes a single app instance writes a given `~/.uiflow` root; if Studio and App can write concurrently, add an OS file lock around transactions/trust writes in Wave 2. Rollback restores through atomic rename, so a symlinked dotfile target is replaced by a regular file with the backup content (the link itself is not recreated).
12. **No execution surface:** the engine contains zero `unsafe`, no `unwrap()` in library code, and never spawns a shell or process. Shim execution remains entirely in the host, gated by `TrustStore` + the host policy evaluator.
