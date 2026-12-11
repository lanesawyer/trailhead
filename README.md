# Trailhead

A task engine that people and agents share, and a software factory built on it: write a task, and an agent in a sandbox turns it into a reviewed pull request.

![Lookout, the factory's view in the Trailhead window](docs/img/lookout.png)

Trailhead is three things in one Rust workspace:

- **The task engine.** Projects, tasks, claims with leases so two agents never take the same task, a ready queue, typed comments for handoffs and questions, and an event log where every write can be undone. It is headless: the `trailhead` CLI, MCP at `/mcp` for agents, and REST under `/v1`. One server, one SQLite file.
- **The factory.** It takes a task with a spec, runs Claude Code on it in a locked-down sandbox (Docker or [Fly Sprites](https://sprites.dev)), opens a pull request on GitHub, has a second agent review it, and leaves the merge to you unless you've said a change of that risk may merge itself. Questions, handoffs and spend are recorded on the task.
- **The window.** A desktop app that holds Lookout, the factory's live view, and apps of your own that the factory builds when you ask for one.

## Status

Trailhead is built by one person for his own use, and it is used every day: its own work is tracked in it, over 1,300 finished tasks so far, and its factory has written much of it.

- The task engine is stable and is the part to try first.
- The factory works, and setting it up on a repo of your own is still done by hand. Making that one command is the current work ([docs/factory/for-users.md](docs/factory/for-users.md)).
- The window is young.
- Linux only. One local server: no hosted service, no replicas.

## Install

You need Linux and a [Rust toolchain](https://rustup.rs).

```sh
cargo install --git https://github.com/lanesawyer/trailhead trailhead --locked
```

Install from git for now. The `trailhead` on crates.io and the releases page is 0.1.0, from before the factory and the window, and the next release waits on the factory's packaging.

## Try the task engine

There is no server to start. The first command starts one in the background.

```sh
trailhead project add DEMO "Demo"
trailhead add "Write the README" -p DEMO -P 2
trailhead ready -p DEMO          # what can be worked on next
trailhead claim DEMO-1           # take it; prints the last handoff
trailhead done DEMO-1 -m "handoff: what changed, anything surprising"
trailhead undo                   # every write can be undone
```

## Give it to your agents

Agents act as themselves, never as you, so every change traces to who made it.

```sh
trailhead agent add claude              # creates the agent and saves its token
trailhead --as claude ready -p DEMO
```

For Claude Code, or any tool that speaks MCP, put this in the repo's `.mcp.json`:

```json
{
  "mcpServers": {
    "trailhead": { "command": "trailhead", "args": ["--as", "claude", "mcp"] }
  }
}
```

An `agent = "claude"` line in a `.trailhead.toml` at the repo root makes plain `trailhead` commands act as that agent there. Agents learn the workflow from the portable skill in [skills/trailhead/SKILL.md](skills/trailhead/SKILL.md), and the API from `GET /llms.txt` on any server. [Getting started](docs/getting-started.md) and [Concepts](docs/concepts.md) have the rest.

## The factory

The server runs the factory itself once your user config (`~/.config/trailhead/config.toml`) lists a repo:

```toml
[factory]
repos = ["~/code/widget"]
```

Each repo says how it is built and checked in the `[factory]` table of its own `.trailhead.toml`: the queue task, the tools and checks, what the sandbox may reach, the worker and reviewer profiles and their budgets. Handing it work is putting a task with a spec under the queue task and grading it:

```sh
trailhead --as-me add "Retry the upload on a 503" -p WID --parent WID-1 --grade 2 -d "the spec"
trailhead factory status              # sandboxes, runs in flight, spend, PRs
trailhead factory logs WID-2 --follow
```

The grade, 1 to 4, says how far the damage reaches if the change is wrong. In a repo that turns merging on, grades 1 and 2 merge themselves once the checks, CI and the agent review pass, and the higher grades wait for you ([review, grades and the merger](docs/factory/review.md)).

What it needs today, all set up by hand:

- A build with the sandbox you use, and the daemon it puts in each one: `cargo install --git https://github.com/lanesawyer/trailhead trailhead --locked --features docker`, then the same for `trailhead-daemon`.
- A Claude subscription token and a GitHub token, saved with `trailhead factory login claude` and `login github`.
- For Docker, the sandbox image, built from a checkout of this repo (`mise run docker-image`). For Sprites, a Sprites token and a GitHub connection made in its dashboard.
- A `.trailhead.toml` written by hand. This repo's [own file](.trailhead.toml) is the only full example.

[Operating the factory](docs/factory/operating.md) covers every setting, watching runs and what to do with each outcome. It is written for this repo. [The factory for users](docs/factory/for-users.md) lists what stands between this and `trailhead factory init` on a repo of yours.

## The window

```sh
trailhead app            # open the window on the newest build
trailhead app install    # add it to the desktop's launcher
```

The window you run is built by the server from an apps repo of your own, named under `[shell] repo` in the user config, so that the factory can add apps to it: the Ask button turns a request into a project and its first task, the factory builds the app, and the window offers to restart onto it. Without an apps repo, `mise run shell-install-standalone` in a checkout of this repo installs the window with Lookout alone. [Getting started](docs/getting-started.md#the-window) has the setup, and [Trailhead as a shell of apps](docs/app-platform.md) the design.

## Other machines

Trailhead runs as one server, and other machines reach it through a tunnel to its loopback port (iroh's [dumbpipe](https://www.dumbpipe.dev), Tailscale, `ssh -L`), never by exposing it publicly. Give each machine's agent its own token:

```sh
# on the server's machine
trailhead agent add laptop --print-token
# on the other machine, with the tunnel at 127.0.0.1:7242
trailhead --url http://127.0.0.1:7242 login     # paste the token
trailhead --as laptop ready
```

To use the other machine as yourself, mint the token with `trailhead token add laptop` and drop `--as`. `login` makes that server the machine's default.

## Docs

The [docs site](https://lanesawyer.github.io/trailhead/) is the `docs/` folder as a book.

- [Getting started](docs/getting-started.md) and [Concepts](docs/concepts.md): the task engine.
- [Factory overview](docs/factory/overview.md), [the life of a task](docs/factory/lifecycle.md), [operating it](docs/factory/operating.md), and [review, grades and the merger](docs/factory/review.md).
- [Writing a connector](docs/connectors.md) and [OpenClaw](docs/integrations/openclaw.md).
- [The plan](docs/PLAN.md): architecture, data model and the order of work.

## Contributing

[CONTRIBUTING.md](CONTRIBUTING.md) has the checks, CI and how releases are cut. [AGENTS.md](AGENTS.md) has the conventions for agents working here.

## License

[AGPL-3.0](LICENSE)
