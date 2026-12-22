use std::sync::Arc;
use std::time::Duration;

use trailhead_factory::messages;
use trailhead_factory::{
    ChangesRequested, CheckResult, Error, Patch, PrGrade, PrRef, RequestKind, Result, ReviewBreach, Role, RunPatch,
    RunPhase, RunReport, RunRequest, RunResult, Status, Task, TaskKey, Tracker, Usd, Verdict, VerdictKind, review_name,
};

use crate::infra::{Park, Setback};
use crate::lifecycle::{Begin, Run, spec, token_ttl};
use crate::{Factory, Outcome};

/// A review run that ended on the reviewer's own account; a lost one is handled before this exists.
enum Finished {
    Report(RunReport, Usd),
    Breach(String, Usd),
}

/// One round of review: what it is called, the counts it gives back if it doesn't finish, and the commit it is of.
struct Round {
    /// The reviewer's sub-agent and sandbox.
    name: String,
    attempt: u32,
    /// The rounds counted before this one.
    before: u32,
    /// What this round is counted as: `before` again for the re-review after a conflict rework (TRAIL-221).
    number: u32,
    retries: u32,
    infra_prior: Option<u32>,
    /// The commit under review, so a verdict isn't counted for a head pushed after it.
    head: Option<String>,
}

impl Factory {
    /// Runs the reviewer on an open PR in its own fresh sandbox.
    pub async fn review(&self, task: &Task, pr: &PrRef, attempt: u32, checks: &[CheckResult]) -> Result<Outcome> {
        // Placed first: a review with nowhere to run waits, and starts nothing. Reconcile finds it due again.
        let mut survey = self.survey().await;
        let Some(target) = self.place(&mut survey) else {
            tracing::info!(task = %task.key, "{}", messages::no_target_has_room(&task.key));
            return Ok(Outcome::AwaitingReview { pr: pr.clone() });
        };
        // Held from here, so a survey taken while this review has no sandbox yet still counts it.
        let _place = self.hold(&task.key, Role::Reviewer, target);
        let shown = self.tracker.show(&task.key).await?;
        // Graded before anything starts, so a code host that fails here leaves the review to be tried again whole.
        let grade = self.grade_pr(&shown, pr, None).await?;
        if let Some(grade) = &grade {
            self.record_grade(&shown, grade).await?;
        }
        // Read before anything is created, so a tracker that fails here holds no sub-agent or sandbox.
        let mut context = self.tracker.human_context(&task.key).await?;
        // The follow-ups earlier rounds filed, so this one doesn't file a reworded copy. Not worth holding up the review.
        match self.tracker.follow_ups(&task.key).await {
            Ok(follow_ups) => context.follow_ups = follow_ups,
            Err(e) => {
                tracing::warn!(task = %task.key, error = %e, "couldn't list the task's follow-ups; reviewing without them");
            }
        }
        let head = match &self.codehost {
            Some(codehost) => Some(codehost.head(pr).await?),
            None => None,
        };
        let _run = self.status.begin(&task.key, RunPhase::Preparing { cold: true });
        let before = shown.run.review_rounds.unwrap_or(0);
        // The re-review after a conflict rework doesn't use a round (TRAIL-221); it does if it asks for changes.
        let after_conflict = shown.run.last_changes().is_some_and(|c| !c.kind.is_review());
        let retries = shown.run.retries.unwrap_or(0);
        let round = Round {
            name: reviewer_name(&task.key, attempt, before + 1, retries),
            attempt,
            before,
            number: if after_conflict { before } else { before + 1 },
            retries,
            infra_prior: shown.run.infra_failures,
            head,
        };
        let name = &round.name;
        let counted = RunPatch::review_rounds(round.number);
        self.tracker.report(&task.key, counted).await?;
        let profile = self.config.reviewer().clone();
        let credential = match self.tracker.create_sub_agent(name, task.key.project(), token_ttl(&profile)).await {
            Ok(credential) => credential,
            Err(e) => return Err(self.review_infra_failed(task, &round, e, false).await),
        };
        let sub = self.tracker.sub_agent(name);
        let sandbox = match self.create_sandbox(target, name, task, Role::Reviewer, Some(Self::branch(task))).await {
            Ok(sandbox) => sandbox,
            Err(e) => return Err(self.review_infra_failed(task, &round, e, false).await),
        };
        tracing::info!(task = %task.key, sandbox = %name, "starting reviewer");
        let req = RunRequest {
            run: name.clone(),
            role: Role::Reviewer,
            task: spec(task, context, self.path_of(&task.key)),
            repo: self.config.repo.repo(),
            base_branch: self.config.repo.base_branch.clone(),
            branch: Self::branch(task),
            grade: grade.clone(),
            pr: Some(pr.clone()),
            feedback: None,
            model: target.provider.resolve(profile.model),
            endpoint: target.provider.endpoint(),
            max_steps: profile.budget.steps,
            required_checks: Vec::new(),
            worker_checks: checks.to_vec(),
            blocked_hosts: self.blocked_hosts(&sandbox),
            allowed_hosts: self.allowed_hosts(),
            env: self.config.stack.env.clone(),
            credential,
            shots: self.config.shots(),
            plan: None,
        };
        let prior = shown.run.spend.unwrap_or_default();
        self.status.phase(&task.key, RunPhase::Reviewing, Some(&sandbox.name));
        let run =
            self.run_metered(&sandbox, Begin::Start(Box::new(req)), &task.key, &profile, prior, Duration::ZERO).await;
        // What the review came to is recorded before its sandbox goes, as a worker's is: a control plane that stops
        // between the two has the verdict and the spend, and reconcile destroys the sandbox it left.
        let recorded = self.record_review(task, &shown, &round, &sub, grade, run).await;
        // A sandbox that won't go doesn't undo the review either: reconcile destroys the orphan.
        if let Err(e) = self.destroy_sandbox(&sandbox).await {
            tracing::warn!(task = %task.key, error = %e, "couldn't destroy the reviewer's sandbox; reconcile will");
        }
        let run = recorded?;
        if let Err(e) = self.tracker.revoke_sub_agent(name).await {
            tracing::warn!(task = %task.key, error = %e, "couldn't revoke the reviewer's sub-agent; its token will expire");
        }
        self.act_on_review(task, pr, &round, run).await
    }

    /// Records what a reviewer's run came to, as the reviewer: the grade it raised the PR to, its spend, and for a
    /// verdict that it was reviewed. A run the infrastructure lost, or a record that can't be written, gives the round
    /// back ([`Factory::review_infra_failed`]) and is the error returned.
    async fn record_review(
        &self,
        task: &Task,
        shown: &Task,
        round: &Round,
        sub: &Arc<dyn Tracker>,
        grade: Option<PrGrade>,
        run: Run,
    ) -> Result<Finished> {
        let attempt = round.attempt;
        let run = match run {
            Run::Lost(e, spend) => {
                self.record_lost_spend(sub, &task.key, spend).await;
                return Err(self.review_infra_failed(task, round, e, false).await);
            }
            Run::Report(report, spend) => Finished::Report(report, spend),
            Run::Breach(reason, spend) => Finished::Breach(reason, spend),
        };
        // The raise is recorded before the review is: once an attempt is marked reviewed nothing asks for its verdict
        // again, and the gates would merge it at the grade it had (TRAIL-1746).
        if let Finished::Report(RunReport { result: RunResult::Reviewed(verdict), .. }, spend) = &run
            && let (Some(raise), Some(mut grade)) = (&verdict.raise_grade, grade)
            && grade.raise(raise.grade, &raise.reason)
            && let Err(e) = self.record_grade(shown, &grade).await
        {
            self.record_lost_spend(sub, &task.key, *spend).await;
            return Err(self.review_infra_failed(task, round, e, false).await);
        }
        // A request for changes is marked reviewed by `request_rework`, in the same write as the review it records, so
        // a review can't be counted as done without its rework being requested or the task parked.
        let (spend, reviewed, reviewed_head) = match &run {
            Finished::Report(RunReport { result: RunResult::Reviewed(v), .. }, s) => {
                (*s, (v.kind != VerdictKind::RequestChanges).then_some(attempt), round.head.clone())
            }
            Finished::Report(_, s) | Finished::Breach(_, s) => (*s, None, None),
        };
        // A reviewer that finished (a verdict, or a breach that is the task's doing) ends the run of infrastructure failures.
        let finished =
            matches!(run, Finished::Breach(..) | Finished::Report(RunReport { result: RunResult::Reviewed(_), .. }, _));
        let infra_failures = if finished { round.infra_prior.filter(|n| *n > 0).map(|_| 0) } else { None };
        // A review that ran again after a breach park was cut short settles that breach in the same write, so a later
        // rework reopening the task isn't parked for it.
        let settled = shown
            .run
            .review_breach
            .as_ref()
            .filter(|b| !b.parked && !matches!(run, Finished::Breach(..)))
            .map(|b| ReviewBreach { parked: true, ..b.clone() });
        let record = RunPatch {
            spend: Patch::Set(spend),
            reviewed: reviewed.into(),
            reviewed_head: reviewed_head.into(),
            infra_failures: infra_failures.into(),
            review_breach: Patch::from(settled),
            ..RunPatch::default()
        };
        // A review that can't be recorded didn't happen: the round is given back and the task reviewed again, rather
        // than acting on a verdict the task doesn't carry.
        if let Err(e) = sub.report(&task.key, record).await {
            return Err(self.review_infra_failed(task, round, e, false).await);
        }
        Ok(run)
    }

    /// Acts on a review that is recorded: the verdict's gates or rework, a round with no verdict given back, or a
    /// breach parked.
    async fn act_on_review(&self, task: &Task, pr: &PrRef, round: &Round, run: Finished) -> Result<Outcome> {
        let Round { attempt, before, retries, .. } = *round;
        match run {
            Finished::Report(RunReport { result: RunResult::Reviewed(verdict), .. }, _) => {
                self.backoff.release(&task.key);
                // Before the gates, which may merge the PR: a squash merge takes its title.
                if let Some(title) = &verdict.pr_title {
                    self.retitle(&task.key, pr, title).await;
                }
                if verdict.kind == VerdictKind::RequestChanges {
                    let requested = ChangesRequested {
                        reviewer: verdict.reviewer.clone(),
                        body: verdict.body.clone(),
                        attempt,
                        kind: RequestKind::Review,
                        head: round.head.clone(),
                        settled: false,
                        answered: false,
                    };
                    let rounds = before + 1;
                    // While the task is still in review, so the PR says the review asked for changes at any grade.
                    // Message only: a verdict that asks for changes mustn't approve, or merge on Lane's earlier approval.
                    let parks = rounds >= self.config.repo.max_review_rounds;
                    if let Err(e) = self.say_gates(&task.key, parks).await {
                        tracing::warn!(task = %task.key, error = %e, "couldn't evaluate the gates; the next reconcile retries");
                    }
                    self.request_rework(task, requested, rounds, retries).await?;
                } else if let Err(e) = self.evaluate_gates(&task.key).await {
                    tracing::warn!(task = %task.key, error = %e, "couldn't evaluate the gates; the next reconcile retries");
                }
                Ok(Outcome::Reviewed { pr: pr.clone(), verdict })
            }
            Finished::Report(report, _) => {
                tracing::warn!(task = %task.key, result = ?report.result, "review didn't produce a verdict");
                // No verdict, no round: handled like an infrastructure failure, so it backs off and is capped
                // rather than being reviewed again on every pass (TRAIL-267).
                let error = Error::Other(messages::review_without_verdict(&report.result));
                self.review_infra_failed(task, round, error, true).await;
                Ok(Outcome::AwaitingReview { pr: pr.clone() })
            }
            Finished::Breach(reason, _) => {
                // A breach is the task's doing, like a worker's: the round counts, and the task parks for a human
                // rather than being reviewed again on the next reconcile (TRAIL-319). The reviewer's sandbox has
                // already had its destroy attempted (a failed destroy is left for reconcile), so there's nothing
                // to suspend.
                self.backoff.release(&task.key);
                tracing::warn!(task = %task.key, %reason, "reviewer breached its budget; parking");
                // Recorded before the task is reopened, so a park cut short is finished by reconcile.
                let breach = ReviewBreach { round: round.number, attempt, reason: reason.clone(), parked: false };
                let pending = RunPatch::review_breach(breach.clone());
                if let Err(e) = self.tracker.report(&task.key, pending).await {
                    tracing::warn!(task = %task.key, error = %e, "couldn't record the reviewer's breach before parking");
                }
                self.tracker.reopen(&task.key).await?;
                self.park_review_breach(&task.key, breach, true, retries).await?;
                Ok(Outcome::Parked { reason })
            }
        }
    }

    /// Gives the PR the title its reviewer asked for, which a worker can't (TRAIL-1062). Best-effort: the review stands
    /// whatever its title comes to, so a failure is noted on the task for a person to rename it by hand.
    async fn retitle(&self, key: &TaskKey, pr: &PrRef, title: &str) {
        let Some(codehost) = &self.codehost else { return };
        match codehost.set_title(pr, title).await {
            Ok(()) => tracing::info!(task = %key, title, "renamed the PR as its reviewer asked"),
            Err(e) => {
                tracing::warn!(task = %key, title, error = %e, "couldn't rename the PR as its reviewer asked");
                if let Err(e) = self.tracker.note(key, &messages::retitle_failed_note(&pr.url, title, &e)).await {
                    tracing::warn!(task = %key, error = %e, "couldn't note the title the PR should have");
                }
            }
        }
    }

    /// A reviewer that failed on the infrastructure (TRAIL-213): the round doesn't count toward `max_review_rounds`,
    /// and the task waits out the same growing backoff as a worker's infrastructure failures before reconcile
    /// reviews it again. At `max_infra_failures` in a row the task is parked instead, saying so. `no_verdict` is for
    /// a reviewer that ended without calling for a verdict, which isn't the infrastructure's doing: the question
    /// says so. Returns the error to surface.
    async fn review_infra_failed(&self, task: &Task, round: &Round, error: Error, no_verdict: bool) -> Error {
        let &Round { ref name, before: rounds_before, retries, infra_prior: prior, .. } = round;
        // A deliberate stop gives the round back like a failure, but isn't one: no count, no backoff, no parking.
        let cancelled = matches!(error, Error::Cancelled);
        let max = self.config.repo.max_infra_failures.max(1);
        let setback = Setback::decide(&error, prior, self.held_setbacks(&task.key), max, false, self.outage.on());
        let Setback { failures, waits, waiting, .. } = setback;
        let park = setback.park.filter(|_| !cancelled);
        if cancelled {
            tracing::info!(task = %task.key, "review cancelled; the round doesn't count");
        } else {
            if no_verdict {
                tracing::warn!(task = %task.key, %error, failures, max, "reviewer ended without a verdict; the round doesn't count");
            } else {
                tracing::warn!(task = %task.key, %error, failures, max, waiting, waits, "reviewer failed on the infrastructure; the round doesn't count");
            }
            if park.is_none() {
                self.back_off(&task.key, &setback);
            }
        }
        // The retry's sub-agent and sandbox names carry the retry count: this one's sub-agent is revoked for good.
        let give_back = RunPatch {
            review_rounds: Patch::Set(rounds_before),
            retries: Patch::Set(retries + 1),
            infra_failures: Patch::from((!cancelled).then_some(setback.recorded())),
            ..RunPatch::default()
        };
        if let Err(e) = self.tracker.report(&task.key, give_back).await {
            tracing::warn!(task = %task.key, error = %e, "couldn't give the review round back");
        }
        if let Err(e) = self.tracker.revoke_sub_agent(name).await {
            tracing::warn!(task = %task.key, error = %e, "couldn't revoke the reviewer's sub-agent; reconcile will");
        }
        if let Some(why) = park {
            let question = match why {
                Park::Rejected => messages::rejected_question(&error.to_string()),
                Park::Waited => messages::resource_wait_question(waits, &error.to_string()),
                Park::Limit | Park::BrokenBase if no_verdict => {
                    messages::review_no_verdict_question(failures, max, &error.to_string())
                }
                Park::Limit | Park::BrokenBase => messages::review_infra_question(failures, max, &error.to_string()),
            };
            let parked = async {
                self.tracker.reopen(&task.key).await?;
                self.tracker.claim(&task.key).await?;
                self.tracker.ask(&task.key, &question).await
            };
            match parked.await {
                Ok(()) => {
                    self.backoff.release(&task.key);
                }
                Err(e) => {
                    tracing::warn!(task = %task.key, error = %e, "couldn't park the task; the next reconcile tries again");
                    self.park_failed(&self.tracker, &task.key, &setback).await;
                }
            }
        }
        error
    }

    /// Parks a task for its reviewer's breach: claims it if `claim`, marks the breach parked with a fresh review count
    /// for when a human reopens the task, then asks the question. The mark comes first so that a question that was
    /// asked can't be asked again once it's answered; it's taken back if the ask fails, so reconcile finishes the park.
    pub(crate) async fn park_review_breach(
        &self,
        key: &TaskKey,
        breach: ReviewBreach,
        claim: bool,
        retries: u32,
    ) -> Result<()> {
        if claim {
            self.tracker.claim(key).await?;
        }
        let question = messages::review_breach_question(breach.round, &breach.reason);
        let parked = RunPatch {
            review_breach: Patch::Set(ReviewBreach { parked: true, ..breach.clone() }),
            review_rounds: Patch::Set(0),
            retries: Patch::Set(retries + 1),
            ..RunPatch::default()
        };
        self.tracker.report(key, parked).await?;
        if let Err(e) = self.tracker.ask(key, &question).await {
            let undo = RunPatch {
                review_breach: Patch::Set(ReviewBreach { parked: false, ..breach.clone() }),
                review_rounds: Patch::Set(breach.round),
                retries: Patch::Set(retries),
                ..RunPatch::default()
            };
            if let Err(re) = self.tracker.report(key, undo).await {
                tracing::warn!(task = %key, error = %re, "couldn't take back the breach's park mark");
            }
            return Err(e);
        }
        Ok(())
    }

    /// Hands a parked task's request over to the person it waits for: a fresh count for when they reopen the task
    /// after sorting it out, a fresh run name (with the counts back at zero the next review would be named for a round
    /// whose reviewer is already revoked), and the request settled, so that whoever answers or reopens the task isn't
    /// asked to have it reworked again, pushed or not. One write, and a failure is logged: reconcile repeats it
    /// for a task still parked with its request unsettled at the limit, which is why it must be idempotent.
    /// `retries` is the count the run's names were last taken from, so the bump can't land on a revoked name.
    pub(crate) async fn settle_parked_request(&self, task: &Task, requested: &ChangesRequested, retries: u32) {
        let fresh = RunPatch {
            changes_requested: Patch::Set(ChangesRequested { settled: true, ..requested.clone() }),
            review_rounds: Patch::Set(0),
            conflict_reworks: Patch::Set(0),
            retries: Patch::Set(retries + 1),
            ..RunPatch::default()
        };
        if let Err(e) = self.tracker.report(&task.key, fresh).await {
            tracing::warn!(task = %task.key, error = %e, "couldn't settle the parked request and reset the counts");
        }
    }

    /// Parks a task with a question for a person. Claimed as it stands, whether open, in review or parked, never
    /// reopened first: if the claim then failed, an open, unheld task could start a rework (TRAIL-216). An approved
    /// task can't be claimed, so it is unapproved back to in review, still held, rather than passed through open.
    pub(crate) async fn park_in_place(&self, key: &TaskKey, question: &str) -> Result<()> {
        if self.tracker.show(key).await?.status == Status::Approved {
            self.tracker.unapprove(key).await?;
        }
        self.tracker.claim(key).await?;
        self.tracker.ask(key, question).await
    }

    /// Whether `pr` is some other PR than the one the factory makes for `task`: a worker says which PR it opened, and
    /// nothing else ties the two together (TRAIL-1768).
    pub(crate) async fn is_foreign(&self, task: &Task, pr: &PrRef) -> Result<bool> {
        let Some(codehost) = &self.codehost else { return Ok(false) };
        if pr.repo != self.config.repo.repo() {
            return Ok(true);
        }
        Ok(codehost.head_branch(pr).await?.as_deref() != Some(&Self::branch(task)))
    }

    /// Parks a task whose PR [`Factory::is_foreign`], and takes the PR off it, so that nothing acts on it again.
    pub(crate) async fn park_foreign(&self, task: &Task, pr: &PrRef) -> Result<Outcome> {
        tracing::error!(task = %task.key, pr = %pr.url, "the PR reported for the task isn't from its branch; parking");
        self.forget_merge_path(&task.key);
        let repo = self.config.repo.repo().slug();
        self.park_in_place(&task.key, &messages::foreign_pr_question(&pr.url, &repo, &Self::branch(task))).await?;
        self.tracker.report(&task.key, RunPatch { pr: Patch::Clear, ..RunPatch::default() }).await?;
        Ok(Outcome::Parked { reason: format!("{} isn't the task's own PR", pr.url) })
    }

    /// A review asked for changes: the task stays in review, now with changes requested, and has the review in its
    /// metadata, so the next run starts a fresh sandbox from the PR branch and is told what to fix. The task is parked
    /// instead once `round` reviews have asked for changes, which is when a human should look. Reconcile finishes this
    /// if it's cut short.
    pub(crate) async fn request_rework(
        &self,
        task: &Task,
        requested: ChangesRequested,
        round: u32,
        retries: u32,
    ) -> Result<()> {
        // `round` counts what the request is: review rounds, or conflict reworks for a conflict (TRAIL-221).
        let max = if requested.kind.is_review() {
            self.config.repo.max_review_rounds
        } else {
            self.config.repo.max_conflict_reworks
        };
        let (reviewer, body, kind) = (requested.reviewer.clone(), requested.body.clone(), requested.kind);
        // Recorded before the request is made visible, so the run that picks it up can't miss the review.
        // The round it is goes in the same write, so a stop between the two can't count it twice (TRAIL-322).
        let update = RunPatch {
            review_rounds: Patch::from(kind.is_review().then_some(round)),
            conflict_reworks: Patch::from((!kind.is_review()).then_some(round)),
            // Only a review marks the attempt reviewed. A conflict or failed CI is the factory's own request, and one
            // dropped without a rework (the conflict cleared) must leave a review still owed as owed (TRAIL-1470).
            reviewed: Patch::from(kind.is_review().then_some(requested.attempt)),
            // A review's request is on the head it read. A request reconcile took up from a verdict alone (the
            // review's own record was cut short, or a person left it) has no other mark of that head, and without
            // one a push since is never seen as owed a review (TRAIL-1470).
            reviewed_head: Patch::from(requested.head.clone().filter(|_| kind.is_review())),
            attempt_base: Patch::Set(requested.attempt),
            changes_requested: Patch::Set(requested.clone()),
            ..RunPatch::default()
        };
        self.tracker.report(&task.key, update).await?;
        // The PR no longer waits on a person; it is told again if it comes back to them.
        self.forget_review_notice(task).await;
        if round >= max {
            tracing::warn!(task = %task.key, round, "the reviewer still wants changes; parking");
            let question = match kind {
                RequestKind::Ci => messages::ci_rework_limit_question(round, max, &body),
                RequestKind::Conflict => messages::conflict_rework_limit_question(round, max),
                RequestKind::Review => messages::review_rework_limit_question(round, max, &reviewer, &body),
            };
            self.park_in_place(&task.key, &question).await?;
            // Last, so a reconcile that finishes a park cut short still sees the round that hit the limit. If the
            // write is lost, reconcile retries it while the task waits for a person (`settle_parked_request`).
            self.settle_parked_request(task, &requested, retries).await;
            return Ok(());
        }
        // The task stays in review: a reviewer's verdict is already its newest review comment, and a conflict or
        // CI failure gets one from the factory, so it is listed as having changes requested until a worker's
        // handoff answers it (TRAIL-963).
        if !kind.is_review() {
            // An approval doesn't survive the request. `task` may be older than the merger's own approval, or newer
            // than a caller's unapprove, so the tracker is asked.
            if self.tracker.show(&task.key).await?.status == Status::Approved {
                self.tracker.unapprove(&task.key).await?;
            }
            let verdict = Verdict {
                kind: VerdictKind::RequestChanges,
                body,
                reviewer,
                model: None,
                raise_grade: None,
                pr_title: None,
            };
            self.tracker.record_verdict(&task.key, &verdict).await?;
        }
        tracing::info!(task = %task.key, round, "changes requested; left in review for a rework");
        Ok(())
    }
}

/// A reviewer's name: the round's, with the count of infrastructure retries so a retried round gets a fresh one.
pub(crate) fn reviewer_name(task: &TaskKey, attempt: u32, round: u32, retries: u32) -> String {
    match retries {
        0 => review_name(task, attempt, round),
        n => format!("{}-{n}", review_name(task, attempt, round)),
    }
}
