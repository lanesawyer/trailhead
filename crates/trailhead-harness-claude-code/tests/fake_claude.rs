//! `ClaudeCode` against a stand-in `claude` script that speaks `stream-json` and edits the checkout.

use std::path::{Path, PathBuf};
use std::process::Command;

use tokio::sync::mpsc;
use trailhead_factory::{
    Answered, CheckResult, Endpoint, Feedback, FollowUp, Grade, Harness, ModelId, PlanContext, PlanFiles, PlanTask,
    Planning, ProposedGrade, Role, RunContext, RunEvent, RunOutcome, ShotFiles, Status, TaskKey, TaskSpec, VerdictKind,
};
use trailhead_harness_claude_code::{ClaudeCode, PLACEHOLDER_KEY, prompt};

/// Writes its arguments and environment to `$FAKE_LOG`, then plays the scenario in `$FAKE_SCENARIO`.
const FAKE: &str = r#"#!/bin/sh
{ printf '%s\n' "$@"; cat; echo "TURN=$TRAILHEAD_PLAN_TURN"; echo "BASE=$ANTHROPIC_BASE_URL"; echo "KEY=$ANTHROPIC_API_KEY"; echo "OAUTH=$CLAUDE_CODE_OAUTH_TOKEN"; echo "FACTORY_TASK=$TRAILHEAD_FACTORY_TASK"; } > "$FAKE_LOG"
asst() { echo "{\"type\":\"assistant\",\"message\":{\"id\":\"$1\",\"model\":\"claude-sonnet-x\",\"content\":[$2],\"usage\":{\"input_tokens\":100,\"output_tokens\":20,\"cache_read_input_tokens\":5,\"cache_creation_input_tokens\":1}}}"; }
echo '{"type":"system","subtype":"init","session_id":"s1"}'
case "$FAKE_SCENARIO" in
worker)
  echo '{"type":"rate_limit_event","rate_limit_info":{"status":"allowed","rateLimitType":"five_hour","resetsAt":1793182800,"unifiedWindows":{"five_hour":{"utilization":0.22,"resetsAt":1793182800},"seven_day":{"utilization":0.05,"resetsAt":1793372400}}}}'
  asst m1 '{"type":"text","text":"Looking."}'
  asst m1 '{"type":"tool_use","id":"t1","name":"Bash","input":{"command":"ls"}}'
  echo '{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"t1","content":"README.md"}]}}'
  mkdir -p src && echo 'pub fn hi() {}' > src/greet.rs
  echo 'v2' > README.md
  rm old.txt
  asst m2 '{"type":"tool_use","id":"t2","name":"Edit","input":{}}'
  echo '{"type":"result","subtype":"success","is_error":false,"result":"done","structured_output":{"outcome":"done","summary":"Adds hi().","title":"feat(core): add a greeting"},"modelUsage":{"claude-sonnet-x[1m]":{"inputTokens":200,"outputTokens":900,"cacheReadInputTokens":10,"cacheCreationInputTokens":2},"claude-haiku-x-20261001":{"inputTokens":7,"outputTokens":3}}}'
  ;;
review)
  asst r1 '{"type":"text","text":"Reviewing."}'
  echo '{"type":"result","subtype":"success","is_error":false,"result":"{\"outcome\":\"request_changes\",\"summary\":\"Missing a test for hi().\"}"}'
  ;;
approve)
  asst a1 '{"type":"text","text":"Reviewing."}'
  echo '{"type":"result","subtype":"success","is_error":false,"result":"","structured_output":{"outcome":"approve","summary":"Fine.","title":"fix(core): add a greeting","follow_ups":[{"title":"Cover the edge","description":"No test for empty input.","priority":2},{"title":"  "},{"title":"Rename it","priority":0},{"title":"Split it","priority":5}]}}'
  ;;
question)
  asst q1 '{"type":"text","text":"Hmm."}'
  echo '{"type":"result","subtype":"success","is_error":false,"result":"","structured_output":{"outcome":"needs_input","summary":"Ambiguous.","question":"Which greeting?"}}'
  ;;
nothing)
  asst n1 '{"type":"text","text":"Done."}'
  echo '{"type":"result","subtype":"success","is_error":false,"result":"","structured_output":{"outcome":"done","summary":"Nothing to do."}}'
  ;;
already)
  asst a1 '{"type":"text","text":"Already there."}'
  echo '{"type":"result","subtype":"success","is_error":false,"result":"","structured_output":{"outcome":"already_done","summary":"abc123 src/lib.rs:10"}}'
  ;;
badtitle)
  asst b1 '{"type":"text","text":"Done."}'
  echo 'v3' > README.md
  echo '{"type":"result","subtype":"success","is_error":false,"result":"","structured_output":{"outcome":"done","summary":"x","title":"TRAIL-1: Add a greeting"}}'
  ;;
rework)
  asst w1 '{"type":"text","text":"Fixed."}'
  echo 'v4' > README.md
  echo '{"type":"result","subtype":"success","is_error":false,"result":"","structured_output":{"outcome":"done","summary":"x","title":"fix(cli): use a doc comment"}}'
  ;;
loop)
  for i in 1 2 3 4 5 6; do asst "l$i" '{"type":"tool_use","id":"x","name":"Bash","input":{}}'; done
  sleep 30
  ;;
error)
  echo '{"type":"result","subtype":"error_during_execution","is_error":true,"result":"API Error: 403 forbidden"}'
  ;;
plan)
  case " $* " in
  *" --resume kept "*)
    if [ -n "$FAKE_GONE" ]; then echo "No conversation found with session ID: kept" >&2; exit 1; fi
    asst p2 '{"type":"text","text":"Again."}'
    printf '%s' '{"message":"Resumed.","ready":true}' > "$TRAILHEAD_PLAN_TURN"
    ;;
  *)
    asst p1 '{"type":"text","text":"Planning."}'
    printf '%s' '{"message":"Which colours?","tasks":[{"id":"a","title":"A","grade":2,"why":"one app"}]}' > "$TRAILHEAD_PLAN_TURN"
    ;;
  esac
  echo '{"type":"result","subtype":"success","is_error":false,"result":"turn written"}'
  ;;
noturn)
  asst p3 '{"type":"text","text":"Forgot."}'
  echo '{"type":"result","subtype":"success","is_error":false,"result":"done"}'
  ;;
flaky)
  case " $* " in
  *" --resume s1 "*)
    asst f2 '{"type":"text","text":"Picking up again."}'
    echo '{"type":"result","subtype":"success","is_error":false,"result":"","structured_output":{"outcome":"needs_input","summary":"x","question":"Resumed?"}}'
    ;;
  *)
    asst f1 '{"type":"text","text":"Working."}'
    echo '{"type":"assistant","message":{"id":"e1","model":"<synthetic>","content":[{"type":"text","text":"API Error"}],"usage":{"input_tokens":0,"output_tokens":0}}}'
    echo '{"type":"result","subtype":"success","is_error":true,"result":"API Error: Connection dropped (ECONNRESET)"}'
    ;;
  esac
  ;;
esac
"#;

struct Rig {
    _tmp: tempfile::TempDir,
    repo: PathBuf,
    log: PathBuf,
    bin: PathBuf,
    harness: ClaudeCode,
}

impl Rig {
    fn harness_binary(&self) -> PathBuf {
        self.bin.clone()
    }
}

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git").args(args).current_dir(dir).output().unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
}

fn rig() -> Rig {
    let tmp = tempfile::tempdir().unwrap();
    let bin = tmp.path().join("bin");
    std::fs::create_dir(&bin).unwrap();
    let fake = bin.join("claude");
    std::fs::write(&fake, FAKE).unwrap();
    std::fs::set_permissions(&fake, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();

    let repo = tmp.path().join("repo");
    std::fs::create_dir(&repo).unwrap();
    git(&repo, &["init", "--quiet"]);
    git(&repo, &["config", "user.email", "t@example.com"]);
    git(&repo, &["config", "user.name", "t"]);
    std::fs::write(repo.join("README.md"), "v1\n").unwrap();
    std::fs::write(repo.join("old.txt"), "bye\n").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "--quiet", "-m", "init"]);

    let log = tmp.path().join("log");
    Rig { _tmp: tmp, repo, log, bin: fake.clone(), harness: ClaudeCode::new(fake) }
}

fn ctx(r: &Rig, role: Role, max_steps: u32) -> RunContext {
    RunContext {
        role,
        task: TaskSpec {
            key: TaskKey("TRAIL-1".into()),
            title: "Add a greeting".into(),
            description: "hi()".into(),
            previous_failure: None,
            context: Default::default(),
            path: None,
        },
        workdir: r.repo.clone(),
        model: ModelId("claude-sonnet-x".into()),
        endpoint: Endpoint { base_url: "https://api.sprites.dev/v1/gateway/anthropic/c1".into() },
        max_steps,
        diff: (role == Role::Reviewer).then(|| "+pub fn hi() {}".into()),
        checks: Vec::new(),
        title: None,
        base_branch: (role == Role::Reviewer).then(|| "main".into()),
        env: Default::default(),
        shots: Vec::new(),
        plan: None,
    }
}

async fn play(r: &Rig, scenario: &str, ctx: RunContext) -> (RunOutcome, Vec<RunEvent>) {
    // SAFETY: the scenarios run one at a time in a single test, so nothing reads these concurrently.
    unsafe {
        std::env::set_var("FAKE_SCENARIO", scenario);
        std::env::set_var("FAKE_LOG", &r.log);
    }
    let (tx, mut rx) = mpsc::unbounded_channel();
    let out = r.harness.run(ctx, tx).await.unwrap();
    let mut events = Vec::new();
    while let Ok(ev) = rx.try_recv() {
        events.push(ev);
    }
    (out, events)
}

// The scenarios share process-wide environment variables, so they run in one test, in sequence.
#[tokio::test]
async fn claude_code_sessions() {
    worker_changes_are_collected().await;
    reviewer_verdict_from_result_text().await;
    oversized_prompts_go_on_stdin().await;
    reviewers_get_a_capped_diff().await;
    approving_review_carries_follow_ups().await;
    questions_park_the_task().await;
    no_changes_is_a_failure().await;
    already_done_parks_with_the_evidence().await;
    invalid_titles_fall_back().await;
    rework_commits_are_conventional().await;
    step_limit_kills_the_agent().await;
    cli_errors_fail_the_run().await;
    resume_carries_feedback().await;
    subscription_mode_uses_only_the_oauth_token().await;
    dropped_api_calls_resume_the_session().await;
    planner_turns_keep_their_session().await;
    a_planner_without_a_turn_file_fails().await;
}

fn planner_ctx(r: &Rig) -> RunContext {
    let plan = vec![PlanTask {
        key: TaskKey("TRAIL-2".into()),
        title: "Store the lists".into(),
        description: "Done when lists survive a restart.".into(),
        status: Status::Open,
        grade: None,
        proposed: Some(ProposedGrade { grade: Grade::new(3).unwrap(), why: "stored data".into() }),
        blocked_by: vec![TaskKey("TRAIL-3".into())],
    }];
    let files = PlanFiles::in_dir(&r.repo.with_file_name("repo.plan").join("TRAIL-1"));
    let mut ctx = ctx(r, Role::Planner, 10);
    ctx.task.context.answers.push(Answered {
        question: "Which colours?".into(),
        answer: "Blue.".into(),
        by: "lane".into(),
        date: "2026-11-21".into(),
    });
    ctx.plan = Some(PlanContext { planning: Planning { ask: "A todo app.".into(), plan }, files });
    ctx
}

async fn planner_turns_keep_their_session() {
    let r = rig();
    let ctx = planner_ctx(&r);
    let files = ctx.plan.clone().unwrap().files;

    let (out, _) = play(&r, "plan", ctx.clone()).await;
    let RunOutcome::PlanTurn(turn) = out else { panic!("{out:?}") };
    assert_eq!(turn.message, "Which colours?");
    assert_eq!(turn.tasks.unwrap()[0].why, "one app");
    let kept = std::fs::read_to_string(&files.session).unwrap();
    assert_eq!(kept.lines().next(), Some("s1"), "the session is kept for the next turn");
    assert!(kept.contains("claude-sonnet-x"), "with what it has used so far: {kept}");
    let log = std::fs::read_to_string(&r.log).unwrap();
    assert!(!log.contains("--resume") && !log.contains("--json-schema"), "{log}");
    assert!(log.contains(&format!("TURN={}", files.turn.display())), "the turn's path is in the environment");
    for part in ["You are planning, not building", "The ask:\nA todo app.", "Blue.", "TRAIL-2: Store the lists"] {
        assert!(log.contains(part), "the first turn's prompt has `{part}`: {log}");
    }
    assert!(log.contains("proposed grade 3 (stored data), blocked by TRAIL-3"), "{log}");
    assert!(log.contains("A person may have changed it by hand"), "{log}");

    std::fs::write(&files.session, "kept\n").unwrap();
    let (out, _) = play(&r, "plan", ctx.clone()).await;
    assert!(matches!(&out, RunOutcome::PlanTurn(t) if t.message == "Resumed." && t.ready), "{out:?}");
    let log = std::fs::read_to_string(&r.log).unwrap();
    assert!(log.contains("--resume\nkept\n"), "the kept session is resumed: {log}");
    assert!(log.contains("The person replied to your last message:\nBlue."), "{log}");
    assert!(!log.contains("You are planning"), "a resumed session isn't told the rules again: {log}");
    assert!(log.contains("TRAIL-2: Store the lists"), "it is told the plan as it stands: {log}");

    std::fs::write(&files.session, "kept").unwrap();
    // SAFETY: the scenarios run one at a time in a single test.
    unsafe { std::env::set_var("FAKE_GONE", "1") };
    let (out, _) = play(&r, "plan", ctx).await;
    // SAFETY: as when it was set.
    unsafe { std::env::remove_var("FAKE_GONE") };
    assert!(matches!(&out, RunOutcome::PlanTurn(t) if t.message == "Which colours?"), "a new session: {out:?}");
    let log = std::fs::read_to_string(&r.log).unwrap();
    assert!(!log.contains("--resume") && log.contains("You are planning"), "with the whole prompt: {log}");
    let kept = std::fs::read_to_string(&files.session).unwrap();
    assert_eq!(kept.lines().next(), Some("s1"), "and the new session is kept");
}

async fn a_planner_without_a_turn_file_fails() {
    let r = rig();
    let ctx = planner_ctx(&r);
    let turn = ctx.plan.clone().unwrap().files.turn;
    std::fs::create_dir_all(turn.parent().unwrap()).unwrap();
    std::fs::write(&turn, r#"{"message": "from the last turn"}"#).unwrap();
    let (out, _) = play(&r, "noturn", ctx).await;
    let RunOutcome::Failed { reason } = out else { panic!("{out:?}") };
    assert!(reason.contains("without a readable turn file"), "a turn file left from before doesn't count: {reason}");
}

async fn worker_changes_are_collected() {
    let r = rig();
    let (out, events) = play(&r, "worker", ctx(&r, Role::Worker, 10)).await;

    let RunOutcome::Changes { commits, summary } = out else { panic!("{out:?}") };
    assert_eq!(summary, "Adds hi().");
    assert_eq!(commits.len(), 1);
    assert_eq!(commits[0].message, "feat(core): add a greeting [TRAIL-1]");
    let mut changes: Vec<_> =
        commits[0].changes.iter().map(|c| (c.path.as_str(), c.contents.as_deref().map(|b| b.to_vec()))).collect();
    changes.sort();
    assert_eq!(
        changes,
        [
            ("README.md", Some(b"v2\n".to_vec())),
            ("old.txt", None),
            ("src/greet.rs", Some(b"pub fn hi() {}\n".to_vec())),
        ]
    );

    let steps = events.iter().filter(|e| matches!(e, RunEvent::StepStarted { .. })).count();
    assert_eq!(steps, 2, "two model responses, though m1 arrived as two messages");
    let quota: Vec<_> = events.iter().filter(|e| matches!(e, RunEvent::Quota { .. })).cloned().collect();
    assert_eq!(
        quota,
        [
            RunEvent::Quota { window: "five_hour".into(), used_percent: 22, resets_at: 1793182800 },
            RunEvent::Quota { window: "seven_day".into(), used_percent: 5, resets_at: 1793372400 },
        ],
        "both windows from Claude Code's rate_limit_event"
    );
    let used = |name: &str| {
        let of = events.iter().filter_map(|e| match e {
            RunEvent::Usage { usage, model } if model.0 == name => Some((usage.input_tokens, usage.output_tokens)),
            _ => None,
        });
        of.fold((0, 0), |sum, u| (sum.0 + u.0, sum.1 + u.1))
    };
    assert_eq!(used("claude-sonnet-x"), (200, 900), "once per response, and the output its messages left out");
    assert_eq!(used("claude-haiku-x"), (7, 3), "and a model no message named");
    let tools: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            RunEvent::ToolCall { name, .. } => Some(name.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(tools, ["Bash", "Edit"]);
    let first = events.iter().find_map(|e| match e {
        RunEvent::ToolCall { detail, .. } => Some(detail.clone()),
        _ => None,
    });
    assert_eq!(first, Some(Some("ls".to_string())), "the Bash call's command is its detail");

    let log = std::fs::read_to_string(&r.log).unwrap();
    assert!(log.contains("BASE=https://api.sprites.dev/v1/gateway/anthropic/c1"), "{log}");
    assert!(log.contains(&format!("KEY={PLACEHOLDER_KEY}")), "{log}");
    assert!(log.contains("--json-schema") && log.contains("claude-sonnet-x"), "{log}");
    // A factory worker leaves tracking to the factory: no repo MCP servers, and it knows which task it's on.
    assert!(log.contains("--strict-mcp-config"), "{log}");
    assert!(log.lines().any(|l| l.starts_with("FACTORY_TASK=") && l.len() > "FACTORY_TASK=".len()), "{log}");
    assert!(log.contains("skip AGENTS.md's"), "the prompt says the factory tracks the task: {log}");
}

async fn reviewer_verdict_from_result_text() {
    let r = rig();
    let mut c = ctx(&r, Role::Reviewer, 10);
    c.checks = vec![
        CheckResult { name: "test".into(), passed: true, output: String::new(), skipped: false },
        CheckResult { name: "lint".into(), passed: false, output: "warning: unused import".into(), skipped: false },
    ];
    let (out, _) = play(&r, "review", c).await;
    assert_eq!(
        out,
        RunOutcome::Verdict {
            kind: VerdictKind::RequestChanges,
            body: "Missing a test for hi().".into(),
            follow_ups: vec![],
            raise_grade: None,
            pr_title: None,
        }
    );
    let log = std::fs::read_to_string(&r.log).unwrap();
    assert!(log.contains("+pub fn hi() {}"), "the diff is in the reviewer's prompt");
    assert!(log.contains("- test: passed") && log.contains("- lint: FAILED"), "check results: {log}");
    assert!(log.contains("warning: unused import") && log.contains("don't build or run tests"), "{log}");
    assert!(log.contains("request_changes"), "the reviewer's schema offers verdicts");
}

async fn oversized_prompts_go_on_stdin() {
    let r = rig();
    let mut c = ctx(&r, Role::Worker, 10);
    c.task.description = "y".repeat(300 * 1024);
    let (out, _) = play(&r, "worker", c).await;
    assert!(matches!(out, RunOutcome::Changes { .. }), "{out:?}");
    let log = std::fs::read_to_string(&r.log).unwrap();
    assert!(log.contains(&"y".repeat(300 * 1024)), "the whole prompt arrived");
}

async fn reviewers_get_a_capped_diff() {
    let r = rig();
    let mut c = ctx(&r, Role::Reviewer, 0);
    let file = |n: usize| format!("diff --git a/f{n} b/f{n}\n{}\n", "+line of code\n".repeat(2000));
    c.diff = Some((0..10).map(file).collect());
    play(&r, "review", c).await;
    let log = std::fs::read_to_string(&r.log).unwrap();
    assert!(log.contains("diff --git a/f0 b/f0") && !log.contains("diff --git a/f9 b/f9"), "cut");
    assert!(log.contains("git diff origin/main...HEAD"), "tells the reviewer how to read the rest");
    let at = log.find("[The diff is").unwrap();
    assert!(log[..at].trim_end().ends_with("+line of code"), "cut on a file boundary");
}

async fn approving_review_carries_follow_ups() {
    let r = rig();
    let (out, _) = play(&r, "approve", ctx(&r, Role::Reviewer, 10)).await;
    let follow_ups = vec![
        FollowUp {
            title: "Cover the edge".into(),
            description: "No test for empty input.".into(),
            priority: trailhead_factory::Priority::new(2),
        },
        FollowUp { title: "Rename it".into(), description: String::new(), priority: None },
        FollowUp { title: "Split it".into(), description: String::new(), priority: None },
    ];
    assert_eq!(
        out,
        RunOutcome::Verdict {
            kind: VerdictKind::Approve,
            body: "Fine.".into(),
            follow_ups,
            raise_grade: None,
            pr_title: Some("fix(core): add a greeting [TRAIL-1]".into())
        }
    );
}

async fn questions_park_the_task() {
    let r = rig();
    let (out, _) = play(&r, "question", ctx(&r, Role::Worker, 10)).await;
    assert_eq!(out, RunOutcome::NeedsInput { question: "Which greeting?".into() });
}

async fn no_changes_is_a_failure() {
    let r = rig();
    let (out, _) = play(&r, "nothing", ctx(&r, Role::Worker, 10)).await;
    assert!(matches!(out, RunOutcome::Failed { ref reason } if reason.contains("changed nothing")), "{out:?}");
}

async fn already_done_parks_with_the_evidence() {
    let r = rig();
    let (out, _) = play(&r, "already", ctx(&r, Role::Worker, 10)).await;
    let RunOutcome::NeedsInput { question } = out else { panic!("{out:?}") };
    assert!(question.contains("abc123 src/lib.rs:10") && question.contains("already done"), "{question}");
}

async fn invalid_titles_fall_back() {
    let r = rig();
    let (out, _) = play(&r, "badtitle", ctx(&r, Role::Worker, 10)).await;
    let RunOutcome::Changes { commits, .. } = out else { panic!("{out:?}") };
    assert_eq!(commits[0].message, "chore: Add a greeting [TRAIL-1]");
}

async fn rework_commits_are_conventional() {
    let r = rig();
    // SAFETY: as in `play`.
    unsafe {
        std::env::set_var("FAKE_SCENARIO", "rework");
        std::env::set_var("FAKE_LOG", &r.log);
    }
    let (tx, _rx) = mpsc::unbounded_channel();
    let feedback = Feedback { body: "Use a doc comment.".into() };
    let out = r.harness.resume(ctx(&r, Role::Worker, 10), feedback, tx).await.unwrap();
    let RunOutcome::Changes { commits, .. } = out else { panic!("{out:?}") };
    assert_eq!(commits[0].message, "fix(cli): use a doc comment [TRAIL-1]");
}

async fn step_limit_kills_the_agent() {
    let r = rig();
    let started = std::time::Instant::now();
    let (out, _) = play(&r, "loop", ctx(&r, Role::Worker, 3)).await;
    assert!(matches!(out, RunOutcome::Failed { ref reason } if reason.contains("step limit of 3")), "{out:?}");
    assert!(started.elapsed().as_secs() < 10, "killed rather than waited out");
}

async fn cli_errors_fail_the_run() {
    let r = rig();
    let (out, _) = play(&r, "error", ctx(&r, Role::Worker, 10)).await;
    assert!(matches!(out, RunOutcome::Failed { ref reason } if reason.contains("403")), "{out:?}");
}

async fn resume_carries_feedback() {
    let r = rig();
    // SAFETY: as in `play`.
    unsafe {
        std::env::set_var("FAKE_SCENARIO", "question");
        std::env::set_var("FAKE_LOG", &r.log);
    }
    let (tx, _rx) = mpsc::unbounded_channel();
    let feedback = Feedback { body: "Use a doc comment.".into() };
    r.harness.resume(ctx(&r, Role::Worker, 10), feedback, tx).await.unwrap();
    let log = std::fs::read_to_string(&r.log).unwrap();
    assert!(log.contains("Use a doc comment."), "{log}");
}

async fn subscription_mode_uses_only_the_oauth_token() {
    let r = rig();
    // A key or token already in the environment must not reach the agent in either mode.
    // SAFETY: as in `play`.
    unsafe {
        std::env::set_var("ANTHROPIC_API_KEY", "sk-should-not-leak");
        std::env::set_var("CLAUDE_CODE_OAUTH_TOKEN", "env-token");
    }
    play(&r, "question", ctx(&r, Role::Worker, 10)).await;
    let log = std::fs::read_to_string(&r.log).unwrap();
    assert!(log.contains(&format!("KEY={PLACEHOLDER_KEY}")) && log.contains("OAUTH=\n"), "connector mode: {log}");

    let subscription =
        Rig { harness: ClaudeCode::new(r.harness_binary()).with_oauth_token("sub-\ntoken\n".into()), ..r };
    play(&subscription, "question", ctx(&subscription, Role::Worker, 10)).await;
    let log = std::fs::read_to_string(&subscription.log).unwrap();
    assert!(log.contains("OAUTH=sub-token"), "{log}");
    assert!(log.contains("KEY=\n") && log.contains("BASE=\n"), "no key or gateway in subscription mode: {log}");
    // SAFETY: as in `play`.
    unsafe {
        std::env::remove_var("ANTHROPIC_API_KEY");
        std::env::remove_var("CLAUDE_CODE_OAUTH_TOKEN");
    }
}

async fn dropped_api_calls_resume_the_session() {
    let r = rig();
    let (out, events) = play(&r, "flaky", ctx(&r, Role::Worker, 10)).await;
    assert_eq!(out, RunOutcome::NeedsInput { question: "Resumed?".into() }, "the resumed session finished the run");
    let log = std::fs::read_to_string(&r.log).unwrap();
    assert!(log.contains("--resume\ns1"), "resumed the same session: {log}");
    let steps = events.iter().filter(|e| matches!(e, RunEvent::StepStarted { .. })).count();
    assert_eq!(steps, 2, "steps from both processes count, and Claude Code's own <synthetic> message doesn't");

    // An error resuming can't fix fails the attempt as before.
    let (out, _) = play(&r, "error", ctx(&r, Role::Worker, 10)).await;
    assert!(matches!(out, RunOutcome::Failed { ref reason } if reason.contains("403")), "{out:?}");
    assert!(!std::fs::read_to_string(&r.log).unwrap().contains("--resume"));
}

#[test]
fn a_reviewer_sees_the_pr_title_it_must_check() {
    let r = rig();
    let mut c = ctx(&r, Role::Reviewer, 0);
    c.title = Some("feat(cli): add a greeting [TRAIL-1]".into());
    let p = prompt(&c, None);
    assert!(p.contains("The PR's title is `feat(cli): add a greeting [TRAIL-1]`"), "{p}");
    assert!(p.contains("`... [TRAIL-1]`"), "{p}");
    let p = prompt(&ctx(&r, Role::Reviewer, 0), None);
    assert!(p.contains("couldn't be read"), "{p}");
}

#[test]
fn a_reviewer_with_no_check_results_is_still_told_not_to_build() {
    let r = rig();
    let p = prompt(&ctx(&r, Role::Reviewer, 0), None);
    assert!(p.contains("don't build or run tests") && !p.contains("already ran these checks"), "{p}");
}

#[test]
fn worker_prompt_forbids_nested_repositories() {
    let r = rig();
    let p = prompt(&ctx(&r, Role::Worker, 0), None);
    assert!(p.contains("nested git repositories"));
    assert!(p.contains("clone it into a temporary directory outside the checkout"));
}

#[test]
fn a_reviewer_is_told_where_the_change_s_pictures_are() {
    let r = rig();
    let mut c = ctx(&r, Role::Reviewer, 0);
    assert!(!prompt(&c, None).contains("PNG"), "no pictures, nothing said");
    c.shots = vec![
        ShotFiles {
            name: "board-dark".into(),
            before: Some("/w.shots/review/board-dark.before.png".into()),
            after: Some("/w.shots/review/board-dark.after.png".into()),
        },
        ShotFiles { name: "peak-dark".into(), before: None, after: Some("/w.shots/review/peak-dark.after.png".into()) },
    ];
    let p = prompt(&c, None);
    assert!(p.contains("open the PNG files and look at them"), "{p}");
    assert!(
        p.contains(
            "- board-dark: before `/w.shots/review/board-dark.before.png`, after `/w.shots/review/board-dark.after.png`"
        ),
        "{p}"
    );
    assert!(p.contains("- peak-dark (new): `/w.shots/review/peak-dark.after.png`"), "{p}");
    c.role = Role::Worker;
    assert!(!prompt(&c, None).contains("peak-dark"), "only a reviewer is handed them");
}

#[test]
fn a_prompt_keeps_the_change_inside_the_projects_path() {
    let r = rig();
    for role in [Role::Worker, Role::Reviewer] {
        assert!(!prompt(&ctx(&r, role, 0), None).contains("builds in"));
        let mut c = ctx(&r, role, 0);
        c.task.path = Some("apps/ticklist".into());
        let p = prompt(&c, None);
        assert!(p.contains("This task's project builds in `apps/ticklist/`."), "{p}");
        let rule = if role == Role::Worker { "Keep the change inside it" } else { "request changes" };
        assert!(p.contains(rule), "{p}");
    }
}

#[test]
fn prompt_carries_answers_and_notes_and_stays_bounded() {
    use trailhead_factory::{Answered, TaskNote};
    let r = rig();
    let plain = prompt(&ctx(&r, Role::Worker, 0), None);
    assert!(!plain.contains("the answers you got") && !plain.contains("Decisions and notes"), "{plain}");

    let mut c = ctx(&r, Role::Worker, 0);
    c.task.context.answers.push(Answered {
        question: "Which crate?".into(),
        answer: "The core crate.".into(),
        by: "lane".into(),
        date: "2026-10-29".into(),
    });
    for i in 0..100 {
        c.task.context.notes.push(TaskNote {
            author: "lane".into(),
            date: "2026-10-29".into(),
            body: format!("note {i}: {}", "x".repeat(500)),
        });
    }
    let p = prompt(&c, None);
    let (task_at, answers_at) = (p.find("Task:\nhi()").unwrap(), p.find("Questions you asked earlier").unwrap());
    assert!(
        task_at < answers_at && p.contains("Q: Which crate?") && p.contains("A (lane, 2026-10-29): The core crate.")
    );
    assert!(p.contains("Decisions and notes on this task"));
    assert!(p.contains("note 99:") && !p.contains("note 0:"), "the oldest notes go first");
    assert!(p.len() < 9000, "{}", p.len());
}

#[test]
fn many_long_answers_keep_the_newest_and_leave_room_for_notes() {
    use trailhead_factory::{Answered, TaskNote};
    let r = rig();
    let mut c = ctx(&r, Role::Worker, 0);
    for i in 0..20 {
        c.task.context.answers.push(Answered {
            question: format!("question {i}? {}", "q".repeat(2000)),
            answer: format!("answer {i}: {}", "a".repeat(3000)),
            by: "lane".into(),
            date: "2026-10-29".into(),
        });
    }
    c.task.context.notes.push(TaskNote {
        author: "lane".into(),
        date: "2026-10-29".into(),
        body: "a note that must survive".into(),
    });
    let p = prompt(&c, None);
    assert!(p.contains("answer 19:") && !p.contains("answer 0:"), "the oldest answers go first");
    assert!(p.contains("a note that must survive"), "notes aren't crowded out");
    assert!(p.len() < 9000, "{}", p.len());
}

#[test]
fn several_short_answers_are_kept_oldest_first_up_to_the_cap() {
    use trailhead_factory::Answered;
    let r = rig();
    let mut c = ctx(&r, Role::Worker, 0);
    for i in 0..10 {
        c.task.context.answers.push(Answered {
            question: format!("question {i}?"),
            answer: format!("answer {i}: {}", "a".repeat(680)),
            by: "lane".into(),
            date: "2026-10-29".into(),
        });
    }
    let p = prompt(&c, None);
    // Each entry is about 735 bytes, so five fit under the 4000-byte cap and the sixth does not.
    let at: Vec<_> = (5..10).map(|i| p.find(&format!("answer {i}:"))).collect();
    assert!(at.iter().all(Option::is_some), "the newest five are kept: {at:?}");
    assert!(at.windows(2).all(|w| w[0] < w[1]), "they stay oldest first: {at:?}");
    for i in 0..5 {
        assert!(!p.contains(&format!("answer {i}:")), "answer {i} is past the cap, and so is everything older");
    }
}

#[test]
fn a_reviewer_is_told_the_open_follow_ups_and_a_worker_isnt() {
    let r = rig();
    let mut c = ctx(&r, Role::Reviewer, 0);
    c.task.context.follow_ups.push(trailhead_factory::FollowUpTask {
        key: TaskKey("TRAIL-411".into()),
        title: "Cover the empty case".into(),
        description: "No test for empty input.\n\nRaised by the reviewer of TRAIL-173.".into(),
    });
    let p = prompt(&c, None);
    assert!(p.contains("- TRAIL-411: Cover the empty case (No test for empty input.)"), "{p}");
    assert!(p.contains("Don't put any of these in `follow_ups` again"), "{p}");
    c.role = Role::Worker;
    assert!(!prompt(&c, None).contains("TRAIL-411"));
}
