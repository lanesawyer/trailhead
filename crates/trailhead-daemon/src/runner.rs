use std::collections::BTreeMap;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use tokio::sync::{Notify, mpsc};
use trailhead_factory::messages::{self, Filed};
use trailhead_factory::{
    AttachmentRole, Check, CheckResult, CodeHost, Credential, Error, EventSink, FollowUp, Harness, InstallHost, NewPr,
    Picture, PlanContext, PlanFiles, PrRef, PrepareRequest, RaiseGrade, Result, Role, RunContext, RunEvent, RunOutcome,
    RunPatch, RunReport, RunRequest, RunResult, ShotFiles, Shots, TaskKey, Tracker, Usage, Verdict, VerdictKind,
};

use crate::shots::{Shot, Taken};

/// Turns a run's credential into a tracker handle acting as the sandbox's sub-agent.
pub type Connect =
    Arc<dyn Fn(Credential) -> Pin<Box<dyn Future<Output = Result<Arc<dyn Tracker>>> + Send>> + Send + Sync>;

/// The repo checkout inside a sandbox.
#[async_trait]
pub trait Workspace: Send + Sync {
    fn dir(&self) -> PathBuf;
    /// Which hosts installing `req`'s tools needs, worked out offline.
    async fn install_hosts(&self, _req: &PrepareRequest) -> Result<Vec<InstallHost>> {
        Ok(Vec::new())
    }
    async fn prepare(&self, req: &PrepareRequest) -> Result<()>;
    async fn check(&self, check: &Check) -> CheckResult;
    /// The `[factory.stack] env` that `check` and `agent_env` add on top of mise's environment, until it's set again.
    fn set_env(&self, _env: &BTreeMap<String, String>) {}
    /// Environment for the agent on top of the daemon's: the `[stack]` tools' mise environment, when there are any.
    async fn agent_env(&self) -> BTreeMap<String, String> {
        BTreeMap::new()
    }
    /// Returns once none of `hosts` resolve, or fails if they still do after a while.
    async fn confirm_blocked(&self, hosts: &[String]) -> Result<()>;
    /// The commit sha the checkout is at.
    async fn head(&self) -> Result<String>;
    /// The commit being merged into the checkout, while a merge is under way (`PrepareRequest::merge_base`).
    async fn merge_head(&self) -> Result<Option<String>>;
    /// The newest commit of `origin/<base>` that HEAD has and `start` doesn't: a merge of the base branch
    /// the agent started and committed itself (no `MERGE_HEAD` is left), or fast-forwarded to; the tip unless it fetched again.
    async fn merged_base(&self, start: &str, base: &str) -> Result<Option<String>>;
    /// Whether `commit` is an ancestor of (or is) the checkout's HEAD.
    async fn contains(&self, commit: &str) -> Result<bool>;
    /// The files that have `<<<<<<<` or `>>>>>>>` lines added since `start`, committed or not.
    async fn conflict_markers(&self, start: &str, base: &str) -> Result<Vec<String>>;
    /// The files the checkout changes against the base branch's remote head (`origin/<base>`), committed or not.
    async fn changed_files(&self, base: &str) -> Result<Vec<String>>;
    /// Whether the checkout has uncommitted changes or commits that are not on `origin/<remote_branch>`.
    async fn unpublished(&self, remote_branch: &str) -> Result<bool>;
    /// Draws the repo's views with `shots`' command, on the checkout as it is and on the commit its change is
    /// against (as `changed_files` reads it), and keeps the views that differ.
    async fn shots(&self, shots: &Shots, base: &str) -> Taken;
    /// Writes `shots` as PNG files outside the checkout, where a reviewing agent can open them.
    async fn keep_shots(&self, shots: &[Shot]) -> Result<Vec<ShotFiles>>;
    /// Where a planner of `task` writes its turn and keeps its session: beside the checkout, so nothing of it is in
    /// the checkout, and on the sandbox's disk, so it lasts while the sandbox is held.
    fn plan_dir(&self, task: &TaskKey) -> PathBuf {
        let dir = self.dir();
        let mut name = dir.file_name().unwrap_or_default().to_os_string();
        name.push(".plan");
        dir.with_file_name(name).join(task.as_str())
    }
}

/// Whether a run of `role` holds the task's claim, as a worker and a planner do: it claims and renews it.
fn holds_claim(role: Role) -> bool {
    matches!(role, Role::Worker | Role::Planner)
}

/// What became of the merge of the base branch that a run's checkout started with, if any.
#[derive(PartialEq)]
enum Merge {
    None,
    /// Under way or committed: published as a merge commit.
    Merged,
    /// Abandoned by the agent; the commit that was being merged is not in its tree.
    Lost(String),
}

/// How often a worker renews its claim while the agent runs. Leases default to 30 minutes.
pub const RENEW_EVERY: Duration = Duration::from_secs(10 * 60);

/// How often the daemon tells the control plane how quiet the agent has been, while a run is going.
pub const HEARTBEAT_EVERY: Duration = Duration::from_secs(30);

fn pr_footer(req: &RunRequest, agent: &str) -> String {
    messages::pr_footer(agent, &req.model, &req.task.key)
}

/// How long an agent has been quiet.
struct Quiet {
    since: tokio::time::Instant,
    tools: u32,
}

impl Quiet {
    fn note(&mut self, ev: &RunEvent) {
        match ev {
            RunEvent::ToolCall { .. } => self.tools += 1,
            RunEvent::ToolResult => self.tools = self.tools.saturating_sub(1),
            _ => {}
        }
        self.since = tokio::time::Instant::now();
    }

    /// Whole seconds of quiet, not counting a tool call's running time.
    fn secs(&self) -> u64 {
        if self.tools > 0 { 0 } else { self.since.elapsed().as_secs() }
    }
}

/// The most follow-ups one review may file, so a runaway reviewer can't flood the project.
const MAX_FOLLOW_UPS: usize = 10;

/// How many times, and how far apart, a PR's head is read again while it still names the commit from before a push:
/// a host can answer with the old one for a moment, and the pictures have to be filed under the new one.
const HEAD_READS: u32 = 5;
const HEAD_READ_EVERY: Duration = Duration::from_secs(2);

/// How long publishing keeps retrying a transient failure before the task is parked.
const PUBLISH_RETRY_FOR: Duration = Duration::from_secs(10 * 60);

/// The daemon's duties for one run: claim, run the harness, run checks, publish and open the PR, or review it,
/// and record the result in the tracker as the sandbox's sub-agent.
pub struct Runner {
    pub harness: Arc<dyn Harness>,
    pub codehost: Arc<dyn CodeHost>,
    pub workspace: Arc<dyn Workspace>,
    pub connect: Connect,
    pub renew_every: Duration,
    pub heartbeat_every: Duration,
}

/// How long a prepare may take, its tool installs and a cold `setup` build included, before it is taken to hang. A cold
/// build of this repo with every target takes over 15 minutes on 4 CPUs.
const PREPARE_PATIENCE: Duration = Duration::from_secs(90 * 60);

impl Runner {
    pub async fn install_hosts(&self, req: &PrepareRequest) -> Result<Vec<InstallHost>> {
        self.workspace.install_hosts(req).await
    }

    pub async fn prepare(&self, req: &PrepareRequest) -> Result<()> {
        match tokio::time::timeout(PREPARE_PATIENCE, self.workspace.prepare(req)).await {
            Ok(prepared) => prepared,
            Err(_) => {
                let minutes = PREPARE_PATIENCE.as_secs() / 60;
                Err(Error::Other(format!("preparing the checkout took over {minutes} minutes, so it was given up on")))
            }
        }
    }

    pub async fn unpublished(&self, remote_branch: &str) -> Result<bool> {
        self.workspace.unpublished(remote_branch).await
    }

    /// Runs one step until it finishes or `cancel` fires, which ends it with `Error::Cancelled`. A cancel during the
    /// checks stops them before anything is published; once publishing starts, the step runs to the end.
    pub async fn run(&self, req: RunRequest, events: EventSink, cancel: Arc<Notify>) -> Result<RunReport> {
        let key = &req.task.key;
        self.workspace.set_env(&req.env);
        self.workspace.confirm_blocked(&req.blocked_hosts).await?;
        tracing::info!(task = %key, role = req.role.as_str(), "egress confirmed; starting");
        let tracker = (self.connect)(req.credential.clone()).await?;
        if holds_claim(req.role) {
            tracker.claim(&req.task.key).await?;
            tracing::info!(task = %key, "claimed");
        }
        let (diff, title) = match &req.pr {
            Some(pr) if req.role == Role::Reviewer => {
                // Only so the reviewer can check it; a review goes ahead without it.
                let title = match self.codehost.title(pr).await {
                    Ok(t) => Some(t),
                    Err(e) => {
                        tracing::warn!(task = %key, error = %e, "couldn't read the PR's title");
                        None
                    }
                };
                (Some(self.codehost.diff(pr).await?), title)
            }
            _ => (None, None),
        };
        let ctx = RunContext {
            role: req.role,
            task: req.task.clone(),
            workdir: self.workspace.dir(),
            model: req.model.clone(),
            endpoint: req.endpoint.clone(),
            max_steps: req.max_steps,
            diff,
            checks: req.worker_checks.clone(),
            title,
            base_branch: (req.role == Role::Reviewer).then(|| req.base_branch.clone()),
            env: self.workspace.agent_env().await,
            shots: self.reviewer_shots(&req, tracker.as_ref()).await,
            plan: req.plan.clone().map(|planning| PlanContext {
                planning,
                files: PlanFiles::in_dir(&self.workspace.plan_dir(&req.task.key)),
            }),
        };
        tracing::info!(task = %key, "agent starting");
        // Where the agent's work starts, which is what it's published on top of.
        let start = self.workspace.head().await?;
        let merging_before = self.workspace.merge_head().await?;
        // One timer for both phases, so the drive-to-finish boundary doesn't restart it.
        let mut renew = tokio::time::interval_at(tokio::time::Instant::now() + self.renew_every, self.renew_every);
        let (mut outcome, usage) = self.drive(&req, ctx, tracker.as_ref(), &cancel, &events, &mut renew).await?;
        // A merge of the base branch is published as one, or the PR would still conflict. It may be one prepare
        // started or one the agent did itself, so read it again now, preferring that.
        let now = self.workspace.merge_head().await?;
        // A merge the agent abandoned (`git merge --abort`, a rebase) leaves a tree without the base's changes, so
        // naming the base as a parent would make merging the PR revert what landed there.
        let mut lost_merge = None;
        if let (None, Some(before)) = (&now, &merging_before)
            && matches!(outcome, RunOutcome::Changes { .. })
            && !self.workspace.contains(before).await?
        {
            lost_merge = Some(before.clone());
        }
        let mut merging = now.or(merging_before).filter(|_| lost_merge.is_none());
        // One the agent both started and committed leaves no MERGE_HEAD to see, only the base's commits in HEAD's
        // history that the run's start didn't have (a merge commit, a fast-forward, or a merge of an older tip).
        if merging.is_none() && lost_merge.is_none() && matches!(outcome, RunOutcome::Changes { .. }) {
            merging = self.workspace.merged_base(&start, &req.base_branch).await?;
        }
        let merge = match (&merging, lost_merge) {
            (_, Some(base)) => Merge::Lost(base),
            (Some(_), None) => Merge::Merged,
            (None, None) => Merge::None,
        };
        if let (Some(merging), RunOutcome::Changes { commits, .. }) = (merging, &mut outcome)
            && let Some(last) = commits.last_mut()
        {
            last.merges.push(merging);
        }
        tracing::info!(task = %key, "agent finished");
        // The checks can go quiet for minutes (a build, the tests), which isn't the agent stalling.
        let beating = async {
            loop {
                tokio::time::sleep(self.heartbeat_every).await;
                let _ = events.send(RunEvent::Heartbeat { quiet_secs: 0 });
            }
        };
        // The checks and publishing retries can outlast a lease too, so a worker keeps renewing through them.
        let renewing = async {
            if !holds_claim(req.role) {
                return std::future::pending::<()>().await;
            }
            loop {
                renew.tick().await;
                Self::renew(tracker.as_ref(), &req.task.key).await;
            }
        };
        // What the checks found, kept here so a failure after them doesn't lose it.
        let mut ran = Vec::new();
        let finished = tokio::select! {
            done = self.finish(&req, tracker.as_ref(), outcome, &cancel, &start, merge, &events, &mut ran) => done,
            () = beating => unreachable!("heartbeats don't end"),
            () = renewing => unreachable!("renewals don't end"),
        };
        let (result, checks) = match finished {
            Ok(done) => done,
            Err(Error::Cancelled) => return Err(Error::Cancelled),
            // The agent's run is over, so the control plane is told how it came out rather than an error, which it
            // takes for an infrastructure failure and hands the attempt back (TRAIL-214).
            Err(e) => {
                tracing::warn!(task = %key, error = %e, "finishing the run failed");
                if holds_claim(req.role)
                    && let Err(e) = tracker.release(&req.task.key).await
                {
                    tracing::warn!(task = %key, error = %e, "couldn't release the task");
                }
                (RunResult::Failed(messages::finishing_failed(&e)), ran)
            }
        };
        Ok(RunReport { result, checks, usage })
    }

    /// For a reviewer of a repo that takes pictures: the ones the worker attached for the PR's head, as files it can
    /// open. A review goes ahead without them, so a failure is logged and comes to none.
    async fn reviewer_shots(&self, req: &RunRequest, tracker: &dyn Tracker) -> Vec<ShotFiles> {
        let (Role::Reviewer, Some(_), Some(pr)) = (req.role, &req.shots, &req.pr) else { return Vec::new() };
        let key = &req.task.key;
        let kept = async {
            let head = self.codehost.head(pr).await?;
            let mut shots: Vec<Shot> = Vec::new();
            for picture in tracker.pictures(key, &head).await? {
                let at = match shots.iter().position(|s| s.name == picture.name) {
                    Some(at) => at,
                    None => {
                        shots.push(Shot { name: picture.name.clone(), before: None, after: None });
                        shots.len() - 1
                    }
                };
                match picture.role {
                    AttachmentRole::Before => shots[at].before = Some(picture.png),
                    AttachmentRole::After => shots[at].after = Some(picture.png),
                }
            }
            if shots.is_empty() {
                return Ok(Vec::new());
            }
            self.workspace.keep_shots(&shots).await
        };
        match kept.await {
            Ok(files) => files,
            Err(e) => {
                tracing::warn!(task = %key, error = %e, "couldn't hand the reviewer the change's pictures");
                Vec::new()
            }
        }
    }

    /// Takes the change's pictures when the repo has a `[factory.shots]` whose paths the change touches. What comes
    /// back is never a failure of the run.
    async fn take_shots(&self, req: &RunRequest) -> Taken {
        let Some(shots) = &req.shots else { return Taken::default() };
        match self.workspace.changed_files(&req.base_branch).await {
            Ok(files) if !shots.applies_to(&files) => Taken::default(),
            Ok(_) => {
                tracing::info!(task = %req.task.key, "taking the change's pictures");
                let taken = self.workspace.shots(shots, &req.base_branch).await;
                tracing::info!(task = %req.task.key, differ = taken.shots.len() + taken.more, failed = ?taken.failed, "pictures taken");
                taken
            }
            Err(e) => Taken::failed(format!("the changed files couldn't be listed: {e}")),
        }
    }

    /// The head of a rework's PR before its push, when there are pictures to file under the one after it.
    async fn head_before_push(&self, req: &RunRequest, taken: &Taken) -> Option<String> {
        let pr = req.pr.as_ref().filter(|_| !taken.shots.is_empty())?;
        self.codehost.head(pr).await.ok()
    }

    /// Attaches a published change's pictures to its task, as the set its PR's head names, which is how a reviewer
    /// finds them. `pushed_over` is the head a rework's push replaced. The PR already says the pictures exist, so a
    /// failure is said there too; it never fails the run.
    async fn attach_shots(
        &self,
        req: &RunRequest,
        tracker: &dyn Tracker,
        pr: &PrRef,
        pushed_over: Option<String>,
        shots: Vec<Shot>,
    ) {
        if shots.is_empty() {
            return;
        }
        let key = &req.task.key;
        let attached = async {
            let mut head = self.codehost.head(pr).await?;
            for _ in 1..HEAD_READS {
                if Some(&head) != pushed_over.as_ref() {
                    break;
                }
                tokio::time::sleep(HEAD_READ_EVERY).await;
                head = self.codehost.head(pr).await?;
            }
            for shot in shots {
                for (role, png) in [(AttachmentRole::Before, shot.before), (AttachmentRole::After, shot.after)] {
                    if let Some(png) = png {
                        tracker.attach(key, &head, Picture { name: shot.name.clone(), role, png }).await?;
                    }
                }
            }
            Ok::<_, Error>(())
        };
        if let Err(e) = attached.await {
            tracing::warn!(task = %key, error = %e, "couldn't attach the change's pictures");
            let body = format!("{}{}", messages::shots_not_attached(&e.to_string()), pr_footer(req, tracker.agent()));
            if let Err(e) = self.codehost.comment(pr, &body).await {
                tracing::warn!(task = %key, error = %e, "couldn't say so on the PR");
            }
        }
    }

    /// Renews the claim, logging a failure.
    async fn renew(tracker: &dyn Tracker, key: &TaskKey) {
        if let Err(e) = tracker.renew(key).await {
            tracing::warn!(task = %key, error = %e, "renewing the claim failed");
        }
    }

    /// Runs the harness, forwarding its events and totting up usage, renewing a worker's claim as it goes.
    async fn drive(
        &self,
        req: &RunRequest,
        ctx: RunContext,
        tracker: &dyn Tracker,
        cancel: &Notify,
        events: &EventSink,
        renew: &mut tokio::time::Interval,
    ) -> Result<(RunOutcome, Usage)> {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let run = match (&req.feedback, req.role) {
            (Some(feedback), Role::Worker) => self.harness.resume(ctx, feedback.clone(), tx),
            _ => self.harness.run(ctx, tx),
        };
        tokio::pin!(run);
        let mut beat =
            tokio::time::interval_at(tokio::time::Instant::now() + self.heartbeat_every, self.heartbeat_every);
        let mut usage = Usage::default();
        // When the agent last did anything, and how many tool calls are running: time spent in a tool isn't quiet.
        let mut quiet = Quiet { since: tokio::time::Instant::now(), tools: 0 };
        let mut forward = |ev: RunEvent, quiet: &mut Quiet| {
            if let RunEvent::Usage { usage: u, .. } = &ev {
                usage += *u;
            }
            quiet.note(&ev);
            let _ = events.send(ev);
        };
        let outcome = loop {
            tokio::select! {
                biased;
                _ = cancel.notified() => return Err(Error::Cancelled),
                Some(ev) = rx.recv() => forward(ev, &mut quiet),
                _ = beat.tick() => {
                    let quiet_secs = quiet.secs();
                    let _ = events.send(RunEvent::Heartbeat { quiet_secs });
                }
                _ = renew.tick(), if holds_claim(req.role) => Self::renew(tracker, &req.task.key).await,
                out = &mut run => break out?,
            }
        };
        while let Ok(ev) = rx.try_recv() {
            forward(ev, &mut quiet);
        }
        Ok((outcome, usage))
    }

    async fn publish(
        &self,
        req: &RunRequest,
        agent: &str,
        start: &str,
        commits: Vec<trailhead_factory::Commit>,
        summary: String,
        notes: &str,
    ) -> Result<PrRef> {
        // Checked here as well as in the harness, so no harness can open a PR the changelog would drop.
        let title = commits
            .first()
            .and_then(|c| c.message.lines().next())
            .filter(|t| t.strip_suffix(&format!(" [{}]", req.task.key)).is_some_and(trailhead_factory::is_conventional))
            .map(str::to_string);
        self.with_retries(req, "publishing", || self.codehost.publish(&req.repo, start, &req.branch, &commits)).await?;
        match &req.pr {
            Some(pr) => {
                // The PR is already open, so a note on a flaky or skipped check goes on it as a comment.
                if !notes.is_empty() {
                    let body = format!("{}{}", notes.trim_start(), pr_footer(req, agent));
                    self.with_retries(req, "commenting on the PR", || self.codehost.comment(pr, &body)).await?;
                }
                Ok(pr.clone())
            }
            None => {
                let new = NewPr {
                    branch: req.branch.clone(),
                    base: req.base_branch.clone(),
                    title: title.unwrap_or_else(|| {
                        trailhead_factory::conventional_title(None, &req.task.key, &req.task.title).0
                    }),
                    body: format!("{summary}{notes}{}", pr_footer(req, agent)),
                };
                self.with_retries(req, "opening the PR", || self.codehost.open_pr(&req.repo, new.clone())).await
            }
        }
    }

    /// Runs a code host call, asking again after a transient failure (a 5xx, a timeout) with a growing wait, until
    /// the waits add up to `PUBLISH_RETRY_FOR`. Anything else the host answers (a 403, a 422, a moved branch) is
    /// returned at once. Repeating is safe for what publishing does: blobs and trees are content-addressed, an
    /// unreferenced commit is harmless, and the branch ref moves last, only from `start`. A retry after a ref write
    /// that landed behind a 5xx finds the branch already at the new commits and is recognized as already published
    /// (TRAIL-763), not rejected as a moved branch. `open_pr` resolves a 422 for an existing PR to that PR, and a
    /// repeated comment at worst posts twice.
    async fn with_retries<T, F, Fut>(&self, req: &RunRequest, what: &str, mut call: F) -> Result<T>
    where
        F: FnMut() -> Fut,
        Fut: std::future::Future<Output = Result<T>>,
    {
        let mut wait = Duration::from_secs(5);
        let mut waited = Duration::ZERO;
        loop {
            match call().await {
                // A rate limit that outlasts the retries is given up on at once: every ask before then is refused.
                Err(e)
                    if e.is_transient()
                        && waited < PUBLISH_RETRY_FOR
                        && e.wait().is_none_or(|asked| waited + asked <= PUBLISH_RETRY_FOR) =>
                {
                    let pause = e.wait().map_or(wait, |asked| asked.max(wait));
                    tracing::warn!(task = %req.task.key, error = %e, ?pause, "{what} failed; retrying");
                    tokio::time::sleep(pause).await;
                    waited += pause;
                    wait = (wait * 2).min(Duration::from_secs(120));
                }
                done => return done,
            }
        }
    }

    /// Records a reviewer's verdict in the tracker, with any raise of the grade, files its follow-ups and posts it on
    /// the PR.
    async fn record_verdict(
        &self,
        req: &RunRequest,
        tracker: &dyn Tracker,
        verdict: &Verdict,
        follow_ups: &[FollowUp],
    ) -> Result<()> {
        let key = &req.task.key;
        // The raise goes before the verdict that carries it: the tracker's record of a verdict has no raise, so a
        // run lost between the two is reviewed again at the raised grade instead of forgetting it (TRAIL-1746).
        if let Some(raise) = &verdict.raise_grade {
            self.raise_grade(tracker, req, raise).await?;
        }
        // Recorded before the comment: if Trailhead refuses it, a retried review mustn't have already posted
        // to GitHub.
        tracker.record_verdict(key, verdict).await?;
        // Only an approval files them: a rework may well fix what a request for changes mentions.
        let filed = if verdict.kind == VerdictKind::Approve {
            self.file_follow_ups(tracker, key, req.pr.as_ref(), follow_ups).await
        } else {
            Vec::new()
        };
        if let Some(pr) = &req.pr {
            // The grade as the control plane will settle it, with the reviewer's raise.
            let mut grade = req.grade.clone();
            if let (Some(g), Some(raise)) = (&mut grade, &verdict.raise_grade) {
                g.raise(raise.grade, &raise.reason);
            }
            let comment = messages::review_comment(verdict, grade.as_ref(), &filed);
            // The verdict is recorded, so a host that won't take the comment doesn't undo the review.
            if let Err(e) = self.with_retries(req, "commenting on the PR", || self.codehost.comment(pr, &comment)).await
            {
                tracing::warn!(task = %key, error = %e, "couldn't post the review on the PR; the tracker has it");
            }
        }
        Ok(())
    }

    /// Raises the task to the grade its reviewer asks for, with a note saying why. A reviewer can't lower a grade, and
    /// a task with none is a person's to grade.
    async fn raise_grade(&self, tracker: &dyn Tracker, req: &RunRequest, raise: &RaiseGrade) -> Result<()> {
        let key = &req.task.key;
        let Some(mut grade) = req.grade.clone() else { return Ok(()) };
        let Some(have) = tracker.show(key).await?.grade else { return Ok(()) };
        if raise.grade > have && grade.raise(raise.grade, &raise.reason) {
            tracker.raise_grade(key, grade.grade).await?;
            tracker.note(key, &messages::grade_raised_note(grade.grade, have, &grade.reasons.join("; "))).await?;
        }
        Ok(())
    }

    /// Files each follow-up as a task in the reviewed task's project, unqueued, pointing back at the task and PR. A
    /// title already open is reused. One that can't be filed is logged and skipped: the review stands without it.
    async fn file_follow_ups(
        &self,
        tracker: &dyn Tracker,
        source: &TaskKey,
        pr: Option<&PrRef>,
        follow_ups: &[FollowUp],
    ) -> Vec<Filed> {
        let project = source.project();
        let mut filed: Vec<Filed> = Vec::new();
        for f in follow_ups.iter().take(MAX_FOLLOW_UPS) {
            let title = f.title.trim().to_string();
            if title.is_empty() || filed.iter().any(|x| x.title.eq_ignore_ascii_case(&title)) {
                continue;
            }
            let result = match tracker.find_open_by_title(project, &title).await {
                Ok(Some(key)) => Ok(Filed { key, title: title.clone(), existing: true }),
                Ok(None) => {
                    let description =
                        messages::follow_up_description(&f.description, source, pr.map(|p| p.url.as_str()));
                    tracker.create_task(project, &title, &description, f.priority).await.map(|key| Filed {
                        key,
                        title: title.clone(),
                        existing: false,
                    })
                }
                Err(e) => Err(e),
            };
            match result {
                Ok(f) => filed.push(f),
                Err(e) => tracing::warn!(task = %source.0, %title, error = %e, "couldn't file a review follow-up"),
            }
        }
        filed
    }

    /// Runs each check that applies to the change, rerunning one that fails once in case it was a flake. A check
    /// scoped to paths the change didn't touch is reported as skipped. Returns the final results and the names of
    /// checks that passed on the rerun.
    async fn checks(&self, base: &str, checks: &[Check]) -> (Vec<CheckResult>, Vec<String>) {
        let mut out = Vec::with_capacity(checks.len());
        let mut retried = Vec::new();
        // Only worked out when a check is scoped. If it can't be, every check runs: a skip must not hide a failure.
        let changed = if checks.iter().any(|c| !c.paths.is_empty()) {
            match self.workspace.changed_files(base).await {
                Ok(files) => Some(files),
                Err(e) => {
                    tracing::warn!(error = %e, "couldn't list the changed files; running every check");
                    None
                }
            }
        } else {
            None
        };
        for check in checks {
            if changed.as_ref().is_some_and(|files| !check.applies_to(files)) {
                out.push(CheckResult::skipped(&check.name));
                continue;
            }
            let mut result = self.workspace.check(check).await;
            if !result.passed {
                tracing::warn!(check = %check.name, "check failed; rerunning once");
                result = self.workspace.check(check).await;
                if result.passed {
                    retried.push(check.name.clone());
                }
            }
            out.push(result);
        }
        (out, retried)
    }

    #[expect(clippy::too_many_arguments)]
    async fn finish(
        &self,
        req: &RunRequest,
        tracker: &dyn Tracker,
        outcome: RunOutcome,
        cancel: &Notify,
        start: &str,
        merge: Merge,
        events: &EventSink,
        ran: &mut Vec<CheckResult>,
    ) -> Result<(RunResult, Vec<CheckResult>)> {
        let key = &req.task.key;
        // A planner changes nothing: whatever it claims to have made, it isn't published.
        let outcome = match outcome {
            RunOutcome::Changes { .. } if req.role == Role::Planner => {
                RunOutcome::Failed { reason: "a planner made changes, which planning never publishes".into() }
            }
            outcome => outcome,
        };
        match outcome {
            RunOutcome::PlanTurn(turn) => Ok((RunResult::PlanTurn(turn), Vec::new())),
            RunOutcome::Changes { commits, summary } => {
                if let Merge::Lost(base) = &merge {
                    let (reason, note) = messages::merge_abandoned(base);
                    tracker.note(key, &note).await?;
                    tracker.report(key, RunPatch::failure(note)).await?;
                    tracker.release(key).await?;
                    return Ok((RunResult::Failed(reason), vec![]));
                }
                // A rebase rewrites the agent's commits, so the checkout no longer builds on `start`, which is what
                // the commits are published on top of. Publishing would drop or duplicate what the branch had.
                if !self.workspace.contains(start).await? {
                    let (reason, note) = messages::branch_rewritten(start);
                    tracker.note(key, &note).await?;
                    tracker.report(key, RunPatch::failure(note)).await?;
                    tracker.release(key).await?;
                    return Ok((RunResult::Failed(reason), vec![]));
                }
                // The checks only catch markers in files they compile, so look for them in everything changed.
                if merge == Merge::Merged {
                    let files = self.workspace.conflict_markers(start, &req.base_branch).await?;
                    if !files.is_empty() {
                        let (reason, note) = messages::conflict_markers_left(&files);
                        tracker.note(key, &note).await?;
                        tracker.report(key, RunPatch::failure(note)).await?;
                        tracker.release(key).await?;
                        return Ok((RunResult::Failed(reason), vec![]));
                    }
                }
                let _ = events.send(RunEvent::Checking);
                let (checks, retried) = tokio::select! {
                    biased;
                    _ = cancel.notified() => return Err(Error::Cancelled),
                    done = self.checks(&req.base_branch, &req.required_checks) => done,
                };
                ran.clone_from(&checks);
                if let Some(failed) = checks.iter().find(|c| !c.passed) {
                    let reason = messages::check_failed_reason(&failed.name);
                    let note = messages::checks_failed_note(&checks);
                    tracker.note(key, &note).await?;
                    tracker.report(key, RunPatch::failure(note)).await?;
                    tracker.release(key).await?;
                    return Ok((RunResult::Failed(reason), checks));
                }
                // After the checks, which built what the pictures need, and before publishing, so the PR names them.
                let taken = tokio::select! {
                    biased;
                    _ = cancel.notified() => return Err(Error::Cancelled),
                    taken = self.take_shots(req) => taken,
                };
                let _ = events.send(RunEvent::Publishing);
                let differ: Vec<_> = taken.shots.iter().map(|s| (s.name.clone(), s.change())).collect();
                let notes = format!(
                    "{}{}{}",
                    messages::flaky_checks(&retried),
                    messages::skipped_checks(&checks),
                    messages::shots_note(key, &differ, taken.more, taken.failed.as_deref())
                );
                let pushed_over = self.head_before_push(req, &taken).await;
                let pr = match self.publish(req, tracker.agent(), start, commits, summary, &notes).await {
                    Ok(pr) => pr,
                    // The agent's work is done and checked; retrying the whole run would only hit the same wall, so
                    // park the task with the reason instead, keeping the sandbox and its checkout.
                    Err(e) => {
                        let question = messages::publish_failed_question(&e);
                        tracker.ask(key, &question).await?;
                        return Ok((RunResult::NeedsInput(question), checks));
                    }
                };
                // The PR is open and the work checked, so a tracker that fails now doesn't fail the run: the
                // control plane records the PR and the review request itself when it sees `PrOpened`.
                // Each write is retried on its own, and only while the error looks transient (`Error::is_transient`): a
                // refusal (forbidden, conflict, rejected) would answer the same next time.
                let mut reported = false;
                let mut review_requested = false;
                for attempt in 0..3u64 {
                    if attempt > 0 {
                        tokio::time::sleep(Duration::from_millis(250 * attempt)).await;
                    }
                    if !reported {
                        match tracker.report(key, RunPatch::pr(pr.clone())).await {
                            Ok(()) => reported = true,
                            Err(e) => {
                                tracing::warn!(task = %key, attempt, error = %e, "couldn't record the opened PR");
                                if e.is_transient() {
                                    continue;
                                }
                                break;
                            }
                        }
                    }
                    match tracker.request_review(key, &messages::pushed_for_review_handoff(&pr.url)).await {
                        Ok(()) => {
                            review_requested = true;
                            break;
                        }
                        Err(e) => {
                            tracing::warn!(task = %key, attempt, error = %e, "couldn't request review of the opened PR");
                            if !e.is_transient() {
                                break;
                            }
                        }
                    }
                }
                if !(reported && review_requested) {
                    tracing::warn!(task = %key, "the PR is open but the tracker wouldn't take it; leaving it to the control plane");
                }
                self.attach_shots(req, tracker, &pr, pushed_over, taken.shots).await;
                Ok((RunResult::PrOpened(pr), checks))
            }
            RunOutcome::Verdict { kind, body, follow_ups, raise_grade, pr_title } => {
                let verdict = Verdict {
                    kind,
                    body,
                    reviewer: tracker.agent().to_string(),
                    model: Some(req.model.clone()),
                    raise_grade,
                    pr_title,
                };
                self.record_verdict(req, tracker, &verdict, &follow_ups).await?;
                Ok((RunResult::Reviewed(verdict), Vec::new()))
            }
            RunOutcome::NeedsInput { question } => {
                tracker.ask(key, &question).await?;
                Ok((RunResult::NeedsInput(question), Vec::new()))
            }
            RunOutcome::Failed { reason } => {
                if holds_claim(req.role) {
                    let failure = Some(messages::agent_gave_up(&reason));
                    tracker.report(key, RunPatch { failure: failure.into(), ..RunPatch::default() }).await?;
                    tracker.release(key).await?;
                }
                Ok((RunResult::Failed(reason), Vec::new()))
            }
        }
    }
}
