//! The control plane and sandbox daemons over real iroh connections on localhost: the MVP lifecycle with
//! `RemoteDaemon` in place of the in-process daemon, plus cancel, reattaching after a dropped connection and the
//! peer check.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use iroh::address_lookup::MemoryLookup;
use iroh::endpoint::Connection;
use iroh::endpoint::presets;
use iroh::protocol::{AcceptError, ProtocolHandler, Router};
use iroh::{Endpoint, RelayMode, SecretKey};
use tokio::sync::Notify;
use trailhead_control::{Factory, Host, Outcome};
use trailhead_daemon::net::DaemonProtocol;
use trailhead_factory::HostConfig;
use trailhead_factory::{
    Compute, Credential, Daemon, DaemonSecrets, Error, FactoryConfig, FromDaemon, Labels, Role, RunEvent, RunOutcome,
    RunRequest, RunResult, SandboxId, SandboxSpec, Secret, Status, TaskKey, ToDaemon, Tracker, Usd, VerdictKind,
};
use trailhead_plugins::CLAUDE_CODE;
use trailhead_testkit::fixtures::{changes, until};
use trailhead_testkit::{FakeCodeHost, FakeCompute, FakeProvider, FakeTracker, LocalDaemon, Script, ScriptedHarness};
use trailhead_wire::daemon::{Launch, RemoteDaemon};
use trailhead_wire::{ALPN, build_id, read_frame, sandbox_key, write_frame};

const CONFIG: &str = r#"
[repo]
owner = "lanesawyer"
name = "trailhead"

[checks]
fmt = "cargo fmt --check"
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

const MASTER: [u8; 32] = [7; 32];

async fn endpoint(key: SecretKey, lookup: Option<Arc<MemoryLookup>>) -> Endpoint {
    let mut builder =
        Endpoint::builder(presets::Minimal).secret_key(key).relay_mode(RelayMode::Disabled).alpns(vec![ALPN.to_vec()]);
    if let Some(lookup) = lookup {
        builder = builder.address_lookup(lookup);
    }
    builder.bind().await.unwrap()
}

async fn spawn_daemon(
    remote: &RemoteDaemon,
    local: &LocalDaemon,
    lookup: &MemoryLookup,
    sandbox: &str,
    attach_patience: Duration,
    build: String,
) -> Router {
    let program = remote.program(&SandboxId(sandbox.into()));
    let secrets: DaemonSecrets = serde_json::from_slice(&program.files[1].contents).unwrap();
    let key = trailhead_wire::parse_secret_key(&secrets.secret_key).unwrap();
    let control_plane = trailhead_wire::parse_endpoint_id(&secrets.control_plane).unwrap();
    let ep = endpoint(key, None).await;
    lookup.add_endpoint_info(ep.addr());
    let protocol = DaemonProtocol::new(local.runner(), control_plane)
        .attach_patience(attach_patience)
        .build(build)
        .secrets(build_id(&program.files[1].contents));
    Router::builder(ep).accept(ALPN, protocol).spawn()
}

struct Rig {
    tracker: FakeTracker,
    compute: FakeCompute,
    codehost: FakeCodeHost,
    harness: Arc<ScriptedHarness>,
    lookup: Arc<MemoryLookup>,
    control: Endpoint,
    remote: Arc<RemoteDaemon>,
    local: Arc<LocalDaemon>,
    routers: Vec<Router>,
}

impl Rig {
    async fn new() -> Rig {
        Rig::beating(None).await
    }

    /// A rig whose daemon heartbeats this often, if given.
    async fn beating(every: Option<Duration>) -> Rig {
        let tracker = FakeTracker::new("factory");
        let compute = FakeCompute::new();
        let codehost = FakeCodeHost::new();
        let harness = Arc::new(ScriptedHarness::new());
        let mut local = LocalDaemon::new(harness.clone(), Arc::new(codehost.clone()), tracker.clone());
        if let Some(every) = every {
            local = local.heartbeat_every(every);
        }
        let local = Arc::new(local);
        let lookup = Arc::new(MemoryLookup::new());
        let control = endpoint(SecretKey::generate(), Some(lookup.clone())).await;
        let remote = Arc::new(RemoteDaemon::new(
            control.clone(),
            MASTER,
            Arc::new(compute.clone()),
            Launch::new(b"daemon".to_vec(), &target(), CLAUDE_CODE),
        ));
        Rig { tracker, compute, codehost, harness, lookup, control, remote, local, routers: Vec::new() }
    }

    /// Stands up the daemon a sandbox would run, from the secrets the control plane would hand it.
    async fn serve(&mut self, sandbox: &str) {
        self.serve_with(sandbox, trailhead_wire::daemon::ATTACH_PATIENCE).await;
    }

    async fn serve_with(&mut self, sandbox: &str, attach_patience: Duration) {
        let router = self.daemon(sandbox, attach_patience, build_id(b"daemon")).await;
        self.routers.push(router);
    }

    /// A daemon of the given build, not yet kept by the rig.
    async fn daemon(&self, sandbox: &str, attach_patience: Duration, build: String) -> Router {
        spawn_daemon(&self.remote, &self.local, &self.lookup, sandbox, attach_patience, build).await
    }

    /// A sandbox the fake compute knows about, so the control plane can wake it before dialing.
    async fn sandbox(&self, name: &str) -> SandboxId {
        let spec = SandboxSpec { name: name.into(), labels: Labels::new(), egress: Default::default() };
        self.compute.create(&spec).await.unwrap().id
    }

    fn factory(&self) -> Factory {
        Factory::new(
            FactoryConfig::parse_table(CONFIG, "TRAIL", None).unwrap(),
            Arc::new(self.compute.clone()),
            Arc::new(self.tracker.clone()),
            Arc::new(FakeProvider::new(1)),
            self.remote.clone(),
            Host::new(&HostConfig::default()),
        )
    }
}

fn request(run: &str, key: TaskKey, credential: Credential) -> RunRequest {
    let mut request = trailhead_testkit::fixtures::run_request(key);
    request.task.title = "Slow".into();
    RunRequest { run: run.into(), branch: format!("factory/{run}"), credential, ..request }
}

#[tokio::test]
async fn lifecycle_over_iroh() {
    let mut r = Rig::new().await;
    r.serve("trailhead-w1").await;
    r.serve("trail-1-a1-r1").await;
    let key = r.tracker.add_task("TRAIL", "Add a greeting", "Acceptance: `hi()` exists.");
    r.harness.push(Role::Worker, Script::new(changes()).steps(3, 100_000));
    r.harness.push(
        Role::Reviewer,
        Script::new(RunOutcome::Verdict {
            kind: VerdictKind::Approve,
            body: "Looks right.".into(),
            follow_ups: vec![],
            raise_grade: None,
            pr_title: None,
        })
        .steps(1, 50_000),
    );

    let ran = r.factory().tick().await.unwrap();
    let Outcome::Reviewed { verdict, .. } = &ran[0].1 else { panic!("{:?}", ran[0].1) };
    assert_eq!(verdict.kind, VerdictKind::Approve);
    assert_eq!(verdict.reviewer, "factory/trail-1-a1-r1");

    let task = r.tracker.task(&key);
    assert_eq!(task.status, Status::InReview);
    // Usage streamed over the wire as events is what the control plane priced.
    assert_eq!(task.run.spend, Some(Usd::dollars(0.35)));
    let comment = &r.codehost.prs()[0].comments[0];
    assert!(
        comment.starts_with("🔍 **Review by `factory/trail-1-a1-r1`") && comment.ends_with("Looks right."),
        "{comment}"
    );

    let prepared: Vec<_> = r.local.prepared().into_iter().map(|(s, _)| s).collect();
    assert!(prepared.is_empty(), "prepare went over the wire, not through LocalDaemon::prepare");
}

#[tokio::test]
async fn cancel_reaches_the_daemon() {
    let mut r = Rig::new().await;
    r.serve("slow").await;
    let sandbox = r.sandbox("slow").await;
    let key = r.tracker.add_task("TRAIL", "Slow", "");
    r.harness.push(Role::Worker, Script::new(changes()).hang());
    let cred = r.tracker.create_sub_agent("slow", "TRAIL", Duration::from_secs(600)).await.unwrap();
    let req = request("slow", key, cred);
    let (events, _rx) = tokio::sync::mpsc::unbounded_channel();
    let remote = r.remote.clone();
    let run = tokio::spawn({
        let sandbox = sandbox.clone();
        async move { remote.run(&sandbox, req, events).await }
    });
    tokio::time::sleep(Duration::from_millis(300)).await;
    r.remote.cancel(&sandbox).await.unwrap();
    let out = tokio::time::timeout(Duration::from_secs(10), run).await.unwrap().unwrap();
    assert_eq!(out.unwrap_err(), Error::Cancelled);
    assert_eq!(r.compute.wakes("slow"), 1, "woken once, before the first dial");
}

#[tokio::test]
async fn a_run_survives_a_dropped_connection() {
    let mut r = Rig::new().await;
    r.serve("flaky").await;
    let sandbox = r.sandbox("flaky").await;
    let key = r.tracker.add_task("TRAIL", "Flaky", "");
    let gate = Arc::new(Notify::new());
    r.harness.push(Role::Worker, Script::new(changes()).steps(2, 100).wait_for(gate.clone()));
    let cred = r.tracker.create_sub_agent("flaky-a1", "TRAIL", Duration::from_secs(600)).await.unwrap();
    let (events, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let remote = r.remote.clone();
    let run = tokio::spawn({
        let sandbox = sandbox.clone();
        let req = request("flaky-a1", key.clone(), cred);
        async move { remote.run(&sandbox, req, events).await }
    });
    let mut seen = Vec::new();
    while seen.len() < 4 {
        seen.push(tokio::time::timeout(Duration::from_secs(10), rx.recv()).await.unwrap().unwrap());
    }

    // The connection drops while the agent is still working.
    r.remote.forget(&sandbox).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    gate.notify_one();

    let report = tokio::time::timeout(Duration::from_secs(20), run).await.unwrap().unwrap().unwrap();
    assert!(matches!(report.result, RunResult::PrOpened(_)), "{:?}", report.result);
    while let Ok(ev) = rx.try_recv() {
        seen.push(ev);
    }
    let steps = seen.iter().filter(|e| matches!(e, RunEvent::StepStarted { .. })).count();
    // The four the harness sent, and the daemon's two notes of its checks and its publishing.
    assert_eq!((seen.len(), steps), (6, 2), "every event exactly once: {seen:?}");
    assert_eq!(r.harness.contexts().len(), 1, "the run went on rather than starting again");
    assert_eq!(r.compute.wakes("flaky"), 2, "redialed once after the drop");
    assert_eq!(r.tracker.task(&key).status, Status::InReview);
}

/// A connection lost while the daemon waits for the lockdown, which is what cuts it on a Sprite (TRAIL-1769).
#[tokio::test]
async fn a_connection_lost_during_the_lockdown_doesnt_lose_the_run() {
    let mut r = Rig::new().await;
    r.serve("locking").await;
    let sandbox = r.sandbox("locking").await;
    let key = r.tracker.add_task("TRAIL", "Slow", "");
    let gate = Arc::new(Notify::new());
    r.local.gate_lockdown(gate.clone());
    r.harness.push(Role::Worker, Script::new(changes()));
    let cred = r.tracker.create_sub_agent("locking-a1", "TRAIL", Duration::from_secs(600)).await.unwrap();
    let (events, _rx) = tokio::sync::mpsc::unbounded_channel();
    let remote = r.remote.clone();
    let run = tokio::spawn({
        let sandbox = sandbox.clone();
        let req =
            RunRequest { blocked_hosts: vec!["registry.invalid".into()], ..request("locking-a1", key.clone(), cred) };
        async move { remote.run(&sandbox, req, events).await }
    });
    tokio::time::sleep(Duration::from_millis(300)).await;
    r.remote.forget(&sandbox).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    gate.notify_one();

    let report = tokio::time::timeout(Duration::from_secs(20), run).await.unwrap().unwrap().unwrap();
    assert!(matches!(report.result, RunResult::PrOpened(_)), "{:?}", report.result);
    assert_eq!(r.compute.wakes("locking"), 2, "redialed once after the drop");
    assert_eq!(r.harness.contexts().len(), 1, "it joined the run rather than starting another");
}

/// Hangs up on the first request without acting on it, as a daemon that dies or loses its network just then does.
#[derive(Debug)]
struct DropsFirst {
    daemon: DaemonProtocol,
    dropped: AtomicBool,
}

impl ProtocolHandler for DropsFirst {
    async fn accept(&self, conn: Connection) -> Result<(), AcceptError> {
        if self.dropped.swap(true, Ordering::SeqCst) {
            return self.daemon.accept(conn).await;
        }
        let (_send, mut recv) = conn.accept_bi().await?;
        let _ = read_frame::<ToDaemon>(&mut recv).await;
        conn.close(0u32.into(), b"gone");
        Ok(())
    }
}

#[tokio::test]
async fn a_run_request_that_never_arrived_is_sent_again() {
    let mut r = Rig::new().await;
    let sandbox = r.sandbox("deaf").await;
    let program = r.remote.program(&sandbox);
    let secrets: DaemonSecrets = serde_json::from_slice(&program.files[1].contents).unwrap();
    let ep = endpoint(trailhead_wire::parse_secret_key(&secrets.secret_key).unwrap(), None).await;
    r.lookup.add_endpoint_info(ep.addr());
    let daemon = DaemonProtocol::new(r.local.runner(), r.control.id());
    let router = Router::builder(ep).accept(ALPN, DropsFirst { daemon, dropped: AtomicBool::new(false) }).spawn();
    r.routers.push(router);

    let key = r.tracker.add_task("TRAIL", "Slow", "");
    r.harness.push(Role::Worker, Script::new(changes()));
    let cred = r.tracker.create_sub_agent("deaf-a1", "TRAIL", Duration::from_secs(600)).await.unwrap();
    let (events, _rx) = tokio::sync::mpsc::unbounded_channel();
    let run = r.remote.run(&sandbox, request("deaf-a1", key, cred), events);
    let report = tokio::time::timeout(Duration::from_secs(20), run).await.unwrap().unwrap();
    assert!(matches!(report.result, RunResult::PrOpened(_)), "{:?}", report.result);
}

#[tokio::test]
async fn a_reattach_isnt_replayed_stale_heartbeats() {
    let mut r = Rig::beating(Some(Duration::from_millis(250))).await;
    r.serve("quiet").await;
    let sandbox = r.sandbox("quiet").await;
    let key = r.tracker.add_task("TRAIL", "Quiet", "");
    let gate = Arc::new(Notify::new());
    r.harness.push(Role::Worker, Script::new(changes()).steps(1, 100).wait_for(gate.clone()));
    let cred = r.tracker.create_sub_agent("quiet-a1", "TRAIL", Duration::from_secs(600)).await.unwrap();
    let (events, mut first) = tokio::sync::mpsc::unbounded_channel();
    let run = tokio::spawn({
        let remote = r.remote.clone();
        let sandbox = sandbox.clone();
        let req = request("quiet-a1", key.clone(), cred);
        async move { remote.run(&sandbox, req, events).await }
    });
    // The agent sits quiet through several heartbeats, as if the control plane were away.
    let mut beats = 0;
    while beats < 3 {
        let ev = tokio::time::timeout(Duration::from_secs(10), first.recv()).await.unwrap().unwrap();
        beats += usize::from(matches!(ev, RunEvent::Heartbeat { .. }));
    }

    // A control plane that attaches now (as after a restart) gets the run's events but none of those heartbeats.
    let (events, mut second) = tokio::sync::mpsc::unbounded_channel();
    let attach = tokio::spawn({
        let remote = r.remote.clone();
        let sandbox = sandbox.clone();
        async move { remote.attach(&sandbox, "quiet-a1", events).await }
    });
    tokio::time::sleep(Duration::from_millis(100)).await;
    let mut replayed = Vec::new();
    while let Ok(ev) = second.try_recv() {
        replayed.push(ev);
    }
    assert!(replayed.iter().any(|e| matches!(e, RunEvent::StepStarted { .. })), "{replayed:?}");
    assert!(!replayed.iter().any(|e| matches!(e, RunEvent::Heartbeat { .. })), "stale heartbeats: {replayed:?}");

    gate.notify_one();
    tokio::time::timeout(Duration::from_secs(20), run).await.unwrap().unwrap().unwrap();
    tokio::time::timeout(Duration::from_secs(20), attach).await.unwrap().unwrap().unwrap();
}

#[tokio::test]
async fn a_run_survives_the_compute_api_failing_while_reattaching() {
    let mut r = Rig::new().await;
    r.serve("blip").await;
    let sandbox = r.sandbox("blip").await;
    let key = r.tracker.add_task("TRAIL", "Blip", "");
    let gate = Arc::new(Notify::new());
    r.harness.push(Role::Worker, Script::new(changes()).steps(2, 100).wait_for(gate.clone()));
    let cred = r.tracker.create_sub_agent("blip-a1", "TRAIL", Duration::from_secs(600)).await.unwrap();
    let (events, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let remote = r.remote.clone();
    let run = tokio::spawn({
        let sandbox = sandbox.clone();
        let req = request("blip-a1", key.clone(), cred);
        async move { remote.run(&sandbox, req, events).await }
    });
    for _ in 0..4 {
        tokio::time::timeout(Duration::from_secs(10), rx.recv()).await.unwrap().unwrap();
    }

    r.compute.fail_wakes("blip", 2);
    r.remote.forget(&sandbox).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    gate.notify_one();

    let report = tokio::time::timeout(Duration::from_secs(20), run).await.unwrap().unwrap().unwrap();
    assert!(matches!(report.result, RunResult::PrOpened(_)), "{:?}", report.result);
    assert_eq!(r.harness.contexts().len(), 1, "the run went on rather than starting again");
    assert_eq!(r.compute.wake_attempts("blip"), 4, "two failed wakes, then the first and the redial's");
    assert_eq!(r.compute.wakes("blip"), 2);
}

#[tokio::test]
async fn a_prepare_survives_a_dropped_connection() {
    let mut r = Rig::new().await;
    r.serve("cold").await;
    let sandbox = r.sandbox("cold").await;
    let gate = Arc::new(Notify::new());
    r.local.gate_prepare(gate.clone());
    let req = r.factory().config.prepare_request(Role::Worker, None);
    let remote = r.remote.clone();
    let prepare = tokio::spawn({
        let sandbox = sandbox.clone();
        async move { remote.prepare(&sandbox, req).await }
    });
    until("the prepare to start", || r.local.prepares_started() == 1).await;

    // The connection drops partway through a long build.
    r.remote.forget(&sandbox).await;
    until("the second wake", || r.compute.wakes("cold") == 2).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    gate.notify_one();

    tokio::time::timeout(Duration::from_secs(20), prepare).await.unwrap().unwrap().unwrap();
    assert_eq!(r.local.prepares_started(), 1, "the retry joined the prepare in flight");
}

#[tokio::test]
async fn an_abandoned_run_is_cancelled() {
    let mut r = Rig::new().await;
    r.serve_with("lonely", Duration::from_millis(200)).await;
    let key = r.tracker.add_task("TRAIL", "Lonely", "");
    r.harness.push(Role::Worker, Script::new(changes()).steps(1, 100).hang());
    let cred = r.tracker.create_sub_agent("lonely-a1", "TRAIL", Duration::from_secs(600)).await.unwrap();
    let daemon = sandbox_key(&MASTER, &SandboxId("lonely".into())).public();

    let conn = r.control.connect(daemon, ALPN).await.unwrap();
    let (mut send, mut recv) = conn.open_bi().await.unwrap();
    write_frame(&mut send, &ToDaemon::Run(Box::new(request("lonely-a1", key, cred)))).await.unwrap();
    let first = read_frame::<FromDaemon>(&mut recv).await.unwrap();
    assert!(matches!(first, Some(FromDaemon::Event(_))), "{first:?}");
    conn.close(0u32.into(), b"gone");
    tokio::time::sleep(Duration::from_millis(800)).await;

    // Reattaching later finds the run cancelled, with its events replayed from the start.
    let conn = r.control.connect(daemon, ALPN).await.unwrap();
    let attach = |run: &str| ToDaemon::Attach { run: run.into(), seen: 0 };
    let (mut send, mut recv) = conn.open_bi().await.unwrap();
    write_frame(&mut send, &attach("lonely-a1")).await.unwrap();
    let mut replayed = 0;
    let last = loop {
        match read_frame::<FromDaemon>(&mut recv).await.unwrap() {
            Some(FromDaemon::Event(_)) => replayed += 1,
            other => break other,
        }
    };
    assert!(matches!(last, Some(FromDaemon::Failed(Error::Cancelled))), "{last:?}");
    assert_eq!(replayed, 2);

    let (mut send, mut recv) = conn.open_bi().await.unwrap();
    write_frame(&mut send, &attach("nobody")).await.unwrap();
    let reply = read_frame::<FromDaemon>(&mut recv).await.unwrap();
    assert!(matches!(reply, Some(FromDaemon::Failed(Error::NotFound(_)))), "{reply:?}");
}

#[tokio::test]
async fn daemons_refuse_other_peers() {
    let mut r = Rig::new().await;
    r.serve("locked").await;
    let stranger = endpoint(SecretKey::generate(), Some(r.lookup.clone())).await;
    let id = sandbox_key(&MASTER, &SandboxId("locked".into())).public();
    let conn = stranger.connect(id, ALPN).await.unwrap();
    let reason = tokio::time::timeout(Duration::from_secs(10), conn.closed()).await.unwrap();
    assert!(reason.to_string().contains("unknown peer"), "{reason}");
}

#[tokio::test]
async fn subscription_token_goes_in_the_secrets_file_only() {
    let control = endpoint(SecretKey::generate(), None).await;
    let launch = Launch {
        harness_secrets: [("oauth_token".to_string(), Secret::new("sk-ant-oat-test"))].into(),
        ..Launch::new(b"daemon".to_vec(), &target(), CLAUDE_CODE)
    };
    let remote = RemoteDaemon::new(control, MASTER, Arc::new(FakeCompute::new()), launch);
    let program = remote.program(&SandboxId("s".into()));
    let secrets: DaemonSecrets = serde_json::from_slice(&program.files[1].contents).unwrap();
    assert_eq!(secrets.harness, "claude-code");
    assert_eq!(secrets.harness_secrets.get("oauth_token").map(Secret::expose), Some("sk-ant-oat-test"));
    assert_eq!(program.files[1].mode, 0o600);
    assert!(!format!("{secrets:?} {program:?}").contains("sk-ant-oat-test"), "never in debug output");
    assert!(!program.args.iter().any(|a| a.contains("sk-ant")), "never on the command line");
}

#[tokio::test]
async fn programs_share_the_daemon_binary_instead_of_copying_it() {
    let control = endpoint(SecretKey::generate(), None).await;
    let launch = Launch::new(b"daemon".to_vec(), &target(), CLAUDE_CODE);
    let binary = launch.binary.as_ptr();
    let remote = RemoteDaemon::new(control, MASTER, Arc::new(FakeCompute::new()), launch);
    let a = remote.program(&SandboxId("a".into()));
    let b = remote.program(&SandboxId("b".into()));
    assert_eq!(a.files[0].contents.as_ptr(), binary, "the program shares the launch's binary");
    assert_eq!(b.files[0].contents.as_ptr(), binary, "so does every other program");
}

#[tokio::test]
async fn daemon_log_filter_goes_on_the_command_line_when_set() {
    let control = endpoint(SecretKey::generate(), None).await;
    let remote = RemoteDaemon::new(
        control.clone(),
        MASTER,
        Arc::new(FakeCompute::new()),
        Launch::new(b"daemon".to_vec(), &target(), CLAUDE_CODE),
    );
    let program = remote.program(&SandboxId("s".into()));
    assert!(!program.args.iter().any(|a| a == "--log"));

    let launch =
        Launch { log: Some("info,iroh=debug".into()), ..Launch::new(b"daemon".to_vec(), &target(), CLAUDE_CODE) };
    let remote = RemoteDaemon::new(control, MASTER, Arc::new(FakeCompute::new()), launch);
    let args = remote.program(&SandboxId("s".into())).args;
    let at = args.iter().position(|a| a == "--log").expect("--log is set");
    assert_eq!(args[at + 1], "info,iroh=debug");
}

#[tokio::test(start_paused = true)]
async fn a_hanging_wake_gives_up_at_the_deadline() {
    let r = Rig::new().await;
    let sandbox = r.sandbox("stuck").await;
    r.compute.hang_wakes("stuck");
    let req = r.factory().config.prepare_request(Role::Worker, None);

    let started = tokio::time::Instant::now();
    let res = tokio::time::timeout(Duration::from_secs(300), r.remote.prepare(&sandbox, req)).await;
    let err = res.expect("wake is bounded by the connect deadline").unwrap_err();
    assert!(matches!(&err, Error::Other(m) if m == "waking stuck timed out"), "{err:?}");
    assert!(started.elapsed() < Duration::from_secs(120), "{:?}", started.elapsed());
}

#[tokio::test(start_paused = true)]
async fn a_permanent_wake_failure_fails_at_once() {
    let mut r = Rig::new().await;
    r.serve("refused").await;
    let sandbox = r.sandbox("refused").await;
    r.compute.reject_wakes("refused");
    let req = r.factory().config.prepare_request(Role::Worker, None);

    let started = tokio::time::Instant::now();
    let err = r.remote.prepare(&sandbox, req).await.unwrap_err();
    assert!(matches!(err, Error::Rejected(_)), "{err:?}");
    assert_eq!(r.compute.wake_attempts("refused"), 1, "not retried");
    assert!(started.elapsed() < Duration::from_secs(1), "{:?}", started.elapsed());
}

#[tokio::test]
async fn a_daemon_of_an_older_build_is_restarted_before_prepare() {
    let r = Rig::new().await;
    let sandbox = r.sandbox("restored").await;
    // The checkpoint's process: running the previous build.
    let old = Arc::new(tokio::sync::Mutex::new(Some(
        r.daemon("restored", trailhead_wire::daemon::ATTACH_PATIENCE, build_id(b"old daemon")).await,
    )));
    let starts = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let (remote, local, lookup) = (r.remote.clone(), r.local.clone(), r.lookup.clone());
    r.compute.on_start({
        let (old, starts) = (old.clone(), starts.clone());
        move |_| {
            let (old, starts) = (old.clone(), starts.clone());
            let (remote, local, lookup) = (remote.clone(), local.clone(), lookup.clone());
            async move {
                // The first start finds the old process still running; the restart replaces it.
                let nth = starts.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                if nth == 1 {
                    let router = old.lock().await.take().unwrap();
                    router.shutdown().await.unwrap();
                    let new = spawn_daemon(
                        &remote,
                        &local,
                        &lookup,
                        "restored",
                        trailhead_wire::daemon::ATTACH_PATIENCE,
                        build_id(b"daemon"),
                    )
                    .await;
                    *old.lock().await = Some(new);
                }
            }
        }
    });
    let req = r.factory().config.prepare_request(Role::Worker, None);
    r.remote.prepare(&sandbox, req).await.unwrap();
    assert_eq!(starts.load(std::sync::atomic::Ordering::SeqCst), 2, "started, found it stale, started again");
    assert_eq!(r.local.prepares_started(), 1);
}

#[tokio::test]
async fn a_restored_sandbox_whose_daemon_is_current_is_not_started_again() {
    let mut r = Rig::new().await;
    let sandbox = r.sandbox("warm").await;
    // The restored container's own supervisor started the current build.
    let current = r.daemon("warm", trailhead_wire::daemon::ATTACH_PATIENCE, build_id(b"daemon")).await;
    r.routers.push(current);
    r.remote.restored(&sandbox).await;
    let req = r.factory().config.prepare_request(Role::Worker, None);
    r.remote.prepare(&sandbox, req).await.unwrap();
    assert!(r.compute.programs("warm").is_empty(), "no start: the daemon was already there");
    assert_eq!(r.local.prepares_started(), 1);
}

#[tokio::test]
async fn a_restored_sandbox_whose_daemon_has_other_secrets_is_started_again() {
    let mut r = Rig::new().await;
    let sandbox = r.sandbox("warm").await;
    // The current build, but started with the secrets of an earlier factory run.
    let program = r.remote.program(&sandbox);
    let secrets: DaemonSecrets = serde_json::from_slice(&program.files[1].contents).unwrap();
    let ep = endpoint(trailhead_wire::parse_secret_key(&secrets.secret_key).unwrap(), None).await;
    r.lookup.add_endpoint_info(ep.addr());
    let control_plane = trailhead_wire::parse_endpoint_id(&secrets.control_plane).unwrap();
    let protocol = DaemonProtocol::new(r.local.runner(), control_plane)
        .build(build_id(b"daemon"))
        .secrets(build_id(b"old secrets"));
    r.routers.push(Router::builder(ep).accept(ALPN, protocol).spawn());
    r.remote.restored(&sandbox).await;
    let req = r.factory().config.prepare_request(Role::Worker, None);
    r.remote.prepare(&sandbox, req).await.unwrap();
    assert_eq!(r.compute.programs("warm").len(), 1, "started again, with the current secrets");
}

#[tokio::test]
async fn a_daemon_that_stays_stale_fails_the_prepare_loudly() {
    let mut r = Rig::new().await;
    let sandbox = r.sandbox("stuck-old").await;
    let old = r.daemon("stuck-old", trailhead_wire::daemon::ATTACH_PATIENCE, build_id(b"old daemon")).await;
    r.routers.push(old);
    let req = r.factory().config.prepare_request(Role::Worker, None);
    let err = r.remote.prepare(&sandbox, req).await.unwrap_err();
    assert!(err.to_string().contains("not the current build"), "{err}");
    assert_eq!(r.compute.programs("stuck-old").len(), 1, "the daemon was started again, replacing the program");
    assert_eq!(r.local.prepares_started(), 0, "never prepared by a stale daemon");
}

/// A compute-neutral target: these tests don't depend on any real compute's paths.
fn target() -> trailhead_factory::Target {
    trailhead_factory::Target {
        dir: "/sandbox/.trailhead".into(),
        workdir: "/sandbox/work".into(),
        gateway_list: "http://gateway.test/v1/gateway/list".into(),
        model_endpoint: None,
        hold_socket: None,
        ..Default::default()
    }
}

#[tokio::test]
async fn the_target_decides_the_launch_dir_gateway_list_and_hold_socket() {
    let control = endpoint(SecretKey::generate(), None).await;
    let mut t = target();
    t.hold_socket = Some("/run/hold.sock".into());
    let remote = RemoteDaemon::new(
        control,
        MASTER,
        Arc::new(FakeCompute::new()),
        Launch::new(b"daemon".to_vec(), &t, CLAUDE_CODE),
    );
    let program = remote.program(&SandboxId("s".into()));
    assert_eq!(program.cmd, "/sandbox/.trailhead/trailhead-daemon");
    let secrets: DaemonSecrets = serde_json::from_slice(&program.files[1].contents).unwrap();
    assert_eq!(secrets.gateway_list, t.gateway_list);
    let at = program.args.iter().position(|a| a == "--hold-socket").expect("--hold-socket is set");
    assert_eq!(program.args[at + 1], "/run/hold.sock");
    assert!(program.args.windows(2).any(|w| w == ["--workdir", "/sandbox/work"]));
    let remote = RemoteDaemon::new(
        endpoint(SecretKey::generate(), None).await,
        MASTER,
        Arc::new(FakeCompute::new()),
        Launch::new(b"d".to_vec(), &target(), CLAUDE_CODE),
    );
    assert!(!remote.program(&SandboxId("s".into())).args.iter().any(|a| a == "--hold-socket"));
}
