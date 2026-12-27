# FormaDeck product strategy

Proposal for validation. No paid features or licensing changes are implied.

## Start with one repeatable workflow

A developer asks one agent to implement a fix in an isolated worktree. A second agent reviews the diff and the test output. The developer sees one approval request with the exact files, current commit and remaining risks. They can resume after restarting Studio.

Start with Codex and Claude. Keep the worktree, prompts, transcript and test results local by default. Transfer only the context the user selects. Invalidate the approval if the reviewed diff changes.

## What compounds over time

1. Maintain an automated compatibility matrix for CLI versions, operating systems, cancellation, session recovery and output parsing. Publish results alongside releases.
2. Give workflow authors signed releases, reproducible tests and visible permissions. Build a trusted directory with verified maintainers and compatibility history.
3. Let teams distribute reviewed workflow versions, route approvals to the right person and retrieve evidence from earlier runs. Keep exports available.

## Commercial boundary

Keep local execution, agent adapters, workflow authoring, local policy enforcement and local audit history open. Sell managed coordination through an optional service with server-side entitlements. Avoid putting credentials or private service logic into the desktop bundle.

Test a paid team plan first. Recruit five teams that already use multiple coding agents. Measure successful handoffs without manual copying, repeat usage in week two and how often someone else reviews a run. Ask for a paid pilot before investing in billing or hosted runners. Collect aggregate counts with consent and exclude code and prompt content.

## Release checklist

Confirm license coverage for Studio, crates, packs and third-party assets. Include the applicable license text and notices with distributions. Publish a brand policy and sign official builds.

References include the [Apache 2.0 terms](https://www.apache.org/licenses/LICENSE-2.0) and [GitLab's tier structure](https://about.gitlab.com/pricing/).
