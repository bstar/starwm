# STAR/FLUX · Project handoffs

**First assignment.** Review `docs/automation.md`, `docs/agent-lifecycle.md`, `docs/attention.md`, `src/agent_cli.rs`, `src/portfolio_agent.rs`, `src/automation.rs` and `src/automation/journal.rs`. Trace one proposed handoff from a FOLD project to CORE and back using disposable projects and a fake agent. Return the current API gaps, a proposed record and two UI options for reviewing, accepting and tracking a task. Keep this separate from the FLUX renderer migration.

## Existing facilities

The portfolio agent can work across directories. The automation API already supports `projects.list`, `panes.create`, `panes.get`, `panes.send`, `panes.wait`, `agents.live` and `events.subscribe`. It supports guarded process identities and journaled writes. The inbox already collects attention across sessions. A new handoff should be a durable project task that survives changing agents and closing the viewer.

## Proposed interaction

1. Select **Hand off to project** from a task or project menu. Pick the destination session, project and repository. Preview the exact prompt, allowed paths, requested outcome, dependencies and maximum follow-up work. Show the resolved host and checkout.
2. Default to **Draft**. **Send for review** posts a pending card to the target project. **Run once** authorizes one prompt to a dedicated agent. A project may explicitly opt into narrowly scoped automation for known senders, task types and budgets. A request to implement a change never grants permission to answer approval dialogs.
3. Show the originating task, assigned agent, last reported state, elapsed time and blocker in both projects. Questions return to the sender's inbox with a link to the exact task. Completion includes evidence and a review action. Accepting a result may unblock an already authorized dependent task.
4. Make every action keyboard accessible in the native inbox. Keep tasks accessible through the headless automation API with the viewer detached.

## Delivery contract

Proposed methods are `handoffs.create`, `handoffs.list`, `handoffs.accept`, `handoffs.cancel` and `handoffs.report`. They are not installed commands. Extend the existing API and event stream. Start with a local queue, status and preview. Add guarded one-shot execution only after the failure cases pass.

- Store the task ID, parent, sender and recipient project IDs, session, host, canonical repo root, base revision, prompt version, scope, dependencies, expiry, attempt limit, assigned run identity and result references in private FLUX state. Give each write its own UUID operation ID. Reuse that ID for transport retries of the identical write.
- Revalidate the destination at acceptance and dispatch. Treat the project label as a hint. Block ambiguous, missing or changed roots, unexpected remotes and conflicting writers. A project rooted above a repository needs an explicit reviewed binding to that child. Resolve remote paths on their owner. Never send the full transcript or credentials by default.
- Create a dedicated FLUX-owned pane with explicit `directory` and a configured agent argument vector. Require a fresh, healthy registered idle agent and the expected process, epoch, run and boot identity from `panes.get`. Reject a shell fallback, busy agent, approval screen, stale state or unsupported imported pane. Do not paste into an existing interactive conversation.
- Send one bounded prompt through guarded `panes.send`. Use its durable operation ID. The convenience CLI can press Enter again after a stall. Avoid that behavior for unattended tasks. A successful input write is only a delivery receipt. Require a correlated acknowledgement from the intended run, then a result with changed files, tests, evidence, commit IDs and unresolved risks. Never infer success from silence or an idle pane.
- Track draft → pending → accepted → dispatched → acknowledged → running → review → complete. Distinguish blocked, cancelled, expired, failed and indeterminate. On uncertain delivery reconcile the existing receipt before any retry. Cancel queued work directly. For running work request cancellation and await confirmation. Never kill a shared pane.
- Start with one active writer per checkout, one attempt, one hop, no recursive delegation, explicit budget and expiry. Reject cycles. No automatic merges, approvals or cross-project execution from agent output. Keep previews and results as data. Exclude private contents from notifications and logs.

## Acceptance exercise

Use two disposable projects. Hand off a fixture request, replay the same operation ID, disconnect the frontend and confirm exactly one accepted result after reattach. Change the pane identity between lookup and delivery, replace an agent with a shell, leave a draft in an existing pane, simulate lost acknowledgement, exhaust the budget, cancel a pending task and reject a cyclic dependency. Verify zero input to unrelated panes in every case. Repeat using an isolated SSH controller before enabling remote execution.
