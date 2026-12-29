# Proposal

Trailhead task: TRAIL-1077.

## Why

`claim` refuses a task while any blocker isn't `done` or `cancelled`. In a stack of PRs, each layer's blocker sits in review until the whole stack merges, so an agent can't claim the next layer. Agents get around this by deleting the dependency (19 of the 31 links agents have removed had a blocker in review) or by doing the work without a claim. Either way, Trailhead loses the order of the work or the record of who is doing it.

## What Changes

- A claim can be made **stacked**: `trailhead claim KEY --stacked`, `"stacked": true` in REST, `stacked` in MCP. A stacked claim goes ahead when every unfinished blocker is `in_review` or `approved`.
- A plain claim is still refused while the task is blocked. When a stacked claim would work, the refusal says so.
- A stacked claim that is refused names only the blockers in its way.
- The text of a `blocked_by` refusal gives each blocker's status, except for blockers outside the token's scope.
- Claiming a task you already hold no longer checks its blockers, matching `renew`.

Not changing: what `ready` returns, what the factory picks up, how blocked tasks are shown, and the `blocked_by` error code and field.

Out of scope: the factory building stacks itself, and restoring dependencies that were already removed.

## Capabilities

### New Capabilities

- `claims`: taking a lease on a task. This change specifies only how a claim treats the task's blockers. Leases, expiry and release get their requirements when a change first touches them.

### Modified Capabilities

None. There are no specs yet.

## Impact

- **API:** `POST /v1/tasks/{task}/claim` takes an optional `stacked`. Existing requests behave as before, apart from the re-claim change and the refusal's text.
- **CLI and MCP:** a new `--stacked` flag and a new `stacked` argument on the `claim` tool.
- **Crates:** `trailhead-core`, `trailhead-client`, `trailhead-server`, `trailhead`. The contents of `trailhead_core::Error::BlockedBy` change, which breaks anyone matching on it.
- **Docs:** `docs/PLAN.md`, `docs/concepts.md`, `llms.txt`, `AGENTS.md`.
- **No migration**, and no change to `trailhead-control`'s code.
