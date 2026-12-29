# Tasks

## 1. Core

- [ ] 1.1 Add a method on `Status` in `trailhead-model` for the statuses a claim can be stacked on (`in_review`, `approved`), and verify with a unit test over every status
- [ ] 1.2 Give each blocker in `Error::BlockedBy` its key and optional status, and build the message from them; verify with unit tests for: all up for review, mixed statuses, and a hidden blocker
- [ ] 1.3 Add `Store::claim_stacked` beside `Store::claim` over one private function, and skip the blocker check for the holder's own live claim; verify with tests in `crates/trailhead-core/tests/domain.rs` for every scenario of the plain, stacked, refused, re-claim and ready-queue requirements
- [ ] 1.4 Cover blockers outside the token's scope in `crates/trailhead-core/tests/scopes.rs`: the plain refusal shows no status or mention of stacking, and the stacked claim goes ahead

## 2. REST and client

- [ ] 2.1 Take `stacked` on `POST /v1/tasks/{task}/claim`, with a separate body for `renew`; verify in `crates/trailhead-server/tests/api.rs` that a stacked claim works, that an empty body and a `ttl` alone are plain, and that `blocked_by` in the error is still a list of keys
- [ ] 2.2 Describe `stacked` in the OpenAPI document, and verify `crates/trailhead-server/tests/openapi.rs` passes with `stacked` on the claim body and not on the renew body
- [ ] 2.3 Add `Client::claim_stacked` to `trailhead-client`, and verify through the CLI test in 3.1
- [ ] 2.4 Update `crates/trailhead-server/src/llms.txt`: `stacked` in the core loop, the dependencies section and the `blocked_by` error. Also correct "Only an `open` task can be claimed" in the same passage, which is out of date. Verify the server's `llms.txt` tests pass

## 3. CLI and MCP

- [ ] 3.1 Add `--stacked` to `trailhead claim`, with help that says when to use it; verify with a CLI test that a plain claim is refused with the hint and `--stacked` then succeeds
- [ ] 3.2 Add `stacked` to the MCP `claim` tool; verify in `crates/trailhead-server/tests/mcp.rs` that the refusal carries the hint and the stacked call succeeds

## 4. Guidance

- [ ] 4.1 Update `docs/concepts.md` (dependencies and claims) and `docs/PLAN.md` (the statuses paragraph and an entry in the Decisions log), and verify `mise run docs` builds
- [ ] 4.2 Add a line to `AGENTS.md` under "Tracking work": claim the next layer of a stack with `--stacked` rather than removing the dependency, and not when the blocker is a decision waiting for a person. Verify it matches the CLI help

## 5. Integration checks

- [ ] 5.1 Run `cargo test -j 4`, `cargo clippy --all-targets -j 4`, `cargo fmt --all --check` and `cargo machete`, and verify all are clean
- [ ] 5.2 Run `cargo test -p trailhead-control --test simulation` with `SIM_SEEDS=5000`, since re-claiming changes under the factory, and verify it passes
- [ ] 5.3 Try it against a scratch server from the dev build: two tasks, the first blocking the second and in review; verify the refusal, the stacked claim, and that the dependency is still there

## Workflow follow-up

- Verify the change, then archive it in the same PR as the code.
