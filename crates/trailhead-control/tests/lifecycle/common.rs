//! Fixtures shared by the lifecycle tests.

use std::sync::Arc;

use trailhead_control::{Factory, Host};
use trailhead_factory::HostConfig;
use trailhead_factory::{
    Commit, Compute, FactoryConfig, FileChange, Role, RunOutcome, SandboxSpec, TaskKey, Tracker, Usd, VerdictKind,
    conventional_title, label, run_name,
};
pub use trailhead_factory::{Grade, Priority};
pub use trailhead_testkit::fixtures::until;
use trailhead_testkit::{FakeCodeHost, FakeCompute, FakeProvider, FakeTracker, LocalDaemon, Script, ScriptedHarness};

pub fn gr(n: u8) -> Grade {
    Grade::new(n).unwrap()
}

pub const CONFIG: &str = r#"
[repo]
owner = "lanesawyer"
name = "trailhead"

[checks]
fmt = "cargo fmt --check"
lint = "cargo clippy -- -D warnings"
test = "cargo test"

[profiles.worker]
role = "worker"
adapter = "claude-code"
provider = "anthropic"
model = "sonnet"
budget = { usd = 5, minutes = 60, steps = 40 }

[profiles.reviewer]
role = "reviewer"
adapter = "claude-code"
provider = "anthropic"
model = "opus"
budget = { usd = 2, minutes = 20, steps = 20 }
"#;

pub struct Rig {
    pub factory: Factory,
    pub tracker: FakeTracker,
    pub compute: FakeCompute,
    pub codehost: FakeCodeHost,
    pub harness: Arc<ScriptedHarness>,
    pub daemon: Arc<LocalDaemon>,
}

pub fn rig() -> Rig {
    rig_with(CONFIG)
}

/// One micro-dollar per token, so 1,000,000 tokens is $1.
pub fn rig_with(config: &str) -> Rig {
    rig_on(config, Host::new(&HostConfig::default()))
}

/// [`rig_with`] on `host`, for the host-wide settings in the user config.
pub fn rig_on(config: &str, host: Arc<Host>) -> Rig {
    rig_built(config, host, |harness, codehost, tracker| {
        let heads = codehost.clone();
        LocalDaemon::new(harness, Arc::new(codehost), tracker).with_heads(move |repo, branch| heads.head(repo, branch))
    })
}

/// [`rig_with`] with the daemon's harness picked by the worker profile's `adapter` from the testkit's registry, as
/// the real daemon picks its own, instead of handed over.
pub fn rig_selecting(config: &str) -> Rig {
    let adapter = load_selecting(config).unwrap();
    rig_built(config, Host::new(&HostConfig::default()), move |harness, codehost, tracker| {
        let heads = codehost.clone();
        LocalDaemon::from_registry(&trailhead_testkit::harnesses(harness), &adapter, Arc::new(codehost), tracker)
            .unwrap()
            .with_heads(move |repo, branch| heads.head(repo, branch))
    })
}

/// The load-time check the server runs on each repo's config (`check_plugins` against its registries), here against
/// the testkit's harnesses and the one provider the rig's `FakeProvider` stands in for. Returns the worker's adapter.
pub fn load_selecting(config: &str) -> trailhead_factory::Result<String> {
    let parsed = FactoryConfig::parse_table(config, "TRAIL", None)?;
    let harnesses = trailhead_testkit::harnesses(Arc::new(ScriptedHarness::new()));
    parsed.check_plugins(&harnesses.names(), &["anthropic"])?;
    Ok(parsed.plugins().expect("a worker profile").0.to_string())
}

fn rig_built(
    config: &str,
    host: Arc<Host>,
    daemon: impl FnOnce(Arc<ScriptedHarness>, FakeCodeHost, FakeTracker) -> LocalDaemon,
) -> Rig {
    let tracker = FakeTracker::new("factory");
    // As on a factory project: a person has made the control plane's identity the project's reviewer.
    tracker.set_delegated("factory", true);
    let compute = FakeCompute::new();
    let codehost = FakeCodeHost::new();
    let harness = Arc::new(ScriptedHarness::new());
    let daemon = Arc::new(daemon(harness.clone(), codehost.clone(), tracker.clone()));
    let factory = Factory::new(
        FactoryConfig::parse_table(config, "TRAIL", None).unwrap(),
        Arc::new(compute.clone()),
        Arc::new(tracker.clone()),
        Arc::new(FakeProvider::new(1)),
        daemon.clone(),
        host,
    );
    Rig { factory, tracker, compute, codehost, harness, daemon }
}

/// A control-plane restart: a new `Factory` over the rig's tracker, compute and daemon, with nothing held in memory.
pub fn restart(r: &mut Rig, config: &str) {
    r.factory = Factory::new(
        FactoryConfig::parse_table(config, "TRAIL", None).unwrap(),
        Arc::new(r.compute.clone()),
        Arc::new(r.tracker.clone()),
        Arc::new(FakeProvider::new(1)),
        r.daemon.clone(),
        Host::new(&HostConfig::default()),
    );
}

pub fn changes() -> RunOutcome {
    RunOutcome::Changes {
        commits: vec![Commit {
            message: conventional_title(Some("feat(core): greet"), &TaskKey("TRAIL-1".into()), "").0,
            changes: vec![FileChange::new("src/greet.rs", Some(b"pub fn hi() {}".to_vec()))],
            merges: vec![],
        }],
        summary: "Adds a greeting.".into(),
    }
}

pub fn approve() -> RunOutcome {
    RunOutcome::Verdict {
        kind: VerdictKind::Approve,
        body: "Looks right; tests cover it.".into(),
        follow_ups: vec![],
        raise_grade: None,
        pr_title: None,
    }
}

/// A worker run the last control plane left going: its task in progress under the run's sub-agent, on a busy pooled
/// sandbox, with `before` already spent by earlier runs and the run started `ago` back.
pub async fn going(r: &Rig, before: Usd, ago: i64) -> TaskKey {
    going_on(r, before, ago, "trailhead-w1").await
}

/// [`going`] on the sandbox named `host`.
pub async fn going_on(r: &Rig, before: Usd, ago: i64, host: &str) -> TaskKey {
    let key = r.tracker.add_task("TRAIL", "Going", "");
    let name = run_name(&key, 1);
    let tracker: Arc<dyn Tracker> = Arc::new(r.tracker.clone());
    tracker.create_sub_agent(&name, "TRAIL", std::time::Duration::from_secs(3600)).await.unwrap();
    let sub = tracker.sub_agent(&name);
    sub.claim(&key).await.unwrap();
    let started = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64 - ago;
    let report = trailhead_factory::RunPatch {
        host: trailhead_factory::Patch::Set(host.into()),
        started: trailhead_factory::Patch::Set(started),
        spend: trailhead_factory::Patch::Set(before),
        ..update(1, &name)
    };
    sub.report(&key, report).await.unwrap();
    let labels = trailhead_factory::Labels::from([
        (label::FACTORY.into(), "trailhead".into()),
        (label::REPO.into(), "lanesawyer/trailhead".into()),
        (label::POOL.into(), "worker".into()),
        (label::STATE.into(), label::BUSY.into()),
        (label::TASK.into(), key.0.clone()),
        (label::ROLE.into(), "worker".into()),
    ]);
    r.compute.create(&SandboxSpec { name: host.into(), labels, egress: Default::default() }).await.unwrap();
    key
}

pub fn spent(tokens: u64) -> trailhead_factory::RunEvent {
    let usage = trailhead_factory::Usage { input_tokens: tokens, ..Default::default() };
    trailhead_factory::RunEvent::Usage { model: trailhead_factory::ModelId("sonnet".into()), usage }
}

/// Sandboxes that aren't idle in the pool: busy, parked, or not pooled at all.
pub fn busy(compute: &FakeCompute) -> Vec<String> {
    compute
        .sandboxes()
        .into_iter()
        .filter(|s| s.labels.get(label::STATE).map(String::as_str) != Some(label::IDLE))
        .map(|s| s.name)
        .collect()
}

pub fn update(attempt: u32, sandbox: &str) -> trailhead_factory::RunPatch {
    use trailhead_factory::Patch::Set;
    trailhead_factory::RunPatch { attempt: Set(attempt), sandbox: Set(sandbox.into()), ..Default::default() }
}

pub async fn live(compute: &FakeCompute, name: &str, task: &TaskKey, role: &str) {
    let labels = trailhead_factory::Labels::from([
        (label::FACTORY.into(), "trailhead".into()),
        (label::REPO.into(), "lanesawyer/trailhead".into()),
        (label::TASK.into(), task.0.clone()),
        (label::ROLE.into(), role.into()),
    ]);
    compute.create(&SandboxSpec { name: name.into(), labels, egress: Default::default() }).await.unwrap();
}

/// The config with a stall timeout past the wall clock, for tests of the wall clock.
pub fn no_stall() -> String {
    CONFIG.replacen(
        "budget = { usd = 5",
        "stall_timeout = 600
budget = { usd = 5",
        1,
    )
}

pub fn request_changes(body: &str) -> RunOutcome {
    RunOutcome::Verdict {
        kind: VerdictKind::RequestChanges,
        body: body.into(),
        follow_ups: vec![],
        raise_grade: None,
        pr_title: None,
    }
}

/// A rig whose factory works only the subtasks of TRAIL-1 and reads PRs through the code host, which grading needs.
pub fn queued_rig() -> (Rig, TaskKey) {
    queued_rig_with("")
}

pub fn queued_rig_with(extra: &str) -> (Rig, TaskKey) {
    queued_rig_rounds(extra, None)
}

/// Like `queued_rig_with`, with the repo's `max_review_rounds` set.
pub fn queued_rig_rounds(extra: &str, rounds: Option<u32>) -> (Rig, TaskKey) {
    let limit = rounds.map(|n| format!("\nmax_review_rounds = {n}")).unwrap_or_default();
    let config = CONFIG.replace("name = \"trailhead\"", &format!("name = \"trailhead\"\nqueue = \"TRAIL-1\"{limit}"));
    let mut r = rig_with(&format!("{config}\n{extra}"));
    let queue = r.tracker.add_task("TRAIL", "Factory queue", "");
    let codehost = Arc::new(r.codehost.clone());
    r.factory = r.factory.with_codehost(codehost);
    (r, queue)
}

pub fn changes_to(path: &str) -> RunOutcome {
    RunOutcome::Changes {
        commits: vec![Commit {
            message: "docs(docs): note it [TRAIL-2]".into(),
            changes: vec![FileChange::new(path, Some(b"x".to_vec()))],
            merges: vec![],
        }],
        summary: "Done.".into(),
    }
}

pub fn notes(r: &Rig, key: &TaskKey) -> Vec<String> {
    r.tracker.comments(key).into_iter().filter(|c| c.kind == "note").map(|c| c.body).collect()
}

/// A graded task worked up to an approved review, with CI still pending.
pub async fn reviewed(r: &Rig, queue: &TaskKey, grade: u8, path: &str) -> (TaskKey, trailhead_factory::PrRef) {
    let key = r.tracker.add_subtask(queue, "Do it", "");
    r.tracker.set_grade(&key, grade);
    r.harness.push(Role::Worker, Script::new(changes_to(path)));
    r.harness.push(Role::Reviewer, Script::new(approve()));
    r.factory.tick().await.unwrap();
    let pr = r.tracker.task(&key).run.pr.expect("a PR");
    (key, pr)
}

/// What the PR's comments after the first say, without the History the merger's status comment ends with.
pub fn said(r: &Rig) -> Vec<String> {
    r.codehost.prs()[0]
        .comments
        .iter()
        .skip(1)
        .map(|c| c.split("\n\nHistory:\n").next().unwrap_or(c).to_string())
        .collect()
}

/// An open PR in the factory's repo that no run of its made.
pub async fn someone_elses_pr(r: &Rig) -> trailhead_factory::PrRef {
    use trailhead_factory::CodeHost;
    let repo = trailhead_factory::Repo { owner: "o".into(), name: "r".into() };
    let commit = trailhead_factory::Commit {
        message: "x".into(),
        changes: vec![trailhead_factory::FileChange::new("a", Some(b"a".to_vec()))],
        merges: vec![],
    };
    r.codehost.publish(&repo, "base", "lane/theirs", &[commit]).await.unwrap();
    let new = trailhead_factory::NewPr {
        branch: "lane/theirs".into(),
        base: "main".into(),
        title: "t".into(),
        body: "b".into(),
    };
    r.codehost.open_pr(&repo, new).await.unwrap()
}
