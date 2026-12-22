# Agents: daemon, profiles and context

> **Design note.** It records decisions and intent; where it says something is built or not, check the code if it matters.

A small daemon in every sandbox owns a typed contract with the control plane; the coding agent is a `Harness` plugin behind it. Profiles decide which harness, provider and model each role uses. The daemon is `trailhead-daemon` (`factoryd` was a placeholder; see [naming.md](naming.md)).

## Harness boundary

Proposal: contract + adapters, starting with one CLI-agent adapter.

| Option | What it means | Gains | Costs |
| --- | --- | --- | --- |
| Wrap CLI agents | Run Claude Code, Codex, etc. as subprocesses | Best agents on day one; inherit their improvements | Each has its own config and output format; harder to checkpoint mid-run |
| Own agent loop | A Rust agent loop | Full control of tools, budgets, per-tool-call checkpoints | You maintain a coding agent |
| Contract + adapters | The daemon speaks one protocol; adapters wrap CLI agents or an own loop | Swap agents per task type; one event stream | One more layer to design |
| Claude Managed Agents | Anthropic runs the loop; tool calls execute inside a Sprite ([guide](https://docs.sprites.dev/integrations/claude-managed-agents/)) | Less to build | Less control of the loop |

## The contract

Decided: strongly typed. Shared Rust types for every message between the control plane and the daemon (`trailhead_factory::daemon`), serialized over Iroh. Built in M3 (`trailhead-daemon`).

- **In:** `Prepare` (repo, base branch, `setup` check), then `Run` (task spec, repo and branch, model and endpoint, step limit, required checks with their commands, hosts that must be blocked, Trailhead sub-agent token, and the repo's `[factory.shots]` when it has one: an optional field, so a daemon from before it takes no pictures and a control plane from before it asks for none).
- **Out:** `Prepared`, or a `Report` (result, check results, usage totals), or `Failed` with a typed error. A planner's run (TRAIL-1669) carries `plan` (the ask and the plan as the engine holds it) and its result is `RunResult::PlanTurn`, which the daemon writes nothing for: the control plane acts on it as the run's sub-agent, which still holds the claim. Both are additions a daemon from before can't speak; the version check below replaces such a daemon before it is asked.
- **Version:** `Version` asks which build is running; the daemon answers `Version` with its crate version and the SHA-256 of its executable. Before `Prepare`, the control plane compares that with the binary it uploads and, on a mismatch (or a daemon too old to answer), restarts the daemon with `Compute::start` and checks again, failing the prepare if it still differs.
- **Stream:** `Event`s while a run goes (step started, tool call, usage per model call, needs input).
- **Control:** `Cancel`. Pause and checkpoint-now stay with the control plane, which checkpoints through `Compute`.
- **Wire.** ALPN `trailhead/daemon/0`. One bidirectional stream per request, framed as a 4-byte big-endian length plus JSON.
- **Who dials.** The control plane dials the daemon. Each daemon's iroh key is HMAC-SHA256 of the control plane's master key and the sandbox name, so the control plane can reach any of its daemons, including after a restart, without storing addresses. The daemon gets its key and the control plane's endpoint id in a 0600 secrets file, which stays so a supervised restart can read it again, and refuses every other peer.
- **Getting in.** `Compute::start` uploads the daemon binary (24.5 MB release build) and the secrets file and runs it as a supervised Sprites service.
- **Losing the control plane.** A run outlives its stream. Each run has an id (the run name, such as `trail-103-a5`), and the daemon keeps every event and the final report. If the stream drops, the control plane redials and sends `Attach { run, seen }`; the daemon replays the events after `seen` and carries on. Until an event has arrived it sends the same `Run` again instead, since the first may never have reached the daemon; one that did get it joins the run it started, which it records before waiting for the lockdown (TRAIL-1769). A control plane that stops on purpose cancels its runs first (`Daemon::shutdown`, up to 15 seconds), so the wait applies only to drops and crashes. If no control plane reattaches within five minutes, the daemon cancels the run, which also stops the checks before anything is published, and the control plane's reconcile requeues the task. A control plane that restarts reattaches too (TRAIL-137): reconcile finds a task in progress under its run's sub-agent on a busy pooled sandbox, sends `Attach { run, seen: 0 }`, prices the replayed usage on top of the spend of earlier runs, and counts the wall-clock budget from the run's recorded start (`started` in the task's metadata). A daemon that no longer knows the run fails the attach, and the task goes back to the queue without using the attempt. Prepare works the same way without ids: it runs on its own task in the daemon, the control plane asks again after a drop, and a repeated request joins the prepare already running instead of starting a second build in the same checkout.

The Claude Code harness (`trailhead-harness-claude-code`) runs `claude --print --output-format stream-json` in the checkout, with `ANTHROPIC_BASE_URL` set to the run's endpoint and a placeholder key. It ends with structured output against a per-role schema (`done`, `already_done`, `needs_input` or `failed` for workers, where `already_done` carries the evidence that the work is on the base branch already and parks the task on the first run with a question offering to close it, not counting as a give-up; `approve` or `request_changes` for reviewers). A worker's `done` also carries a `title`: a conventional commit title (`type(scope): message`, type one of feat, fix, perf, refactor, docs, test, chore, ci, build; scope the crate or area). The harness checks it against the `cliff.toml` types and appends the task key, giving `fix(factory): send the prompt on stdin [TRAIL-226]`; a missing or invalid one falls back to `chore: {task title} [{key}]` with a logged warning, so the PR still opens. That line is the subject of the commit and the title of the PR, and rework commits use the same convention. The reviewer is asked to check the title fits the change and to request changes if it doesn't. A reviewer's answer may also carry `follow_ups`: non-blocking suggestions, each with a `title`, an optional `description` and an optional `priority` (1 to 4). On an approval the daemon files each as a task in the reviewed task's project through the sandbox's sub-agent, unqueued (a person decides what the factory takes on), with the source task and PR named in its description, and lists the new keys in the review comment on the PR. A title that matches an open task (ignoring case) is reused rather than filed again, at most ten are filed per review, and one that can't be filed is logged and skipped without failing the review. A request for changes files none, since the rework may fix them. The step limit is enforced by killing the CLI, and a worker's changes are everything that differs from where the run started.

A planner (TRAIL-1669) runs without a schema: it ends each turn by writing a JSON file, `turn.json`, at a path the daemon gives it outside the checkout (`<checkout>.plan/<task>/`, also in `TRAILHEAD_PLAN_TURN`), and a missing or unreadable file fails the run. Its prompt is the planner's rules (plan, don't build; read the repo and its guides first; ask every question in one message, and only ones that change the plan; a spec; tasks of one PR each with acceptance criteria, in dependency order and one level deep, each with a proposed grade by how far the damage reaches and a line why; an app's README kept by its tasks; no commits), the ask, the spec as it stands, the conversation (the planner's messages and the person's replies are its answered questions), and the plan as the engine holds it, said to be the truth over its memory. The harness keeps the Claude Code session id in `session` beside the turn file; the next turn resumes it with only the person's reply and the plan, and starts a new session with the whole prompt when there is no file or Claude Code no longer has the session.

The prompt is the task's title and description, then what people have said on the task, because `trailhead` isn't installed in the sandbox and the agent can't read comments itself: a "Questions you asked earlier and the answers you got" section (each resolved question with its answer) and a "Decisions and notes on this task" section (`decision` and `note` comments, oldest first, with author and date). The control plane fetches them from the tracker at the start of each run and leaves out the factory's own bookkeeping (comments by `factory/...` agents other than their questions). Either section is left out when empty. The two together are capped at about 6 KB: past that the oldest notes are dropped. After them come the previous failure, when there was one, and a reviewer's requested changes.

## Agent profiles

Decided: every run uses a named profile binding a role to a harness, a provider, a model and default limits. Profiles live in each repo's factory file. Tasks pick a profile; nothing hard-codes a model.

The Rust orchestrator stays deterministic. Model-driven "orchestration" means a planner agent proposing Trailhead tasks; the control plane decides whether to schedule them.

| Role | Default model | Typical work |
| --- | --- | --- |
| Planner | Fable (this repo's profile) | Talk a spec task through with a person, write the spec and its subtasks with acceptance criteria and a proposed grade each (built, TRAIL-1669) |
| Worker | Sonnet | Implement a task, fix failing checks, respond to review |
| Reviewer | Sonnet or Opus by grade | Review a diff against the task, and raise its grade if warranted; Opus for grades 3 and 4 |
| Utility | Haiku | Summarize logs, draft PR text, classify failures, update status |

```toml
[factory.profiles.worker]
role     = "worker"
adapter  = "claude-code"        # or codex, own-loop, ...
provider = "anthropic"
model    = "sonnet"             # resolved to a model id per provider
budget   = { usd = 5, minutes = 60, steps = 40 }
escalate_to = "worker-opus"     # after repeated failure
stall_timeout = 5               # minutes of agent silence before the run fails as a stall (default 5, at least 1; 0 is rejected when the config loads)

[factory.profiles.utility]
role     = "utility"
adapter  = "own-loop"
provider = "anthropic"
model    = "haiku"
budget   = { usd = 0.25, minutes = 5, steps = 5 }
```

- **Stalls (TRAIL-173).** The daemon sends a `Heartbeat` event every 30 seconds while connected, carrying how long the agent has been quiet: no steps, tool calls or output, not counting a tool call still running (the harness reports `ToolResult` when one ends) or the checks after the agent. When that reaches the profile's `stall_timeout`, the control plane cancels the run and fails it like an infrastructure failure, so the attempt is given back. Because the daemon keeps the count, a reattach doesn't restart it. Heartbeats are sent live to the connected control plane and kept out of the replay log, so a reattach never receives stale ones; a stalled run whose daemon ignores the cancel is cut off like any other breach.
- **Model aliases.** `fable`, `opus`, `sonnet`, `haiku` resolve to concrete ids in one table per provider, so upgrading a model is one line and other providers map the same aliases.
- **Escalation, not guessing.** A task starts on its profile; repeated failure or a stall escalates to `escalate_to`, and the escalation is logged. Not built: `escalate_to` is read and checked, and nothing acts on it yet.
- **Different model for review** where possible, to avoid shared blind spots.
- **Utility calls run in sandboxes too**, through the same connectors, so the control plane never holds a model key.
- **Profile changes are policy changes.** Moving work to a cheaper profile or raising a budget is loosening and needs a human; see [review.md](review.md).

## Specs and agent context

Decided: specs come from humans, written together with an AI, and enter through Trailhead, the source of truth.

- **Where specs start.** In Trailhead, a chat, or a doc; later imported one-way from Jira (Trailhead's planned importers). Committing an approved spec to a repo is an ordinary task whose output is a markdown file.
- **Spec stage.** A human starts a spec; a planner agent drafts, asks questions and revises; the human approves. The approved spec is the source of acceptance criteria.
- **Task spec.** Goal, acceptance criteria, link to the parent spec, profile, grade hint, budget.
- **Repo context.** `AGENTS.md` for conventions, plus the factory file for stack, checks, profiles and policy.
- **Per-profile context.** Each profile names its instruction files and skills. Reviewers get the task, diff and check results, never the author's transcript. A reviewer's checkout is the PR's head branch with `origin/<base>` fetched, so it can read the diff against the base.
- **Typed model decisions.** Where a model makes a decision the factory acts on (grade raise, is it done, review verdict), it returns structured output against a schema. A dedicated decision model such as Jev (TypeSafeAI, which has a Sprites connector) could handle some yes/no and score calls; evaluate once the decision points are known.
