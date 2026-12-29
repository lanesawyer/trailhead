# Verification and review

> How the factory decides whether a change may merge: verification layers, risk grades, gate policy and the merger. [Operating](operating.md) has the setup.

Three layers, cheapest first. Each task carries a risk **grade**, and the repo's gate policy says which layers work at that grade must pass before it can merge.

1. **Mechanical checks.** The repo's standard checks ([sandbox.md](sandbox.md)), run in the author's sandbox, and the repo's own CI on the PR. A failure goes back to the author agent, not to review.
2. **Agent review.** A separate agent in a fresh sandbox sees the task, the diff and the check results, never the author's transcript. When the change alters what the repo draws, it is also handed the worker's pictures of those views, before and after ([sandbox.md](sandbox.md#pictures)). Different prompt, and where possible a different model.
3. **Human review.** You approve the task (`approved`), or merge the PR yourself.

## Grades

Named after the climbing classes of the Yosemite Decimal System: the higher the grade, the more exposure. **Treeline** is the line between the grades that may merge without a human and the ones that need one; it sits above grade 2 today and moves above grade 3 once grade 3's quorum is built.

Decided (2026-11-19, TRAIL-1572): the grades are a ladder. What places a change is how far the damage reaches if it is wrong, and each grade keeps the gates of the one below and adds one thing. A person is needed only at grade 4.

| Grade | Like | Reach if wrong | Example changes | Default gates |
| --- | --- | --- | --- | --- |
| 1 | A walk on a trail | Nothing that runs | Docs, new or changed tests, formatting | Checks + CI; auto-merge |
| 2 | Off-trail | One module | Ordinary code within existing modules | + one agent review; auto-merge |
| 3 | Scrambling | What other code or stored data depends on | Shared code, dependency manifests, schema or migrations, public API changes, changes across modules, large diffs | + a [quorum of reviewers](#the-quorum), in place of the single review; auto-merge. A person only when the quorum deadlocks or overrules its security reviewer |
| 4 | Exposed, above Treeline | The controls themselves | Lockfile changes (any new or upgraded package), auth, secrets handling, sandbox egress, CI workflows, the factory's own policy (`.trailhead.toml`), profiles and the agents' instructions | + a person, always. The quorum runs first and its findings are what the person reads |

Status: grades 1 and 2 are built as the table says. The quorum is not built (TRAIL-204), so until it is, grade 3 is checks, CI, one agent review and a person, and grade 4 is checks, CI and a person with the agent review advisory, as this repo's `.trailhead.toml` has them.

A grade means the same gates everywhere in a repo. A part of a repo that needs more care gets a higher floor through a path rule, not gates of its own.

How grades are set:

- **On the task, by a human, when it's triaged.** The grade is a field on the task ([engine-changes.md](engine-changes.md), change 6). With a `queue`, grading a task is what makes it the factory's work: the factory only picks up graded tasks that are direct subtasks of a task in that list, and skips an ungraded one, saying so. In a project pointed at the repo ([operating.md](operating.md), "Pointing a project at a repo") every graded task is the factory's and an ungraded one is skipped without a word. A task that should never be worked by the factory, like an item on a shopping list, simply has no grade. A repo with no queue takes every ready task in its project, graded or not, so there leaving a task ungraded doesn't keep it out.
- **Only raised after that.** Agents can raise a task's grade but never set the first one, lower it or clear it. The PR is graded the task's grade or higher:
  - **By the diff.** The control plane matches each changed file against the repo's path rules, and a diff over the repo's line limit is at least grade 3. So is a diff with any file (or a rename's old path) outside the `path` of the project the task belongs to, when that project points at the repo with one: the change reaches past the one app or module the project is (TRAIL-1595). If that comes out higher than the task's grade, the PR and the task are raised, with the file or rule that did it. Deleting a test or a check is never grade 1.
  - **By the reviewer.** Its verdict can name a higher grade with a reason.
- **The grade and anything that raised it** are recorded on the task and stated in the reviewer's PR comment, e.g. "Grade 4 (task was 1; Cargo.lock changed)".

## Gate policy

Decided: gates per grade are configurable per repo, in `.trailhead.toml`. The table above is the default. A repo can be fully autonomous, with no human gate at any grade; there, the top grade requires a quorum of independent agents.

```toml
[factory.grades]
# Path globs that raise a PR to at least this grade; unmatched files don't raise it.
2 = ["crates/*/src/**", "crates/*/build.rs", "crates/*/benches/**", "crates/*/examples/**", "cliff.toml", "rustfmt.toml"]
3 = ["**/Cargo.toml", "**/migrations/**"]
4 = [".github/**", "fnox.toml", "mise.toml", "AGENTS.md", ".agents/**", ".claude/**", ".mcp.json", "skills/**", ".trailhead.toml", "LICENSE", "**/Cargo.lock", "**/package-lock.json", "**/pnpm-lock.yaml", "**/yarn.lock", "**/uv.lock", "**/poetry.lock", "**/go.sum", "**/Gemfile.lock"]
max_lines = 600          # bigger diffs are at least grade 3

# A Cargo.lock, uv.lock or package-lock.json whose patch only edits dependency lists (a member gaining a dependency that
# is already locked) does not match the globs that name it; a broader glob covering it (say `crates/**`) still applies.
# A Cargo.lock that adds, removes or changes the entries of the workspace's own packages (no `source` line, so a new
# workspace member, an app added to a repo of apps) doesn't either. A package from a registry or git added, removed or
# changed (its `source` or `checksum` in the patch), an entry whose start or the line after its `version` the patch
# doesn't show, or a patch the host omits, matches as usual.
# Nor does a Rust file edited in place whose patch only changes comments (every changed line blank or starting with
# //): a doc fix in src/ goes at the task's grade. A renamed or added file, or a patch the host omits, still matches.
# A PR of 3,000 files or more is grade 4 whatever they are: GitHub lists no more than that, so the rest can't be read.

[factory.gates.1]
require = ["checks", "ci"]
auto_merge = true

[factory.gates.2]
require = ["checks", "ci", "agent_review"]
auto_merge = false       # a person merges every code change

[factory.gates.4]
require = ["checks", "quorum"]   # or ["checks", "agent_review", "human"]
quorum = { reviewers = 3, agree = 3, distinct_models = true }

[factory.merge]
mode = "shadow"          # off | shadow | on
```

Gates are keyed by grade (`[factory.gates.1]` to `[factory.gates.4]`); `require` lists any of `checks`, `ci`, `agent_review`, `human` and (once built) `quorum`. Status: the gates, the `approved` move and shadow mode are built (TRAIL-203), and merging with `[factory.merge] mode = "on"` (TRAIL-205).

A name in `require` that isn't one of those five must name a check in `[factory.checks]`; settings validation rejects anything else, so a typo fails at load instead of passing. A named check is treated like `checks`: the worker ran it before the PR opened, so the merger counts it as passed (and lists it once, as `checks`).

`checks` in `require` gates the merge on the sandbox checks having passed; it doesn't choose which checks a worker runs. A worker runs every verifying check the repo defines (fmt, lint, typecheck, test, build, and any path-scoped ones whose paths its diff touches) before it opens a PR, whatever the grade's gates require (TRAIL-265). Leaving `checks` out of a grade's `require` doesn't skip them in the sandbox; it changes nothing else: the gate is already met when the PR opens (a PR exists only because the checks passed), so the merger never waits on it, and leaving it out only drops `checks` from the decision's `passed` list.

Decided (2026-10-29): Trailhead's own repo auto-merges grade 1 only to start. The maintainer grades the queue once grades exist and widens auto-merge from there. With the rules above, code in `crates/*/src` raises a grade-1 task to 2, so docs and test-only PRs merge on their own (deleting or renaming a test is still at least grade 2). Files that steer the agents (`AGENTS.md`, `.agents/`, `.claude/`, `.mcp.json`, `skills/`, `.trailhead.toml`) are grade 4 with CI and the factory's policy. Decided (2026-10-29): test-only PRs are grade 1; grade 2 auto-merge waits on TRAIL-260, TRAIL-298 and TRAIL-295 and a run of grade 2 shadow decisions you agree with. Decided (2026-10-29): grade 2 auto-merges too, now that those three have landed and the grade 2 decisions so far were right (TRAIL-314). TRAIL-390, reworking a PR whose CI fails after a branch update, follows rather than blocks it.

### The quorum

Decided: quorum reviewers must be independent. Not built (TRAIL-204).

- **Fresh sandboxes and contexts**, no access to the author's transcript.
- **Blind first pass.** Each reviewer records a verdict before seeing the others.
- **Different models or providers** when the repo asks for them (`distinct_models`); not required.

Decided (2026-11-19, TRAIL-1572), for the quorum grade 3 merges on:

- **Reviewers differ by job.** An engineer, a tester, a security reviewer and, when the diff touches UI, a UX reviewer, each with its own instructions. The UX reviewer judges screenshots of the changed views; the one reviewer there is today is already handed them (TRAIL-1614).
- **A majority approves.** One reviewer cannot hold a change up alone; its objection stays on the PR.
- **One round of rework on the feedback.** After the blind pass the worker gets every reviewer's findings at once and reworks, and the reviewers look again. The majority is counted on that second look.
- **A person is pulled in** when there is no majority after two rounds, and when the majority overrules the security reviewer's objection. Neither merges without them.

Leaning: at grade 3 the quorum replaces the single agent review, since its engineer is that reviewer. Open: how these rounds count against `max_review_rounds`, and the profile each job runs on.

## Changes requested

A review that asks for changes doesn't send the task back to `open`: the task has a PR in flight, and `open` means nobody has started it (TRAIL-963). It stays `in_review`, and "changes requested" is computed from the review history ([PLAN.md](../PLAN.md), "Statuses"): the newest `review` comment with a verdict is `request_changes` and no `handoff` comment came after it. A reviewer's verdict is that comment already; for a conflict or a CI failure the factory writes a `request_changes` verdict itself, from what the code host reports, so the rule needs no special case. `Tracker::ready` lists these tasks ahead of new work, the worker's claim makes the task `in_progress`, and the handoff the worker leaves when it pushes answers the review and puts the task back in the ordinary review state. A merger never approves or merges a task that has changes requested. Lookout keeps the card in the In Review column with a "changes requested" badge.

## What counts as a review round

`max_review_rounds` (`[factory.repo]`, default 3) caps review rounds, approvals included: an approving review takes a round too, so if a review approves and a later push sends the task back to review, only two more requests for changes fit under the default cap of 3. A reviewer run counts as a round unless it was not the PR's fault:

| Reviewer outcome | Round |
|---|---|
| Approves, or asks for changes | Counts. At the cap, a review that still asks for changes parks the task. |
| Breaches its budget | Counts, and the task is parked at once with a question naming the breach (TRAIL-268, TRAIL-319). Rerunning a reviewer that already overspent would only overspend again, so there is no retry to cap. Reopening the task starts the count again. |
| Ends with no verdict | Given back and counted like an infrastructure failure: the task waits out the infra backoff, and parks at `max_infra_failures`. |
| Infrastructure failure | Given back; the task waits out the infra backoff, and parks at `max_infra_failures`. |
| Cancellation | Given back, as for an infrastructure failure, but with no failure count, backoff or parking: a deliberate control-plane stop isn't a failure. |
| Conflict rework | Not a round (it has `max_conflict_reworks`). The review after one doesn't use a round either, unless it asks for changes; then it counts as one. |

## The merger

The control plane acts as the merger. It is the factory project's only delegated reviewer ([lifecycle.md](lifecycle.md)), and the only agent that moves a factory task to `approved` or `done`.

```mermaid
flowchart TD
    task["PR in review"] --> grade["Grade<br/>the task's, raised by the diff"]
    grade --> gates{"Grade's gates pass on the current head?<br/>sandbox checks, CI, agent review, human"}
    gates -->|"no: waiting on a person, a verdict or a pending check"| wait["Record what it waits on; evaluate again<br/>after the next verdict, push, CI run or approval"]
    gates -->|"CI fails on the head"| left{"Reworks left?<br/>max_conflict_reworks"}
    gates -->|"yes"| approved["Task moves to approved"]
    approved --> mode{"merge mode"}
    mode -->|"off"| human["You merge"]
    mode -->|"shadow"| shadow["Post what it would do"] --> human
    mode -->|"on"| behind{"Behind main?"}
    behind -->|"yes"| update["Merge main into the branch"]
    update -->|"conflict"| left
    update -->|"clean"| ci["Wait for CI on the new head"]
    ci --> gates
    behind -->|"no"| merge["Squash-merge, pinned to the head"]
    merge -->|"conflict"| left
    left -->|"yes: unapprove if approved"| rework["Back to running: rework on main or the failure"]
    left -->|"no"| parked["Parked with a question"]
    merge -->|"merged"| done["Task done"]
    human --> done
```

1. After each pass that could change the answer (a verdict, a rework, CI finishing, you approving, a reconcile), it evaluates the PR's gates against its **current head**: the sandbox checks passed, the repo's CI is green on that commit, the latest verdict on that head approves, and, for grades whose gates require a human, you have approved.
2. When they pass, it moves the task to `approved`. A push after that sends it back to `in_review`. So does a gate other than CI that stops passing on the same head, for example when the grade is raised to one that needs `human`: the control plane withdraws its own approval (when `approved_head` is set) and the task goes back to `in_review` to wait for the missing gate (TRAIL-262). Your approval is left alone, and a CI failure still sends the task back to running for a rework.
3. It records the decision in the task's `factory` metadata (`merge`: the grade, which gates passed, and what it's waiting on) and says it once on the PR when it changes: "Grade 1: checks, CI and review passed; merged." (said once the merge has happened, not before) or "Grade 3 (Cargo.toml changed): waiting for a person."
4. What it does with an `approved` task depends on `[factory.merge] mode` and the grade's `auto_merge`:
   - **`off`:** nothing; you merge every PR.
   - **`shadow`:** it posts what it *would* do and doesn't merge, including, when the PR is behind `main`, that it would update the branch first ("Would merge `main` into the branch, wait for CI on the new head, then squash-merge."). You merge as today and compare. The default; Trailhead's own repo ran it until 2026-10-29 and is now `on` (TRAIL-313).
   - **`on`:** for a grade with `auto_merge`, it first brings the PR up to date (below), then squash-merges it, pinned to the head its gates passed on. A merge conflict sends the task back to running, to rework the PR on top of `main`; a moved head or a merge the host refuses for another reason is tried again on the next pass, not reworked. For other grades, your approval is the human gate and the merger merges after it.

   **Updating the branch (TRAIL-212).** `main` requires its checks to pass on a branch that's up to date with it (strict status checks), so a green run against an old base isn't enough: PR #21 merged on one while `main` had since changed a signature, and `main` stopped compiling. Before merging, the merger asks the host whether the PR is behind its base (`CodeHost::behind`). If it is, it merges the base branch into the PR branch (`CodeHost::update_branch`: a merge commit, never a rebase and force-push) and goes back to waiting for CI on the new head. It merges only when CI is green on a head that isn't behind. Another PR landing meanwhile just repeats this. The host only queues the update (a 202), so until the head moves the merger doesn't ask again; but if the update never lands, it asks again after ten minutes (`UPDATE_PATIENCE`, TRAIL-490). After three asks on one head (`UPDATE_ASKS`) it treats the branch as conflicting, since a host that keeps dropping the update has likely found a conflict it only reports that way, and sends the task to a conflict rework (TRAIL-621), which counts against `max_conflict_reworks`.
   - **Only the task's own PR (TRAIL-1768).** The worker says which PR it opened, so before the review and again before a merge the factory asks the host where that PR comes from. One that isn't from the task's branch (`factory/<key>`) in the factory's repo is taken off the task, which is parked for a person.
   - **A person's PR goes next (TRAIL-804).** GitHub's merge queue needs an organization's repo, so a person signals "mine goes next" by turning on GitHub auto-merge for their PR (`gh pr merge <n> --auto --squash`). Each pass in `on` mode, the merger lists the open PRs on the base branch that no task names (`CodeHost::open_prs`, whose `auto_merge` is GitHub's field of that name) and takes the oldest with auto-merge on. While there is one it neither merges nor updates any factory PR; reviews, reworks and approvals carry on. It says so once in the log (`holding merges: #306 has auto-merge on`) and in `factory status`. If that PR is behind its base it updates it (`update_branch`, a merge commit) so GitHub can merge it when CI is green; the next pass sees it gone and the factory merges again. A PR whose CI failed or that conflicts still holds while auto-merge is on, and is reported as blocked, so a person turns auto-merge off or fixes it; its code is not touched. The merger never merges a person's PR and never turns auto-merge on or off. If the host can't be asked, the hold stays as it was.
   - **Conflicts.** If the base branch doesn't merge cleanly, the task goes back to running for a rework on top of `main`, as for any merge conflict ([lifecycle.md](lifecycle.md)). Only a real merge conflict does: the host also refuses an update when there's nothing to merge in (an update it queued earlier has landed, so the merger looks at the head again) or when the head moved since the merger read it (the update names the head it read, so a push that raced it isn't merged over). Those are not conflicts, since a conflict costs a conflict rework (TRAIL-199, TRAIL-221); the first is `UpToDate` and the second an error the merger retries on its next tick.
   - **An approval doesn't skip the review.** A person can approve at any time, and their approval is theirs to withdraw, with two exceptions that would otherwise leave the task approved forever (TRAIL-1469). Approved while the newest review of that head, a reviewer's or a person's own, asks for changes, the task goes back to review so the rework can run: the gate still wants a review to approve, and the rework's push would have voided the approval anyway. This is looked at before a conflict is, since a conflict request would replace the reviewer's. Approved before the attempt's review has run, the review still runs, and the approval stays, so a review that approves merges without asking again. A push the factory hasn't seen when it finds the approval is different: it can't tell a push before the approval from one after it, so the task goes back to review for both a review and a new approval (TRAIL-1747).
   - **The verdict survives a clean update.** Decided: a merge of `main` with no conflicts keeps the reviewer's approval, and CI on the new head is the gate. The merge commit adds no work of the PR's own, and the reviewer saw the PR's diff against `main`, which the merge doesn't change; re-reviewing every PR each time something else lands would never converge. So step 1's "the latest verdict on that head approves" is evaluated against the head before the update, as long as the only commits since are merges of the base branch the host made. The merger checks that with `CodeHost::carries_verdict`: the head the verdict is for must lead to the current head, and every commit since that the PR has and its base lacks must be a merge commit GitHub made and signed (`web-flow`), with two parents, the second on the base branch (TRAIL-260, TRAIL-474). A listing the host cut short can't be vouched for, so it counts as a new head. A merge of the base that anyone pushes, a conflict-resolving rework's or a person's, can change the tree beyond a clean merge, so it needs a new verdict like any other push. The merger also carries only a verdict given on the task's current attempt, and a rework takes a new one. What the check can't see is a merge a person makes in GitHub's own conflict editor, which GitHub signs too. The sandbox checks are not re-run; CI is. Lane's approval (and the control plane's own) survives a clean update the same way (TRAIL-320): `evaluate_gates` carries the approved head forward to the new head when `carries_verdict` vouches for the commits since, so the merger's own update doesn't send a grade 3+ task back to review.
5. However a PR is merged, by the merger or by you on GitHub, the task is closed as `done` the same way, with a handoff naming the PR and the merge commit (TRAIL-198). `done` always means merged.

## The ratchet

Decided: agents may tighten the policy under the repo's normal gates, but any change that loosens it always needs a human, even in a fully autonomous repo. Loosening includes dropping a gate, lowering a quorum, raising a budget, moving work to a cheaper profile, moving Treeline up, lowering a path's grade, or lowering a task's grade. Until the policy lives somewhere the control plane can diff, every change to `[factory]` in `.trailhead.toml` is grade 4, so a human sees it. Trailhead already applies the same rule to `require_review` and project reviewers.

## Rules that keep the gate honest

- The grade is set on the task by a human, and only raised after that: by the diff (paths, dependency files, size) or a reviewer. The author never grades its own work. Decided (2026-11-19, not built): a project may carry a default grade, set by a human, that tasks agents create in it start at, so work an agent plans for an asked-for app can be picked up ([app-platform.md](../app-platform.md)).
- A change touching the policy or profile files is top grade.
- Any reviewer can raise a grade through its verdict; nobody can lower one.
- Author and reviewer disagree past the repo's review-round cap → park for a human (TRAIL-180).
- Gates are evaluated on the PR's current head. A push after an approval needs a new approval. Your approval counts for the head the merger had last recorded when you gave it (TRAIL-1747).
