# Concepts

The vocabulary the rest of the docs use. [The Plan](PLAN.md) has the full data model and the reasoning.

## Tasks and statuses

A task belongs to one project and has a key like `DEMO-1`. Its status is one of `open`, `in_progress`, `needs_input`, `in_review`, `approved`, `done` and `cancelled`, with transitions enforced in the engine. "Blocked" is computed from dependencies, never stored.

```mermaid
stateDiagram-v2
    direction LR
    [*] --> open
    open --> in_progress
    open --> needs_input
    open --> in_review
    open --> done
    open --> cancelled
    in_progress --> open
    in_progress --> needs_input
    in_progress --> in_review
    in_progress --> done
    in_progress --> cancelled
    needs_input --> open
    needs_input --> in_progress
    needs_input --> in_review
    needs_input --> cancelled
    in_review --> open
    in_review --> in_progress
    in_review --> needs_input
    in_review --> approved
    in_review --> done
    in_review --> cancelled
    approved --> open
    approved --> in_review
    approved --> done
    approved --> cancelled
    done --> open
    cancelled --> open
```

The arrows are every move the engine allows (`Status::can_transition_to`); anything else is rejected. A closed task (`done` or `cancelled`) can only be reopened, and only `in_review` leads to `approved`. Only `in_progress` and `needs_input` keep a claim: a move to any other status, `open` included, releases it.

- `in_review`: an agent finished and someone must approve it.
- `approved`: a reviewer cleared it and it waits to be finished. For the factory, that means waiting to merge. Whoever finishes it moves it to `done`.
- `needs_input`: a question is open and the task is out of the ready queue.

## Dependencies and the ready queue

A task can block another: `trailhead block DEMO-1 DEMO-2` means DEMO-1 must finish before DEMO-2, and `trailhead unblock` removes the link. Dependencies can cross projects. A task with an unfinished blocker is blocked. That is computed from the links and never stored, so it clears as soon as the blocker is `done` or `cancelled`.

`trailhead ready` is the queue of what to work on next: open, unclaimed tasks with no unfinished blockers, sorted by priority and then due date. A task leaves it when it is claimed, blocked, or moved to any other status (`needs_input` included, until its question is answered). Scope it to a project with `-p`.

## Claims and leases

Claiming a task is one atomic statement, so two agents can never hold it. An agent's claim is a lease (30 minutes by default) that it renews; if it crashes, the task frees itself. A human's claim doesn't expire.

A blocked task can't be claimed, with one exception: `trailhead claim DEMO-2 --stacked` goes ahead when every unfinished blocker is `in_review` or `approved`. It's for building on work that hasn't landed yet, such as the next PR of a stack. The dependency stays, and the task still doesn't show up in `ready`. A blocker that is being reworked is `in_progress`, so the next layer waits until it is back in review. Don't use it when the blocker is a decision someone has yet to make.

## Handoffs

Comments have a kind: `handoff`, `progress`, `question`, `decision`, `review` and `note`. A handoff says what was done, what's left and what to watch for, and the next agent to claim the task gets the latest one.

## Questions

A `question` comment addressed to a human or an agent moves the task to `needs_input` until someone answers it. The factory parks a task this way when it needs a person.

## Pictures

A task can carry pictures: PNGs of up to 2 MiB, at most 64 and 32 MiB a task, each with a short name, an optional role (`before` or `after`) and an optional set (a run or a commit) grouping pictures taken together. The factory is to attach screenshots of a UI change before and after it, and Lookout shows them on the task, a before beside its after. Whoever may comment on a task may attach one (`trailhead attach KEY shot.png`); a person may remove any, an agent only its own, and undo puts it back. The bytes are kept once however many pictures share them.

## Review and delegated reviewers

A project can require review: agents then can't mark work `done`, only a person can. A human may list agents as the project's reviewers; they can approve `in_review` work like a human, except what they did themselves. Agents can turn review on but never off. A `review` comment records a typed verdict (approve or request changes) without moving the task.

## The event log, undo and revert

Every write is an event with before and after snapshots. `trailhead undo` undoes your last batch, all or nothing: if anything in it was changed afterwards by someone else, or a restore would put a task under itself (a parent cycle), the whole undo fails and changes nothing. `trailhead revert` undoes what an agent did since a time, and skips and reports what it can't undo: anything changed afterwards by someone else, or a restore that would form a parent cycle. Each entry in `skipped` carries a `reason` saying why. Undo works for 90 days.

## Grades

A task can carry a grade from 1 (docs, tests) to 4 (auth, secrets, CI), for how much risk its work carries. A human sets the first grade; an agent can only raise it. The factory only works graded tasks, and the grade decides which checks and reviews a change needs before it merges ([grades](factory/review.md#grades)).
