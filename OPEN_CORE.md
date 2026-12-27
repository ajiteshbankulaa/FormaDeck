# FormaDeck Open-Core Model

FormaDeck uses an **Open-Core** model designed for maximum developer trust and sustainable enterprise development.

## Open-Source Core (`MPL-2.0`)
Everything that runs locally on a developer's machine and reads local project files or transcripts lives in the open-source core:
- Edge Command Rail desktop app (`apps/uiflow-studio`)
- Universal read-only session discovery (`sessions.rs`)
- Folder → Chat UI & Option C focus-locked Attention Queue
- Built-in local `formadeck-mcp` server (`swarm.rs`) with advisory file locks, shared blackboard, `ask_human`, handoffs, and verification receipts
- Project Governance rule scanner/sync (`governance.rs`)
- Offline-capable license verifier (`licensing.rs`)

## Commercial Tiers (Stripe-backed)
Commercial billing and hosted/enterprise services live outside the MPL-2.0 core (e.g., `services/billing/`):

| Tier | Target | Capabilities |
| --- | --- | --- |
| **Free** | Solo developers | Full Edge Command Rail, universal session sync, Option C Attention Queue, local Runtime/Docker drawer, `formadeck-mcp` local locks & `ask_human`. |
| **Pro** | Power solo & swarm devs | Unlimited swarm coordination, Shared Blackboard, automated handoff pipelines, cross-tool rule sync, Autonomous/AFK policies with spend caps, Slack/Discord remote escalation bridge. |
| **Team / Enterprise** | Engineering orgs | Signed JSON/CSV compliance audit exports, shared team policy templates, org-wide cost & velocity reporting, centralized MCP & secret brokering, SSO/RBAC. |

## Security Note
Never commit real Stripe secret keys (`sk_live_...`, `sk_test_...`), webhook secrets (`whsec_...`), or OAuth codes (`oac_...`) into this repository. Use `.env` (gitignored) or your deployment platform's secret manager.
