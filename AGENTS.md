# Trailhead

Headless, agent-native task engine in Rust + SQLite. AGPL-3.0.

Read `docs/PLAN.md` before making design decisions. It is the source of truth for architecture, data model, and phase order. If a change conflicts with the plan, flag it rather than silently diverging, and update the plan when a decision changes.

The software factory being built into Trailhead is designed in `docs/factory/`. Start at `docs/factory/README.md`, which says which file covers what, and open only the one your work needs.

Current phases: 5 (factory after the MVP; the MVP, TRAIL-75, closed 2026-10-28), with 6 (Lookout) and 7 (the shell of apps) under way beside it, described further down. In phase 5, first the rough edges live runs hit, starting with TRAIL-140. The task engine's core is in `crates/trailhead-core` (with the app data store, each app's records in a file of its own, in `src/apps`), its domain types in `crates/trailhead-model` (re-exported by core; anything that needs them without the store, Lookout included, uses this crate); the log setup its binaries share (local-time stamps, env filter, optional file layer) is in `crates/trailhead-log`; its server, MCP and CLI are in `crates/trailhead-server` and `crates/trailhead`, and what a client of the API shares (wire types, saved credentials, the text the CLI and MCP show, the typed HTTP client) in `crates/trailhead-client`. The factory's crates, none of them published yet:

- `trailhead-factory`: types, the five traits (compute, harness, provider, tracker, code host), the daemon protocol and the `[factory]` settings in `.trailhead.toml`.
- `trailhead-control`: the control plane (run loop, budgets, reviews, reconcile, the sandbox pool).
- `trailhead-factory-server`: the control plane as the server runs it (behind `trailhead`'s default `factory` feature, when the user config lists `[factory] repos`): credentials, keys, the status surface and `/v1/factory` routes, and the `trailhead factory` commands (`mise run factory` runs the server in the foreground to watch it).
- `trailhead-daemon`: the daemon in each sandbox, and its side of the iroh transport.
- `trailhead-wire`: the iroh protocols the control plane, the daemon and Lookout share: framing, the daemon contract's control-plane side (`RemoteDaemon`), the API tunnel and Lookout's `trailhead/ui/0`.
- `trailhead-plugins`: the one list of harnesses and model providers a build carries, which the control plane and the daemon share.
- `trailhead-compute-sprites`, `trailhead-compute-docker`, `trailhead-harness-claude-code`, `trailhead-provider-anthropic`, `trailhead-codehost-github`, `trailhead-tracker-rest`: the real implementations of the traits (`CoreTracker`, the in-process `Tracker`, is in `trailhead-control`; `trailhead-tracker-rest` is the REST one the daemon and the `trailhead factory` commands use).
- `trailhead-testkit`: in-memory fakes of all five, so the whole lifecycle runs in `cargo test`.

The connector kit, `crates/trailhead-connector`, is what an apps repo's connectors (`connectors/<id>/`) are written against: its `run`, the host-checked `Http`, replay tests; the server builds and runs them (`docs/connectors.md`).

Phase 7, Trailhead as a shell of apps (`docs/app-platform.md`, epic TRAIL-1574), has begun. The window is the shell, `clients/trailhead-shell`: the contract an app is written against (`ShellApp`, the `ActiveApp` state, the `LocalStore`), the rail that switches between apps, the window itself (its title, icon and desktop entry), the settings modal (the shell's own pages, and the pages each app adds with `ShellApp::settings_pages`), and the one connection to the server every app shares (the net thread, the `Connection` state, the task mirror, the record mirror of each app's own collections in the app data store, commands, and the panel that says why it isn't live); an app adds its own work over it as `LinkJob`s and `Fetch`es. Its `testing` module, behind the `test-support` feature, has the test apps and fixtures an app's tests use; `testing::server`, behind `test-server`, stands up an in-process server; and `testing::shot`, behind `shots`, draws the shell to PNGs with no window or GPU for each app's `#[ignore]`d `tests/shots.rs` (`mise run shots`; `VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.json` renders in software; not in CI). The example app a new app is copied from is `clients/trailhead-app-example`. `clients/trailhead-desktop` is the assembly: its one binary, `trailhead-shell`, is the shell holding the apps Trailhead ships with, Lookout alone for now (`cargo run -p trailhead-desktop`; `mise run shell-install-standalone` installs it with a desktop entry that runs it, for a machine with no `[shell] repo`). They are built and checked like Lookout, with `-p trailhead-shell -p trailhead-app-example -p trailhead-desktop`. The shell a person runs is built from their apps repo by the server (`crates/trailhead-builder`, when the user config has `[shell] repo`) and started with `trailhead app`, which restarts it onto a newer build when the rail's update notice is pressed; on a machine with no apps repo (a laptop), `trailhead app from <the server's endpoint id>` makes `trailhead app` build each of that server's builds itself, from source the server hands out over iroh (`docs/app-platform.md`, "The window on another machine"), and `trailhead app install` installs it as an app of the desktop's: on a Mac in `~/Applications` as Trailhead.app, on Linux the desktop entry and icons that start it (its `Exec` is the CLI's absolute path and `app`; `mise run shell-install` runs it for the installed CLI). The rail's Ask button turns a person's ask into a graded task in an app's project, or a new app's project and its first task, through `/v1/shell/ask` (`crates/trailhead-server/src/ask.rs`).

Phase 6, Lookout, the factory's Bevy app (`docs/factory/ui.md`, epic TRAIL-685), lives in `clients/trailhead-lookout`, a library: an app in the shell, which `trailhead-desktop` runs. It and the other crates in `clients/` are workspace members but not default members, so plain `cargo build`/`test`/`clippy` skip them. (The factory's sandboxes build Lookout in `setup`, and run the `ui-lint` and `ui-test` checks on a change under `clients/**`: `.trailhead.toml`.) Build it with `-p trailhead-lookout`, or check everything with `--workspace`. CI splits it the same way: its clippy and test jobs run the default members, and its `ui` job runs `-p trailhead-ui -p trailhead-shell -p trailhead-app-example -p trailhead-lookout -p trailhead-desktop`. It talks to the API only, never `trailhead-core` or the database. Its UI is built from one shared component kit, the `trailhead-ui` crate in `clients/trailhead-ui` (MIT OR Apache-2.0, nothing Trailhead in it; feathers controls, theme tokens, named sizes and spacing, Lucide icons), plus Lookout's own card and column in `clients/trailhead-lookout/src/widgets/` that re-export it, used the same way in every view: before touching the kit or Lookout's UI, read the `trailhead-ui` skill (`.agents/skills/trailhead-ui/SKILL.md`, the kit's rules, which any app built on it follows too), then for Lookout the `lookout-ui` skill (its own layer on top), and `docs/factory/ui.md#look-and-components`. The guides in the two crates are the source of truth the skills point at: `clients/trailhead-ui/GUIDE.md` for the kit and building views, `clients/trailhead-shell/GUIDE.md` for an app's contract with the shell.

## Development

- `cargo test` runs the default members (everything but `clients/*`), including the concurrency suite in `crates/trailhead-core/tests/concurrency.rs`.
- Commit subjects and PR titles are `type(scope): message [TRAIL-n]`: a type cliff.toml groups (feat, fix, perf, refactor, docs, test, chore, ci, build), the crate or area as scope, and the task key last in square brackets. Squash merges take the PR title, and cliff.toml drops unconventional commits from CHANGELOG.md. The factory titles its PRs this way too.
- In `trailhead-control`, once a run has produced something (a verdict, spend, a breach), record it before any teardown. Once a sandbox or sub-agent exists, don't propagate errors with a bare `?`: route them through `infra_failed` or `review_infra_failed`, or log the error and carry on to the cleanup. Teardown failures are logged and left to reconcile, never allowed to skip a record or a park.
- A change to the factory's lifecycle (`trailhead-control`) has to keep the simulation passing: `cargo test -p trailhead-control --test simulation` plays seeded random histories against the real task engine and fails on any task left where nobody owes it a move. Run it with `SIM_SEEDS=5000` after such a change. A failure prints a shrunk history: fix the factory, and pin the history in `tests/simulation/regressions.rs`.
- `cargo clippy --all-targets` and `cargo fmt --all` must be clean; touching `clients/*`, also `cargo clippy -p trailhead-ui -p trailhead-shell -p trailhead-app-example -p trailhead-lookout -p trailhead-desktop --all-targets`.
- `clippy::too_many_lines` is a ratchet: the limit in `clippy.toml` (and Lookout's own in `clients/trailhead-lookout/clippy.toml`) sits just above the longest function. Split a function that passes it; lower the limit when the longest one shrinks; never raise it or `allow` the lint.
- Suppress a lint with `#[expect(...)]`, never `#[allow(...)]` (`clippy::allow_attributes`): an `expect` fails once its lint stops firing, so a suppression can't outlive its reason. The other lints the workspace turns on are in the root `Cargo.toml`, each there because it catches a slip that compiles.
- `cargo machete` must be clean too (CI fails on unused dependencies). Remove an unused dependency; for a false positive, allowlist it in the crate's `[package.metadata.cargo-machete]` `ignored` list with a comment explaining why.
- Local secrets come from Bitwarden Secrets Manager through fnox (`fnox.toml`; needs `BWS_ACCESS_TOKEN`). Tests that hit real services are `#[ignore]`d and run as mise tasks, e.g. `mise run test-live-sprites`.
- The docs in `docs/` build into an mdBook (`mise run docs`); list any new page in `docs/SUMMARY.md` or it is left out of the book.
- Migrations are numbered `.sql` files in `crates/trailhead-core/migrations`, registered in `src/db.rs`. Never edit an applied migration; add a new one.

## Specs

Behaviour changes made in interactive sessions are specified with [OpenSpec](https://openspec.dev) before they are built. `openspec/specs/` says how Trailhead behaves today, as requirements with scenarios, and `openspec/changes/<name>/` holds one planned change. Specs grow a change at a time: an area with none yet gets them when a change first touches it, not in a sweep.

- **When:** a change to what a person, an agent or a client of the API can observe. Docs, tests, refactors, dependency updates, and fixes that restore behaviour a spec already describes don't need one.
- **How:** `/openspec-explore` (optional), `/openspec-propose`, then Lane reads the proposal and specs before any code, `/openspec-apply-change`, `/openspec-verify-change`, `/openspec-archive-change`. The change, its code and its archive go in the same PR.
- **With Trailhead:** the task is still claimed, commented on and handed off in Trailhead, and names the change. The change's `tasks.md` is the checklist for that one task, not a second tracker: follow-ups are Trailhead tasks.
- **Factory runs skip this for now:** `openspec` isn't in the sandbox.

The CLI is installed with `pnpm add -g @fission-ai/openspec@latest`. Its skills, `.agents/skills/openspec*`, are generated: change them with `openspec update`, never by hand. All the repo's skills live in `.agents/skills`; `.claude/skills` is a symlink to it.

## Tracking work

Work on Trailhead is tracked in Trailhead, in the `TRAIL` project. It reaches this repo two ways, and they track differently:

- **Factory runs.** Lane queues a task for the factory as a subtask of a queue task: TRAIL-102 for general work (`trailhead add "..." --parent TRAIL-102`), TRAIL-685 for the Bevy UI, TRAIL-888 for its widget kit, `trailhead-ui`. `queue` in `.trailhead.toml` lists them. Its control plane runs Claude Code in a sandbox on that one task. If you were started that way, your prompt says so and `TRAILHEAD_FACTORY_TASK` is set: **skip the rest of this section.** The factory claims, records and closes the task for you, and `trailhead` isn't installed in the sandbox. Do the task, put follow-ups and anything surprising in your summary, and use `needs_input` for questions only Lane can answer.
- **Interactive sessions.** Lane and an agent working together, as in Claude Code on his machine. Everything below applies. Leave tasks queued under a queue task (TRAIL-102, TRAIL-685, TRAIL-888), or held by a `factory/...` agent, to the factory unless Lane says otherwise.

In an interactive session, tracking isn't optional, because this is how we dogfood Trailhead:

- **Start of a session:** run `trailhead --as claude ready -p TRAIL` and read the brief with `trailhead project show TRAIL`.
- **Before writing code,** claim a task. If what Lane asked for has no task, create one and claim it. Don't do untracked work.
- **While working,** renew the claim on long tasks, record decisions as `decision` comments, and use `ask` for anything only Lane can answer.
- **When finished,** close the task with a handoff (`done -m`). If you stop partway, leave a `handoff` and `release` the task so the next agent can pick it up.
- **The next layer of a PR stack** is blocked by the one below it, which stays in review until the stack merges: claim it with `claim --stacked` (MCP: `stacked`) and leave the dependency in place. Not when the blocker is a decision waiting for a person.
- **Follow-ups and bugs** you notice become new tasks, not scope creep.
- **Suggesting a grade** for a task Lane queues: grade the change, not its area (docs and tests 1, ordinary code 2, and 3 only for what a person must judge: public API, the wire protocol, schema, behaviour across crates). The path rules in `.trailhead.toml` raise the PR when they should; every grade 3 is a PR Lane has to review (`docs/factory/operating.md`).
- **Friction with Trailhead itself** is the most valuable thing to report: file it as a task.

In Claude Code, prefer the `trailhead` MCP tools (`mcp__trailhead__ready`, `claim`, `comment`, `update_task`, …), which act as the `claude` agent; `.mcp.json` runs them through `trailhead --as claude mcp`. Use the CLI for what MCP doesn't cover (undo, revert, agents, tokens, `watch`) and when acting as a different agent.

Agents act through their own identity, never Lane's: pass `--as <agent>` (or set `TRAILHEAD_AGENT`). A `.trailhead.toml` with `agent = "<name>"` at or above the working directory does the same; `--as-me` overrides it. This repo's `.trailhead.toml` makes `claude` the default here (with `TRAIL` as the default project), so plain `trailhead` commands act as `claude`; Lane uses `--as-me`. Claude Code uses `claude`, whose token is already saved locally. Other agent tools should ask Lane to run `trailhead agent add <name>` rather than borrowing `claude` or acting as Lane. When `claude` starts worker agents, it creates their identities itself as sub-agents (`trailhead agent add openapi` here makes `claude/openapi`, used with `--as claude/openapi`), never with `--as-me`.

```sh
trailhead --as claude ready -p TRAIL          # what's next
trailhead --as claude claim TRAIL-3           # take it; prints the last handoff
trailhead --as claude renew TRAIL-3           # leases last 30 minutes; renew on long work
trailhead --as claude comment TRAIL-3 "..." -k decision
trailhead --as claude ask TRAIL-3 "..."       # parks the task until Lane answers
trailhead --as claude done TRAIL-3 -m "handoff: what changed, anything surprising"
trailhead --as claude add "..." -p TRAIL -P 2 # file follow-ups instead of scope-creeping
```

`trailhead` is installed from this repo with `cargo install --path crates/trailhead --locked`. The CLI starts a local server in the background and restarts it automatically after a reinstall. `trailhead server status|start|stop|restart` manages it by hand; a dev build (`target/debug/trailhead`) never restarts a server started from a different binary.
