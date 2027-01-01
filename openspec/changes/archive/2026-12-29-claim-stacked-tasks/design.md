# Design

## Context

See proposal.md for why, and specs/claims/spec.md for the behaviour.

- The check is in `Store::claim` (`crates/trailhead-core/src/claims.rs`), inside the write transaction. `unfinished_blockers` already loads each blocker in full, status included, so no new query is needed.
- About 70 calls, nearly all in tests, use `Store::claim(ctx, task, ttl)`.
- The factory claims through `CoreTracker` and `RestTracker`. It picks tasks from `ready` and `reworks`, which both leave blocked tasks out, and a worker starts a new task from the base branch. A factory claim past a blocker in review would build without the code it depends on.
- The CLI and MCP print the server's error message as it stands, so whatever the message says reaches every client.

## Goals / Non-Goals

**Goals:**
- One rule in core that REST, MCP and the CLI all pass through.
- Factory claims stay plain without the factory having to do anything.

**Non-Goals:**
- Recording that a claim was stacked. The dependency and both tasks' events already show it.
- A field in the error body that says stacking would work. The message is enough for an agent, and a field can be added later.

## Decisions

**A second method, not a new parameter.** `Store::claim_stacked(ctx, task, ttl)` joins `Store::claim`, and both call one private function that takes the flag. `Client` gets the same pair. The `Tracker` trait doesn't change, so the factory can't make a stacked claim by accident.
- *A `stacked: bool` parameter on `claim`:* touches about 70 calls and reads as `claim(ctx, key, None, false)`.
- *A `ClaimOptions` struct:* the same churn, for two options.

**`Error::BlockedBy` carries a status with each key.** It becomes a list of `{ key, status: Option<Status> }`, with `None` for a blocker outside the scope. The message is built from the list alone, and mentions stacking when every entry has a status and each is `in_review` or `approved`. That covers three cases without a separate flag:
- A hidden blocker has no status, so stacking isn't mentioned.
- A refused stacked claim lists only blockers in other statuses, so stacking isn't mentioned.
- A mix of statuses doesn't mention it either.

The alternative was a `stackable` flag beside the keys, which could disagree with them. The JSON `blocked_by` field stays a list of keys.

The message names both forms, since every client shows the same text: ``blocked by TRAIL-1064 (in_review); to build on work still in review, claim it stacked (`--stacked`, or `stacked: true`)``.

**One place says which statuses can be stacked on.** A method on `Status` in `trailhead-model`, used by the claim check and the message, so the two can't drift apart.

**The holder's own claim skips the check.** `claim` already works out whether the caller holds the task (`mine`), so the blocker check runs only when they don't. `renew` has never checked. Without this, an agent on layer 2 would be refused its own task whenever layer 1 went into rework.

**REST gets its own body for `claim`.** `claim` and `renew` share `ClaimBody` today. `stacked` means nothing to `renew`, so `renew` gets a body with only `ttl`, and the API document doesn't offer it there.

## Risks / Trade-offs

- [Layer 1 changes in review after layer 2 has started] → Accepted: that's how stacked PRs work, and the claim asked for it. Layer 2's holder keeps the claim and rebases.
- [An agent adds `--stacked` out of habit and starts on a design waiting for a decision] → The refusal comes first and gives the status, `ready` never offers the task, and the docs say when not to use it.
- [A newer CLI against an older server] → The older server ignores the unknown field and refuses the claim as it does today. Nothing is claimed wrongly.
- [Matching on `Error::BlockedBy` breaks for users of the published `trailhead-core`] → Accepted before 1.0. Inside the workspace the compiler finds every use.
