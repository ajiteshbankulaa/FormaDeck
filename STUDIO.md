# FormaDeck Studio

Studio is a Rust and React desktop workspace for inspecting repositories, running local agents and returning to earlier conversations.

## Run the desktop app

Install the Tauri 2 prerequisites, Node.js, Rust and the Tauri CLI. From apps/uiflow-studio run `npm ci` and `cargo tauri dev`. The browser preview has no native CLI bridge.

Hover over the handle and click to pin. Use the composer gear to scan installed CLIs. Authenticate with the vendor CLI in a terminal first. On Windows the packaged Codex executable takes precedence over npm. Selection verifies discovery only. Send a short prompt to test account access.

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

Chat contents, including command output, are saved unencrypted in the local WebView. Avoid pasting secrets. Agent processing follows each provider's account, permissions and network settings. Codex runs in read-only mode. The transcript viewer for externally discovered sessions is separate from Studio-created chats.

## Sandbox billing

Use Node 22+ in apps/billing. Run `npm ci` and `npm test`. Set STRIPE_SECRET_KEY in the server process environment using a Stripe sandbox secret. Run `npm start` and open Stripe test checkout from Studio settings. Never put billing secrets in Vite or Tauri. The service binds to 127.0.0.1 on port 4242 and rejects live keys.

The proposed USD 12 monthly plan tests willingness to pay for managed coordination. Checkout verifies the returned test subscription against Stripe. Production launch still requires customer authentication, a durable entitlement store, signed webhook processing, cancellation management and deployment. No features are paywalled.

## Verification

Run `npm test` and `npm run build` in apps/uiflow-studio. Run `cargo test --lib` in src-tauri. For a live smoke test, start a new conversation, give it a made-up marker, restart Studio and ask for the marker without repeating it. Check that another agent starts without the previous session ID.
