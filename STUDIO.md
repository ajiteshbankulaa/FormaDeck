# FormaDeck Studio

Studio is a Rust and React desktop workspace for inspecting repositories, running local agents and returning to earlier conversations.

## Run the desktop app

Install the Tauri 2 prerequisites, Node.js, Rust and the Tauri CLI. From apps/uiflow-studio run `npm ci` and `cargo tauri dev`. The browser preview has no native CLI bridge.

Hover over the handle and click to pin. Use the composer gear to scan installed CLIs. Authenticate with the vendor CLI in a terminal first. On Windows the packaged Codex executable takes precedence over npm. Selection verifies discovery only. Send a short prompt to test account access.

## Use the rail during a task

1. Hover to peek, click the handle to pin or press Escape to dismiss. In Settings, enable Ctrl/Cmd + Shift + Space to summon Inbox and focus the composer. Check the selected repository before sending.
2. Open **Connections** and choose **Use in chat** for a detected CLI. Studio has adapters for Codex, Claude Code, Gemini CLI, OpenCode, [GitHub Copilot CLI](https://docs.github.com/en/copilot/reference/copilot-cli-reference/cli-command-reference) and cursor-agent. A detected executable still needs a compatible version and login. GitHub CLI supplies CI runs.
3. For Freebuff, VS Code or another interactive app, type a draft, then choose **Copy & focus** on a running window in Windows. Paste it yourself. **Add app** watches a process by executable name. It cannot read the app's conversation or grant it permissions. An editor extension alone does not enable managed chat.
4. Pick **New task** to set a runtime limit, optionally isolate work on a new branch, and choose permissions. Codex defaults to read only. Workspace write is opt-in. [Claude Code](https://code.claude.com/docs/en/cli-reference) offers plan mode and an estimated per-turn USD limit on supporting versions. Other agents follow their local policies. Reported cost excludes agents without cost data.
5. Choose **Parallel review** to send the same prompt to multiple installed agents in the same folder. Each run can incur usage charges. For dependent work, choose **After** in a single task. Review the handoff when ready and optionally include the last response. Pending work can be paused or canceled. Launching always takes a click.
6. A violet ring means work is running. An amber diamond means a reply, approval or handoff is waiting. A red triangle flags failure. Set attention sound and notifications independently. Open Inbox to reply, allow once, deny, stop a managed run or confirm **Stop all**. Replies resume sessions when a successful turn ends in a question mark. Approvals come from the embedded broker or daemon. External terminal prompts stay in their own apps.
7. Open **Review changes** to inspect the working tree and recent commits. Counts cover the displayed tracked files. The list is limited to 80 files. Expand a file and choose **Draft instruction**. Attaching the displayed diff is optional. Check content and destination before sending. The workspace includes other people's edits and agents may independently access files.

## Architecture

```mermaid
flowchart LR
  UI[React composer] -->|typed request| Bridge[Tauri command]
  Bridge -->|stdin| CLI[Local CLI process]
  CLI -->|JSON lines| Decoder[Rust event parser]
  Decoder -->|private IPC channel| UI
  UI --> History[(WebView storage)]
  History -->|session ID and workspace| UI
```

Provider events arrive as the CLI emits them. Codex emits completed messages and progress events. Gemini and Claude can emit text deltas. OpenCode emits text parts. Shell commands use the separate single-command path. Changing providers or projects starts a separate conversation. Returning to a thread restores its provider and project. CLI session retention controls whether old sessions can resume.

Chats, command output and queued prompts are saved unencrypted in the local WebView. Avoid pasting secrets. Agent processing follows each provider's account, permissions and network settings. The transcript viewer for externally discovered sessions is separate from Studio-created chats.

## Sandbox billing

Use Node 22+ in apps/billing. Run `npm ci` and `npm test`. Set STRIPE_SECRET_KEY in the server process environment using a Stripe sandbox secret. Run `npm start` and open Stripe test checkout from Studio settings. Never put billing secrets in Vite or Tauri. The service binds to 127.0.0.1 on port 4242 and rejects live keys.

The proposed USD 12 monthly plan tests willingness to pay for managed coordination. Checkout verifies the returned test subscription against Stripe. Production launch still requires customer authentication, a durable entitlement store, signed webhook processing, cancellation management and deployment. No features are paywalled.

## Verification

Run `npm test` and `npm run build` in apps/uiflow-studio. Run `cargo test --lib` in src-tauri. For a live smoke test, start a new conversation, give it a made-up marker, restart Studio and ask for the marker without repeating it. Check that another agent starts without the previous session ID.
