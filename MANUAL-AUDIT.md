# FormaDeck pre-release audit

Use a disposable repository, a separate local account and test credentials. Record the build SHA, Windows scaling, provider CLI versions and the evidence for each check. Release only the controls verified on that platform.

## Blockers before distributing a build

| Area | Read first | Manual evidence to collect |
|---|---|---|
| Desktop trust boundary | [Tauri configuration](apps/uiflow-studio/src-tauri/tauri.conf.json), [capabilities](apps/uiflow-studio/src-tauri/capabilities/default.json), [command registration](apps/uiflow-studio/src-tauri/src/lib.rs) | Review the null CSP, allowed windows, navigation and IPC exposure. Verify remote or untrusted content cannot invoke local commands. Set a production CSP before distribution. |
| Local execution | [CLI launcher](apps/uiflow-studio/src-tauri/src/chat.rs), [native bridge](apps/uiflow-studio/src-tauri/src/bridge.rs) | Check executable provenance, selected working directory and effective provider sandbox on first run and resume. Confirm shell is an explicit choice. Review the legacy quick-command path separately. Never infer operating system isolation from a label. |
| Stop controls | [Registry](apps/uiflow-studio/src-tauri/src/supervisor.rs), [CLI process group](apps/uiflow-studio/src-tauri/src/chat.rs) | Launch two disposable tasks and an unrelated terminal. Stop one, then confirm Stop all. Verify descendants exit, observed sessions survive, timeouts work and a restart does not show stale running tasks. Check provider-side work separately. |
| Approval routing | [Studio daemon](apps/uiflow-studio/src-tauri/src/daemon.rs), [embedded bridge](apps/uiflow-studio/src-tauri/src/bridge.rs), [control service](crates/uiflow-control/src) | Verify tokens and loopback binding. Exercise embedded-only and daemon-only requests, duplicate IDs, expiry, two simultaneous reviewers, rejection and failed delivery. Match the request ID, exact action and target to the audit entry. A permission decision must never be inferred from a chat answer. |
| Destructive actions | [Native Git, Docker and process commands](apps/uiflow-studio/src-tauri/src/bridge.rs) | Confirm worktree removal, all-file staging, container restart and port-owner termination act on the intended target. Review PID reuse and unrelated files. These are separate controls from managed Stop all. |
| Local privacy | [Conversation persistence](apps/uiflow-studio/src/components/CommandRail.tsx), [handoff](apps/uiflow-studio/src/components/Handoff.tsx) | Chat, command output and queued prompts reside in plaintext WebView storage. Test concurrent dock and popout updates, quota exhaustion and workspace changes. Confirm handoff output is opt-in. The destination CLI may independently read the shared working tree. Establish retention, deletion and redaction before team rollout. |

## UX and integration checks

1. Test both edges at 100%, 125% and 150% scaling. Verify the 68 logical pixel handle does not intercept clicks above or below it. Leave while editing, return during closing, pin, unpin, press Escape, and check reduced motion.
2. Use a disposable marker to verify session continuity. Confirm a question goes to the correct agent after switching threads. The current detector uses a successful resumable turn ending in a question mark. Test false positives, rhetorical questions and structured provider prompts separately.
3. Trigger an approval while collapsed. Verify one desktop notification per new request, no prompt text on the lock screen, and usable badges when notifications are disabled. Test Windows notification settings and packaged builds. The development host may have a different notification identity.
4. Launch a task with a new worktree. Queue a dependent review. Failed or paused dependencies must not launch. Compare the exact selected output and destination before sending. Verify a second reviewer cannot launch the same task twice.
5. Review [billing](apps/billing/server.mjs) independently. Sandbox checkout is a test harness. Before commercial use require authentication, verified subscription lifecycle webhooks, idempotent fulfillment, entitlement revocation and a hosted secure deployment.
6. Check [license coverage](LICENSES) and dependency notices. Verify packaging and signing separately. The desktop development build is not a signed installer.
7. Check [tool discovery](apps/uiflow-studio/src-tauri/src/connections.rs) and [Connections](apps/uiflow-studio/src/components/Connections.tsx). Try a running Freebuff window, a CLI-only installation, an extension without a CLI and a custom executable name. Verify clipboard writes require **Copy & focus** and no text is submitted automatically. Check each adapter with a signed-in and signed-out CLI.
8. Check [Review](apps/uiflow-studio/src/components/Review.tsx) with staged, unstaged, ignored, binary, renamed, untracked and symlink files. Switch repositories while a patch is loading. Confirm the previous patch cannot enter a different file's draft. Inspect a diff for private data before attaching it.
9. Exercise parallel runs and handoffs in a scratch workspace. Verify unique conversations, the eight-run ceiling, individual failures, provider-specific permissions and per-turn costs. Confirm question replies and handoffs use the intended directory.
10. Check the [edge signal](apps/uiflow-studio/src/App.tsx), [sound](apps/uiflow-studio/src/lib/control.ts) and shortcut in both windows. Test muted audio, reduced motion, shortcut conflicts, cold restart and repeated requests. Verify sound and OS notification preferences work independently.

## Reproducible checks

From apps/uiflow-studio run `npm test`, `npm run build`, and `cargo test --manifest-path src-tauri/Cargo.toml --lib`. From apps/billing run `npm test`. Automated tests do not certify provider permissions or Windows notification delivery.
