use std::sync::Arc;

use trailhead_control::{Outcome, Reconciled};
use trailhead_factory::{CodeHost, Role, RunOutcome, Status, TaskKey, Tracker, Usd, label, run_name};
use trailhead_testkit::{Script, TrackerOp};

use crate::common::*;

#[tokio::test(start_paused = true)]
async fn reconcile_after_a_crash_requeues_and_cleans_up() {
    let r = rig();
    let factory = &r.factory;
    let tracker: Arc<dyn Tracker> = Arc::new(r.tracker.clone());

    // TRAIL-1: crashed mid-run. Its sub-agent holds the claim and its sandbox is live.
    let crashed = r.tracker.add_task("TRAIL", "Crashed", "");
    let name = run_name(&crashed, 1);
    tracker.create_sub_agent(&name, "TRAIL", std::time::Duration::from_secs(3600)).await.unwrap();
    let sub = tracker.sub_agent(&name);
    sub.claim(&crashed).await.unwrap();
    sub.report(&crashed, update(1, &name)).await.unwrap();
    live(&r.compute, &name, &crashed, "worker").await;

    // TRAIL-2: crashed between opening the PR and finishing review.
    let unreviewed = r.tracker.add_task("TRAIL", "Unreviewed", "");
    r.harness.push(Role::Worker, Script::new(changes()));
    r.harness.push(Role::Reviewer, Script::new(RunOutcome::Failed { reason: "control plane died".into() }));
    let ran = factory.run_task(&r.tracker.task(&unreviewed)).await.unwrap();
    assert!(matches!(ran, Outcome::AwaitingReview { .. }), "{ran:?}");

    // TRAIL-3: parked, with its suspended sandbox. Kept.
    let parked = r.tracker.add_task("TRAIL", "Parked", "");
    r.harness.push(Role::Worker, Script::new(RunOutcome::NeedsInput { question: "?".into() }));
    factory.run_task(&r.tracker.task(&parked)).await.unwrap();

    // An orphan nobody accounts for.
    live(&r.compute, "trail-99-a1", &TaskKey("TRAIL-99".into()), "worker").await;

    r.harness.push(Role::Reviewer, Script::new(approve()));
    tokio::time::advance(std::time::Duration::from_secs(61)).await; // out of the no-verdict backoff
    let done = factory.reconcile().await.unwrap();
    assert_eq!(
        done,
        Reconciled {
            destroyed: vec!["trail-1-a1".into(), "trail-99-a1".into()],
            released: vec![],
            reattached: vec![],
            requeued: vec![crashed.0.clone()],
            reviewed: vec![unreviewed.0.clone()],
            reworked: vec![],
            breached: vec![],
            conflicted: vec![],
            merged: vec![],
            closed: vec![],
            unknown: vec![],
            abandoned: vec![],
            finished: vec![],
        }
    );
    let names: Vec<String> = r.compute.sandboxes().into_iter().map(|s| s.name).collect();
    assert_eq!(names, ["trailhead-w1"], "the pooled sandbox stays, holding the parked task");
    let board: Vec<String> = factory.status().snapshot().sandboxes.into_iter().map(|s| s.name).collect();
    assert!(
        !board.iter().any(|n| n == "trail-99-a1" || n == "trail-1-a1"),
        "destroyed orphans leave the board: {board:?}"
    );
    assert_eq!(r.tracker.task(&crashed).status, Status::Open);
    assert!(r.tracker.is_revoked("factory/trail-1-a1"));
    assert_eq!(r.tracker.task(&unreviewed).run.reviewed, Some(1));
    assert_eq!(r.tracker.task(&unreviewed).run.review_rounds, Some(1));
    assert!(r.tracker.is_revoked("factory/trail-2-a1-r1"));
    assert!(r.tracker.is_revoked("factory/trail-2-a1-r1-1"));
    assert_eq!(r.tracker.task(&parked).status, Status::NeedsInput);

    // A second pass finds nothing to do.
    assert_eq!(factory.reconcile().await.unwrap(), Reconciled::default());
}

#[tokio::test]
async fn a_failed_sub_agent_revoke_still_requeues_an_interrupted_task() {
    let r = rig();
    let tracker: Arc<dyn Tracker> = Arc::new(r.tracker.clone());
    let crashed = r.tracker.add_task("TRAIL", "Crashed", "");
    let name = run_name(&crashed, 1);
    tracker.create_sub_agent(&name, "TRAIL", std::time::Duration::from_secs(3600)).await.unwrap();
    let sub = tracker.sub_agent(&name);
    sub.claim(&crashed).await.unwrap();
    sub.report(&crashed, update(1, &name)).await.unwrap();
    live(&r.compute, &name, &crashed, "worker").await;

    r.tracker.fail_next("factory", TrackerOp::RevokeSubAgent, 1);
    let done = r.factory.reconcile().await.unwrap();
    assert_eq!(done.requeued, std::slice::from_ref(&crashed.0));
    assert_eq!(r.tracker.task(&crashed).status, Status::Open, "released despite the failed revoke");
    assert!(!r.tracker.is_revoked(&format!("factory/{name}")), "the revoke did fail");
}

#[tokio::test(start_paused = true)]
async fn a_failed_sub_agent_revoke_still_resumes_an_interrupted_review() {
    let r = rig();
    let key = r.tracker.add_task("TRAIL", "Add a greeting", "");
    r.harness.push(Role::Worker, Script::new(changes()));
    r.harness.push(Role::Reviewer, Script::new(request_changes("Add a test.")));
    r.factory.tick().await.unwrap();
    // The rework's review dies with the control plane, after a first counted round.
    r.harness.push(Role::Worker, Script::new(changes()));
    r.harness.push(Role::Reviewer, Script::new(RunOutcome::Failed { reason: "control plane died".into() }));
    let ran = r.factory.run_task(&r.tracker.task(&key)).await.unwrap();
    assert!(matches!(ran, Outcome::AwaitingReview { .. }), "{ran:?}");
    assert_eq!(r.tracker.task(&key).run.review_rounds, Some(1));

    r.harness.push(Role::Reviewer, Script::new(approve()));
    tokio::time::advance(std::time::Duration::from_secs(61)).await; // out of the no-verdict backoff
    r.tracker.fail_next("factory", TrackerOp::RevokeSubAgent, 1);
    let done = r.factory.reconcile().await.unwrap();
    assert_eq!(done.reviewed, std::slice::from_ref(&key.0));
    assert_eq!(r.tracker.task(&key).run.review_rounds, Some(2), "the review ran despite the failed revoke");
}

#[tokio::test]
async fn a_failed_sub_agent_revoke_still_leaves_an_open_task_due_its_rework() {
    let mut r = rig();
    r.factory = r.factory.with_codehost(Arc::new(r.codehost.clone()));
    let key = r.tracker.add_task("TRAIL", "Add a greeting", "");
    r.harness.push(Role::Worker, Script::new(changes()));
    r.harness.push(Role::Reviewer, Script::new(request_changes("Add a test.")));
    r.factory.tick().await.unwrap();
    // Review asked for changes and the task went back to the queue, unclaimed, its PR still open.
    r.tracker.set_status(&key, Status::Open);
    let before = r.tracker.task(&key);
    assert!(before.run.pending_changes().is_some(), "a rework is owed");

    r.tracker.fail_next("factory", TrackerOp::RevokeSubAgent, 1);
    let done = r.factory.reconcile().await.unwrap();
    assert_eq!(done, Reconciled::default(), "carried on without settling or failing");
    // The sub-agent was already revoked when its review finished, so the fake can't show the failure in its state:
    // the injected one being used up shows the arm tried (and shrugged off) the revoke.
    assert!(r.tracker.revoke_sub_agent("trail-1-a1").await.is_ok(), "the revoke was attempted and failed");
    let after = r.tracker.task(&key);
    assert_eq!(after.status, Status::Open, "still waiting for its rework");
    assert_eq!(after.run.pending_changes(), before.run.pending_changes(), "the request still stands");
}

#[tokio::test]
async fn reconcile_reattaches_to_a_run_still_going_and_counts_all_its_spend() {
    let r = rig();
    let key = going(&r, Usd::dollars(0.5), 120).await;
    let report = trailhead_factory::RunReport {
        result: trailhead_factory::RunResult::NeedsInput("Which greeting?".into()),
        checks: vec![],
        usage: Default::default(),
    };
    r.daemon.ongoing("trail-1-a1", vec![spent(400_000), spent(600_000)], report);

    let done = r.factory.reconcile().await.unwrap();
    assert_eq!(done.reattached, std::slice::from_ref(&key.0));
    assert!(done.requeued.is_empty() && done.released.is_empty(), "{done:?}");
    assert_eq!(r.daemon.attached(), ["trail-1-a1"]);
    let task = r.tracker.task(&key);
    assert_eq!(task.run.spend, Some(Usd::dollars(1.5)), "the earlier runs' spend plus the replayed usage");
    assert_eq!(task.run.attempt, Some(1), "the attempt counts, as it would have had the run not been interrupted");
    assert_eq!(task.status, Status::InProgress, "nothing requeued it");
    let sandbox = r.compute.get("trailhead-w1").unwrap();
    assert_eq!(sandbox.labels.get(label::STATE).map(String::as_str), Some(label::BUSY));
}

#[tokio::test]
async fn a_run_that_reports_someone_elses_pr_is_parked_and_the_pr_not_reviewed() {
    let mut r = rig();
    r.factory = r.factory.with_codehost(Arc::new(r.codehost.clone()));
    let key = going(&r, Usd::ZERO, 120).await;
    let other = someone_elses_pr(&r).await;
    let report = trailhead_factory::RunReport {
        result: trailhead_factory::RunResult::PrOpened(other.clone()),
        checks: vec![],
        usage: Default::default(),
    };
    r.daemon.ongoing("trail-1-a1", vec![], report);
    r.factory.reconcile().await.unwrap();
    let task = r.tracker.task(&key);
    assert_eq!((task.status, task.run.pr, task.run.reviewed), (Status::NeedsInput, None, None));
    let asked = r.tracker.comments(&key).into_iter().find(|c| c.kind == "question").expect("a question").body;
    assert!(asked.contains(&other.url) && asked.contains("factory/trail-1"), "{asked}");
}

#[tokio::test]
async fn reconcile_does_not_reattach_to_a_run_whose_report_was_already_counted() {
    let r = rig();
    let key = going(&r, Usd::dollars(0.5), 120).await;
    // The run ended and `conclude` counted its spend, then died before the sandbox was released.
    let sub = Arc::new(r.tracker.clone()).sub_agent("trail-1-a1");
    let counted = trailhead_factory::RunPatch {
        spend: trailhead_factory::Patch::Set(Usd::dollars(1.5)),
        concluded: trailhead_factory::Patch::Set("trail-1-a1".into()),
        ..Default::default()
    };
    sub.report(&key, counted).await.unwrap();
    let report = trailhead_factory::RunReport {
        result: trailhead_factory::RunResult::NeedsInput("Which greeting?".into()),
        checks: vec![],
        usage: Default::default(),
    };
    r.daemon.ongoing("trail-1-a1", vec![spent(400_000), spent(600_000)], report);

    let done = r.factory.reconcile().await.unwrap();
    assert!(done.reattached.is_empty(), "{done:?}");
    assert_eq!(done.requeued, std::slice::from_ref(&key.0));
    assert!(r.daemon.attached().is_empty());
    let task = r.tracker.task(&key);
    assert_eq!(task.run.spend, Some(Usd::dollars(1.5)), "not counted a second time");
    assert_eq!(task.status, Status::Open);
}

#[tokio::test]
async fn a_run_that_concluded_but_couldnt_release_its_sandbox_is_not_reattached_to() {
    let r = rig();
    let key = r.tracker.add_task("TRAIL", "Opens a PR", "");
    r.harness.push(Role::Worker, Script::new(changes()).steps(1, 100_000));
    r.harness.push(Role::Reviewer, Script::new(RunOutcome::Failed { reason: "control plane died".into() }));
    // The sandbox goes bad once the worker has it, so releasing it after the PR opens fails.
    r.compute.fail_after("trailhead-w1", "set_egress", 2);

    let ran = r.factory.run_task(&r.tracker.task(&key)).await.unwrap();
    assert!(matches!(ran, Outcome::AwaitingReview { .. }), "{ran:?}");
    let task = r.tracker.task(&key);
    assert_eq!(task.run.concluded.as_deref(), Some("trail-1-a1"), "`conclude` itself marked the run");
    assert_eq!(busy(&r.compute), ["trailhead-w1"], "the sandbox was left to reconcile");

    // The daemon would still replay the run, whose spend `conclude` has already counted.
    let spend = task.run.spend;
    let report = trailhead_factory::RunReport {
        result: trailhead_factory::RunResult::NeedsInput("Which greeting?".into()),
        checks: vec![],
        usage: Default::default(),
    };
    r.daemon.ongoing("trail-1-a1", vec![spent(400_000)], report);
    r.compute.heal("trailhead-w1");

    let done = r.factory.reconcile().await.unwrap();
    assert!(done.reattached.is_empty(), "{done:?}");
    assert!(r.daemon.attached().is_empty());
    assert_eq!(r.tracker.task(&key).run.spend, spend, "not counted a second time");
}

/// Here `concluded` alone stops the reattach: the control plane stopped before the task left InProgress under the
/// run's sub-agent, so `live_run` has no status to decline it on.
#[tokio::test]
async fn a_run_that_concluded_while_still_in_progress_is_not_reattached_to() {
    let r = rig();
    let key = r.tracker.add_task("TRAIL", "Opens a PR", "");
    r.harness.push(Role::Worker, Script::new(changes()).steps(1, 100_000));
    // The daemon tries three times and the control plane's own record once more, so the task never reaches review.
    // The control plane stops there, before it revokes the sub-agent, which still holds the claim.
    r.tracker.fail_next("factory", TrackerOp::RevokeSubAgent, 1);
    r.tracker.fail_next("factory/trail-1-a1", TrackerOp::RequestReview, 4);
    r.compute.fail_after("trailhead-w1", "set_egress", 2);

    let ran = r.factory.run_task(&r.tracker.task(&key)).await;
    let task = r.tracker.task(&key);
    assert_eq!(task.run.concluded.as_deref(), Some("trail-1-a1"), "`conclude` marked the run: {ran:?}");
    assert_eq!(task.status, Status::InProgress, "{ran:?}");
    assert_eq!(task.holder.as_deref(), Some("factory/trail-1-a1"));

    let spend = task.run.spend;
    let report = trailhead_factory::RunReport {
        result: trailhead_factory::RunResult::NeedsInput("Which greeting?".into()),
        checks: vec![],
        usage: Default::default(),
    };
    r.daemon.ongoing("trail-1-a1", vec![spent(400_000)], report);
    r.compute.heal("trailhead-w1");

    let done = r.factory.reconcile().await.unwrap();
    assert!(done.reattached.is_empty(), "{done:?}");
    assert!(r.daemon.attached().is_empty());
    assert!(done.requeued.contains(&key.0), "{done:?}");
    let task = r.tracker.task(&key);
    assert_eq!(task.run.spend, spend, "not counted a second time");
    assert_eq!(task.status, Status::Open);
}

#[tokio::test]
async fn a_reattached_run_counts_its_wall_clock_from_when_it_started() {
    let r = rig();
    // Started 61 minutes back against a 60 minute worker budget: nothing is left of it.
    let key = going(&r, Usd::ZERO, 61 * 60).await;
    r.daemon.ongoing_hung("trail-1-a1", vec![spent(1_000)]);

    // On real time, so a regression would wait out the whole budget: fail fast instead.
    let done = tokio::time::timeout(std::time::Duration::from_secs(10), r.factory.reconcile())
        .await
        .expect("reattach gave the run a fresh budget")
        .unwrap();
    assert_eq!(done.reattached, std::slice::from_ref(&key.0));
    let task = r.tracker.task(&key);
    assert_eq!(task.status, Status::NeedsInput, "parked, not given another full budget");
    assert!(
        r.tracker.comments(&key).iter().any(|c| c.kind == "question" && c.body.contains("60 minutes")),
        "{:?}",
        r.tracker.comments(&key)
    );
    let sandbox = r.compute.get("trailhead-w1").expect("sandbox kept for resuming");
    assert!(!sandbox.labels.contains_key(label::ROLE), "connector access cut");
    assert!(r.compute.checkpoints("trailhead-w1").last().unwrap().starts_with("parked:"));
}

#[tokio::test]
async fn a_run_the_daemon_has_lost_goes_back_to_the_queue_without_using_an_attempt() {
    let r = rig();
    let key = going(&r, Usd::ZERO, 60).await;

    let done = r.factory.reconcile().await.unwrap();
    assert_eq!(done.reattached, std::slice::from_ref(&key.0));
    let task = r.tracker.task(&key);
    assert_eq!(task.status, Status::Open);
    assert_eq!(task.holder, None);
    assert_eq!(task.run.attempt, Some(0), "given back");
    assert!(r.tracker.is_revoked("factory/trail-1-a1"));

    // The sandbox it left busy is dealt with by the next pass.
    let done = r.factory.reconcile().await.unwrap();
    assert_eq!(done.released, ["trailhead-w1"]);
}

#[tokio::test]
async fn no_worker_starts_on_a_task_whose_pr_merged_meanwhile() {
    let mut r = rig();
    r.factory = r.factory.with_codehost(Arc::new(r.codehost.clone()));
    let key = r.tracker.add_task("TRAIL", "Add a greeting", "");
    r.harness.push(Role::Worker, Script::new(changes()));
    r.harness.push(Role::Reviewer, Script::new(request_changes("Add a test.")));
    r.factory.tick().await.unwrap();
    let task = r.tracker.task(&key);
    assert_eq!(task.status, Status::InReview);
    let pr = task.run.pr.clone().expect("a PR");

    let head = CodeHost::head(&r.codehost, &pr).await.unwrap();
    r.codehost.merge(&pr, &head).await.unwrap();
    let workers = |r: &Rig| r.daemon.requests().iter().filter(|q| q.role == Role::Worker).count();
    let before = workers(&r);
    let ran = r.factory.tick().await.unwrap();
    assert!(matches!(&ran[0].1, Outcome::Settled { .. }), "{:?}", ran[0].1);
    assert_eq!(workers(&r), before, "no worker run started");
    assert_eq!(r.tracker.task(&key).status, Status::Done);
}

#[tokio::test]
async fn no_worker_starts_on_a_task_whose_pr_closed_meanwhile() {
    let mut r = rig();
    r.factory = r.factory.with_codehost(Arc::new(r.codehost.clone()));
    let key = r.tracker.add_task("TRAIL", "Add a greeting", "");
    r.harness.push(Role::Worker, Script::new(changes()));
    r.harness.push(Role::Reviewer, Script::new(request_changes("Add a test.")));
    r.factory.tick().await.unwrap();
    let pr = r.tracker.task(&key).run.pr.expect("a PR");

    r.codehost.close(&pr);
    let workers = |r: &Rig| r.daemon.requests().iter().filter(|q| q.role == Role::Worker).count();
    let before = workers(&r);
    r.factory.tick().await.unwrap();
    assert_eq!(workers(&r), before, "no worker run started");
    assert_eq!(r.tracker.task(&key).status, Status::NeedsInput);
}

#[tokio::test]
async fn a_closed_pr_whose_claim_fails_leaves_the_task_in_review() {
    let mut r = rig();
    r.factory = r.factory.with_codehost(Arc::new(r.codehost.clone()));
    let key = r.tracker.add_task("TRAIL", "Add a greeting", "");
    r.harness.push(Role::Worker, Script::new(changes()));
    r.harness.push(Role::Reviewer, Script::new(request_changes("Add a test.")));
    r.factory.tick().await.unwrap();
    r.tracker.set_status(&key, Status::InReview);
    let pr = r.tracker.task(&key).run.pr.expect("a PR");
    r.codehost.close(&pr);

    r.tracker.fail_next("factory", TrackerOp::Claim, 1);
    let _ = r.factory.reconcile().await;
    assert_eq!(r.tracker.task(&key).status, Status::InReview, "never open and unheld");
}

#[tokio::test]
async fn a_closed_pr_on_an_approved_task_whose_claim_fails_leaves_it_in_review() {
    let mut r = rig();
    r.factory = r.factory.with_codehost(Arc::new(r.codehost.clone()));
    let key = r.tracker.add_task("TRAIL", "Add a greeting", "");
    r.harness.push(Role::Worker, Script::new(changes()));
    r.harness.push(Role::Reviewer, Script::new(request_changes("Add a test.")));
    r.factory.tick().await.unwrap();
    r.tracker.set_status(&key, Status::Approved);
    let pr = r.tracker.task(&key).run.pr.expect("a PR");
    r.codehost.close(&pr);

    r.tracker.fail_next("factory", TrackerOp::Claim, 1);
    let _ = r.factory.reconcile().await;
    assert_eq!(r.tracker.task(&key).status, Status::InReview, "never open and unheld");

    r.factory.reconcile().await.unwrap();
    assert_eq!(r.tracker.task(&key).status, Status::NeedsInput, "the next pass parks it");
}

#[tokio::test]
async fn a_rework_request_cut_short_is_finished_by_reconcile() {
    let r = rig();
    let key = r.tracker.add_task("TRAIL", "Add a greeting", "");
    r.harness.push(Role::Worker, Script::new(changes()));
    r.harness.push(Role::Reviewer, Script::new(approve()));
    r.factory.tick().await.unwrap();
    // A conflict rework was requested in the task's metadata, but the control plane stopped before the factory's
    // request_changes review was recorded, so the task isn't yet waiting on a rework.
    let cut_short = trailhead_factory::RunPatch {
        conflict_reworks: trailhead_factory::Patch::Set(1),
        changes_requested: trailhead_factory::Patch::Set(trailhead_factory::ChangesRequested {
            reviewer: "factory".into(),
            body: "Merge main.".into(),
            attempt: 1,
            kind: trailhead_factory::RequestKind::Conflict,
            head: None,
            settled: false,
            answered: false,
        }),
        ..Default::default()
    };
    Tracker::report(&r.tracker, &key, cut_short).await.unwrap();
    assert!(!r.tracker.task(&key).changes_requested);

    let done = r.factory.reconcile().await.unwrap();
    assert_eq!(done.reworked, std::slice::from_ref(&key.0));
    assert!(done.reviewed.is_empty(), "the review isn't run again: {done:?}");
    let task = r.tracker.task(&key);
    assert_eq!((task.status, task.changes_requested), (Status::InReview, true), "waiting in review for the rework");
    assert!(r.factory.reconcile().await.unwrap().reworked.is_empty());
}

#[tokio::test]
async fn a_parked_task_whose_pr_is_merged_is_finished() {
    let mut r = rig();
    r.factory = r.factory.with_codehost(Arc::new(r.codehost.clone()));
    let key = r.tracker.add_task("TRAIL", "Add a greeting", "");
    r.harness.push(Role::Worker, Script::new(changes()));
    r.harness.push(Role::Reviewer, Script::new(request_changes("Add a test.")));
    r.factory.tick().await.unwrap();
    let pr = r.tracker.task(&key).run.pr.expect("a PR");
    r.codehost.close(&pr);
    r.factory.tick().await.unwrap();
    assert_eq!(r.tracker.task(&key).status, Status::NeedsInput);

    let head = CodeHost::head(&r.codehost, &pr).await.unwrap();
    r.codehost.merge(&pr, &head).await.unwrap();
    let done = r.factory.reconcile().await.unwrap();
    assert_eq!(done.merged, std::slice::from_ref(&key.0));
    assert_eq!(r.tracker.task(&key).status, Status::Done);
}

#[tokio::test]
async fn a_merged_pr_closes_a_task_still_claimed_by_the_sub_agent_that_parked_it() {
    let mut r = rig();
    r.factory = r.factory.with_codehost(Arc::new(r.codehost.clone()));
    let key = r.tracker.add_task("TRAIL", "Add a greeting", "");
    r.harness.push(Role::Worker, Script::new(changes()));
    r.harness.push(Role::Reviewer, Script::new(request_changes("Add a test.")));
    r.factory.tick().await.unwrap();
    let pr = r.tracker.task(&key).run.pr.expect("a PR");
    r.codehost.close(&pr);
    r.factory.tick().await.unwrap();
    let task = r.tracker.task(&key);
    assert_eq!(task.status, Status::NeedsInput);

    // The park was the sub-agent's, as a breach or an infra failure is: it holds the claim.
    let name = "trail-1-parker".to_string();
    let tracker: Arc<dyn Tracker> = Arc::new(r.tracker.clone());
    tracker.release(&key).await.unwrap();
    tracker.create_sub_agent(&name, "TRAIL", std::time::Duration::from_secs(3600)).await.unwrap();
    let sub = tracker.sub_agent(&name);
    sub.claim(&key).await.unwrap();
    assert_eq!(r.tracker.task(&key).holder.as_deref(), Some(sub.agent()));
    sub.ask(&key, "Over budget.").await.unwrap();
    tracker.revoke_sub_agent(&name).await.unwrap();

    let head = CodeHost::head(&r.codehost, &pr).await.unwrap();
    r.codehost.merge(&pr, &head).await.unwrap();
    let done = r.factory.reconcile().await.unwrap();
    assert_eq!(done.merged, std::slice::from_ref(&key.0));
    assert_eq!(r.tracker.task(&key).status, Status::Done, "closed at once, not when the lease runs out");
}

#[tokio::test]
async fn reconcile_finishes_an_open_task_whose_pr_merged() {
    let mut r = rig();
    r.factory = r.factory.with_codehost(Arc::new(r.codehost.clone()));
    let key = r.tracker.add_task("TRAIL", "Add a greeting", "");
    r.harness.push(Role::Worker, Script::new(changes()));
    r.harness.push(Role::Reviewer, Script::new(request_changes("Add a test.")));
    r.factory.tick().await.unwrap();
    let pr = r.tracker.task(&key).run.pr.expect("a PR");
    // Review asked for changes and the task went back to the queue, unclaimed.
    r.tracker.set_status(&key, Status::Open);

    let head = CodeHost::head(&r.codehost, &pr).await.unwrap();
    r.codehost.merge(&pr, &head).await.unwrap();
    let done = r.factory.reconcile().await.unwrap();
    assert_eq!(done.merged, std::slice::from_ref(&key.0));
    assert_eq!(r.tracker.task(&key).status, Status::Done);
}

#[tokio::test]
async fn reconcile_asks_the_host_once_per_pr_in_review() {
    let mut r = rig();
    r.factory = r.factory.with_codehost(Arc::new(r.codehost.clone()));
    let mut keys = Vec::new();
    for title in ["Add a greeting", "Add a farewell"] {
        let key = r.tracker.add_task("TRAIL", title, "");
        r.harness.push(Role::Worker, Script::new(changes()));
        r.harness.push(Role::Reviewer, Script::new(approve()));
        r.factory.tick().await.unwrap();
        assert_eq!(r.tracker.task(&key).status, Status::InReview);
        keys.push(key);
    }

    let states = r.codehost.calls("pr_state");
    r.factory.reconcile().await.unwrap();
    assert_eq!(r.codehost.calls("pr_state") - states, keys.len(), "one pr_state per PR in review");
}
