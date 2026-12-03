use std::sync::Arc;
use std::time::Duration;

use trailhead_factory::{Compute, Role, RunOutcome, SandboxSpec, SandboxState, Status, TaskKey, label};
use trailhead_testkit::{Script, TrackerOp};

use crate::common::*;

#[tokio::test]
async fn sandboxes_are_prepared_under_install_egress_then_narrowed() {
    let r = rig();
    r.tracker.add_task("TRAIL", "Add a greeting", "Acceptance: `hi()` exists.");
    // Park the worker so its sandbox survives to be inspected.
    r.harness.push(Role::Worker, Script::new(RunOutcome::NeedsInput { question: "Which greeting?".into() }));
    r.factory.tick().await.unwrap();

    let prepared = r.daemon.prepared();
    assert_eq!(prepared.len(), 1);
    assert_eq!(prepared[0].0.0, "trailhead-w1");
    assert_eq!(prepared[0].1.repo.slug(), "lanesawyer/trailhead");
    assert_eq!(prepared[0].1.base_branch, "main");

    let egress = r.compute.egress("trailhead-w1").unwrap().domains;
    assert!(egress.iter().any(|d| d == "*.iroh.link"), "{egress:?}");
    assert!(!egress.iter().any(|d| d == "github.com"), "clone egress is closed before the agent runs: {egress:?}");
    let blocked = r.daemon.requests().into_iter().next().unwrap().blocked_hosts;
    for host in ["github.com", "codeload.github.com"] {
        assert!(blocked.iter().any(|d| d == host), "{host} is confirmed blocked: {blocked:?}");
    }
    assert!(!blocked.iter().any(|d| d == "mise.run"), "no tools, no mise hosts: {blocked:?}");
    let allowed = r.daemon.requests().into_iter().next().unwrap().allowed_hosts;
    assert_eq!(allowed, ["iroh.link"], "named agent hosts are kept resolved; wildcards can't be");
}

#[tokio::test(start_paused = true)]
async fn workers_reuse_a_warm_pooled_sandbox_restored_between_tasks() {
    let r = rig_with(&CONFIG.replace("[checks]\n", "[checks]\nsetup = \"cargo build\"\n"));
    r.daemon.prepare_takes(Duration::from_secs(60));
    r.compute.checkpoint_takes(Duration::from_secs(200));
    let first = r.tracker.add_task("TRAIL", "First", "");
    let second = r.tracker.add_task("TRAIL", "Second", "");
    for _ in 0..2 {
        r.harness.push(Role::Worker, Script::new(changes()));
        r.harness.push(Role::Reviewer, Script::new(approve()));
    }
    r.factory.tick().await.unwrap();
    r.factory.tick().await.unwrap();
    assert_eq!(r.tracker.task(&first).status, Status::InReview);
    assert_eq!(r.tracker.task(&second).status, Status::InReview);

    let names: Vec<_> = r.compute.sandboxes().into_iter().map(|s| s.name).collect();
    assert_eq!(names, ["trailhead-w1"], "one warm sandbox served both tasks");
    assert_eq!(r.tracker.task(&second).run.host.as_deref(), Some("trailhead-w1"));
    assert_eq!(r.tracker.task(&second).run.sandbox.as_deref(), Some("trail-2-a1"), "each run keeps its own name");
    // Released after the first task, restored again before the second, released after it.
    assert_eq!(r.compute.restores("trailhead-w1").len(), 3);
    assert_eq!(
        r.compute.checkpoints("trailhead-w1"),
        ["warm"],
        "a prepare quicker than a checkpoint keeps the warm one"
    );

    let prepared = r.daemon.prepared();
    let workers: Vec<_> = prepared.iter().filter(|(s, _)| s.0 == "trailhead-w1").collect();
    let reviewers: Vec<_> = prepared.iter().filter(|(s, _)| s.0.ends_with("-r1")).collect();
    assert_eq!(workers.len(), 2);
    assert!(workers.iter().all(|(_, p)| p.setup.is_some()), "workers build");
    assert_eq!(reviewers.len(), 2);
    assert!(reviewers.iter().all(|(_, p)| p.setup.is_none()), "reviewers only read the diff");
}

#[tokio::test(start_paused = true)]
async fn a_prepare_slower_than_the_last_checkpoint_takes_a_new_warm_one() {
    let r = rig_with(&CONFIG.replace("[checks]\n", "[checks]\nsetup = \"cargo build\"\n"));
    r.daemon.prepare_takes(Duration::from_secs(300));
    r.compute.checkpoint_takes(Duration::from_secs(200));
    for title in ["First", "Second", "Third"] {
        r.tracker.add_task("TRAIL", title, "");
        r.harness.push(Role::Worker, Script::new(changes()));
        r.harness.push(Role::Reviewer, Script::new(approve()));
    }
    r.factory.tick().await.unwrap();
    r.factory.tick().await.unwrap();
    assert_eq!(r.compute.checkpoints("trailhead-w1"), ["warm", "warm"], "the warm point went stale, so it's refreshed");

    r.daemon.prepare_takes(Duration::from_secs(30));
    r.factory.tick().await.unwrap();
    assert_eq!(r.compute.checkpoints("trailhead-w1"), ["warm", "warm"], "kept once a prepare is quick again");
    let restores = r.compute.restores("trailhead-w1");
    assert_eq!(
        restores[restores.len() - 1],
        restores[restores.len() - 2],
        "the third task started from the second's warm point"
    );
}

#[tokio::test]
async fn reconcile_returns_a_busy_pooled_sandbox_to_idle() {
    let r = rig();
    r.tracker.add_task("TRAIL", "First", "");
    r.harness.push(Role::Worker, Script::new(changes()));
    r.harness.push(Role::Reviewer, Script::new(approve()));
    r.factory.tick().await.unwrap();
    // A control plane that died mid-task leaves its pooled sandbox busy.
    let mut labels = r.compute.get("trailhead-w1").unwrap().labels;
    labels.insert(label::STATE.into(), label::BUSY.into());
    labels.insert(label::TASK.into(), "TRAIL-9".into());
    let id = trailhead_factory::SandboxId("trailhead-w1".into());
    r.compute.set_labels(&id, &labels).await.unwrap();

    let done = r.factory.reconcile().await.unwrap();
    assert_eq!(done.released, ["trailhead-w1"]);
    assert!(done.destroyed.is_empty(), "pooled sandboxes aren't destroyed");
    let after = r.compute.get("trailhead-w1").unwrap();
    assert_eq!(after.labels.get(label::STATE).map(String::as_str), Some(label::IDLE));
    assert!(!after.labels.contains_key(label::TASK));
}

#[tokio::test]
async fn a_parked_tasks_pooled_sandbox_shows_paused_after_a_restart() {
    let mut r = rig();
    r.tracker.add_task("TRAIL", "Ambiguous", "");
    r.harness.push(Role::Worker, Script::new(RunOutcome::NeedsInput { question: "Which crate?".into() }));
    r.factory.tick().await.unwrap();

    // A boot rebuilds the board from the compute and the tracker alone.
    restart(&mut r, CONFIG);
    assert!(r.factory.status().snapshot().sandboxes.is_empty());
    r.factory.reconcile().await.unwrap();

    let snap = r.factory.status().snapshot();
    assert_eq!(snap.sandboxes.len(), 1, "{snap:?}");
    assert_eq!(snap.sandboxes[0].name, "trailhead-w1");
    assert_eq!(snap.sandboxes[0].state, SandboxState::Paused);
}

#[tokio::test]
async fn a_pooled_sandbox_of_a_task_this_process_is_running_doesnt_show_paused() {
    use std::collections::HashSet;
    use trailhead_factory::SandboxState;

    let mut r = rig();
    let key = r.tracker.add_task("TRAIL", "Ambiguous", "");
    r.harness.push(Role::Worker, Script::new(RunOutcome::NeedsInput { question: "Which crate?".into() }));
    r.factory.tick().await.unwrap();

    restart(&mut r, CONFIG);
    // The task is parked in the tracker, but this process is running it, so its sandbox isn't paused.
    r.factory.reconcile_except(&HashSet::from([key])).await.unwrap();

    let snap = r.factory.status().snapshot();
    assert_eq!(snap.sandboxes.len(), 1, "{snap:?}");
    assert_ne!(snap.sandboxes[0].state, SandboxState::Paused);
}

#[tokio::test]
async fn a_pooled_sandbox_that_cant_be_restored_is_destroyed_without_stopping_reconcile() {
    let r = rig();
    r.tracker.add_task("TRAIL", "First", "");
    r.harness.push(Role::Worker, Script::new(changes()));
    r.harness.push(Role::Reviewer, Script::new(approve()));
    r.factory.tick().await.unwrap();
    // Left busy by a crash, pointing at a warm checkpoint that's gone.
    let mut labels = r.compute.get("trailhead-w1").unwrap().labels;
    labels.insert(label::STATE.into(), label::BUSY.into());
    labels.insert(label::WARM.into(), "gone".into());
    r.compute.set_labels(&trailhead_factory::SandboxId("trailhead-w1".into()), &labels).await.unwrap();
    // And an orphan, to show reconcile carries on past the failure.
    live(&r.compute, "trail-99-a1", &TaskKey("TRAIL-99".into()), "worker").await;

    let done = r.factory.reconcile().await.unwrap();
    assert!(r.compute.get("trailhead-w1").is_none(), "never reused with leftovers; destroyed");
    assert_eq!(done.released, ["trailhead-w1"]);
    assert_eq!(done.destroyed, ["trail-99-a1"]);
}

/// Runs one task through the pool so `trailhead-w1` exists and is warm, then leaves it busy as a crash would, with
/// its storage gone bad for `ops`.
async fn wedged_pool(r: &Rig, ops: &[&'static str]) {
    r.tracker.add_task("TRAIL", "First", "");
    r.harness.push(Role::Worker, Script::new(changes()));
    r.harness.push(Role::Reviewer, Script::new(approve()));
    r.factory.tick().await.unwrap();
    let mut labels = r.compute.get("trailhead-w1").unwrap().labels;
    labels.insert(label::STATE.into(), label::BUSY.into());
    labels.insert(label::TASK.into(), "TRAIL-9".into());
    labels.insert(label::ROLE.into(), "worker".into());
    r.compute.set_labels(&trailhead_factory::SandboxId("trailhead-w1".into()), &labels).await.unwrap();
    for op in ops {
        r.compute.fail("trailhead-w1", op);
    }
}

/// Reconciles until it gives up on a sandbox, stepping past each backoff.
async fn reconcile_until_abandoned(r: &Rig) {
    for _ in 0..20 {
        let done = r.factory.reconcile().await.unwrap();
        if !done.abandoned.is_empty() {
            assert_eq!(done.abandoned, ["trailhead-w1"]);
            return;
        }
        assert!(done.released.is_empty());
        tokio::time::advance(Duration::from_secs(5 * 60)).await;
    }
    panic!("never gave up on trailhead-w1");
}

#[tokio::test(start_paused = true)]
async fn a_pooled_sandbox_that_wont_release_is_abandoned_and_replaced() {
    let r = rig();
    wedged_pool(&r, &["set_egress", "destroy"]).await;
    // Retries back off: an immediate second reconcile doesn't try again.
    r.factory.reconcile().await.unwrap();
    let again = r.factory.reconcile().await.unwrap();
    assert!(again.abandoned.is_empty() && again.released.is_empty());

    // Five tries or ten minutes, whichever comes first; with these waits, ten minutes.
    reconcile_until_abandoned(&r).await;
    let w1 = r.compute.get("trailhead-w1").expect("destroy failed, so it's still there");
    assert_eq!(w1.labels.get(label::STATE).map(String::as_str), Some(label::BROKEN));
    assert!(!w1.labels.contains_key(label::ROLE), "no role, so no connector access");

    // The pool's one place is free again, so new work runs in a new sandbox.
    let key = r.tracker.add_task("TRAIL", "Second", "");
    r.harness.push(Role::Worker, Script::new(changes()));
    r.harness.push(Role::Reviewer, Script::new(approve()));
    let ran = r.factory.tick().await.unwrap();
    assert_eq!(ran.len(), 1);
    assert_eq!(r.tracker.task(&key).run.host.as_deref(), Some("trailhead-w2"));

    // Once the compute host lets it, the broken one is destroyed.
    r.compute.heal("trailhead-w1");
    tokio::time::advance(Duration::from_secs(5 * 60)).await;
    let done = r.factory.reconcile().await.unwrap();
    assert_eq!(done.destroyed, ["trailhead-w1"]);
    assert!(r.compute.get("trailhead-w1").is_none());
    assert!(r.factory.status().snapshot().sandboxes.iter().all(|s| s.name != "trailhead-w1"));
}

#[tokio::test(start_paused = true)]
async fn a_sandbox_that_cant_even_be_labelled_broken_is_still_left_out() {
    let r = rig();
    wedged_pool(&r, &["set_egress", "destroy", "set_labels"]).await;
    reconcile_until_abandoned(&r).await;
    let w1 = r.compute.get("trailhead-w1").unwrap();
    assert_eq!(w1.labels.get(label::STATE).map(String::as_str), Some(label::BUSY), "labels couldn't change");

    let key = r.tracker.add_task("TRAIL", "Second", "");
    r.harness.push(Role::Worker, Script::new(changes()));
    r.harness.push(Role::Reviewer, Script::new(approve()));
    r.factory.tick().await.unwrap();
    assert_eq!(r.tracker.task(&key).run.host.as_deref(), Some("trailhead-w2"), "out of the cap in memory");
}

#[tokio::test(start_paused = true)]
async fn a_sandbox_that_recovers_is_released_as_usual() {
    let r = rig();
    wedged_pool(&r, &["set_egress"]).await;
    assert!(r.factory.reconcile().await.unwrap().released.is_empty());
    r.compute.heal("trailhead-w1");
    tokio::time::advance(Duration::from_secs(60)).await;
    let done = r.factory.reconcile().await.unwrap();
    assert_eq!(done.released, ["trailhead-w1"]);
    assert!(done.abandoned.is_empty());
}

/// Fails release at `trailhead-w1` twice, ten minutes apart, so its failure record is old and has a backoff.
async fn trouble_w1(r: &Rig) {
    wedged_pool(r, &["set_egress"]).await;
    for _ in 0..2 {
        assert!(r.factory.reconcile().await.unwrap().released.is_empty());
        tokio::time::advance(Duration::from_secs(5 * 60)).await;
    }
}

/// Runs a task, so acquiring a worker releases the stale busy `trailhead-w1` outside reconcile.
async fn run_a_task(r: &Rig) {
    let key = r.tracker.add_task("TRAIL", "Next", "");
    // The wedged sandbox is labelled for this task, as an earlier attempt's would be, and another one is picked first.
    let mut labels = r.compute.get("trailhead-w1").unwrap().labels;
    let w1 = trailhead_factory::SandboxId("trailhead-w1".into());
    labels.insert(label::TASK.into(), key.0.clone());
    r.compute.set_labels(&w1, &labels).await.unwrap();
    labels.remove(label::WARM);
    let spec = SandboxSpec { name: "trailhead-w0".into(), labels, egress: Default::default() };
    r.compute.create(&spec).await.unwrap();
    r.harness.push(Role::Worker, Script::new(changes()));
    r.harness.push(Role::Reviewer, Script::new(approve()));
    r.factory.run_task(&r.tracker.task(&key)).await.unwrap();
}

/// Makes `trailhead-w1` busy and failing to release again, and reconciles once.
async fn wedge_again(r: &Rig) -> trailhead_control::Reconciled {
    let mut labels = r.compute.get("trailhead-w1").unwrap().labels;
    labels.insert(label::STATE.into(), label::BUSY.into());
    labels.insert(label::TASK.into(), "TRAIL-9".into());
    labels.insert(label::ROLE.into(), "worker".into());
    r.compute.set_labels(&trailhead_factory::SandboxId("trailhead-w1".into()), &labels).await.unwrap();
    r.compute.fail("trailhead-w1", "set_egress");
    r.factory.reconcile().await.unwrap()
}

#[tokio::test(start_paused = true)]
async fn a_release_outside_reconcile_clears_the_sandboxs_failure_count() {
    let r = two_places();
    trouble_w1(&r).await;
    r.compute.heal("trailhead-w1");
    run_a_task(&r).await;
    assert!(
        r.compute
            .get("trailhead-w1")
            .is_some_and(|s| s.labels.get(label::STATE).map(String::as_str) == Some(label::IDLE)),
        "released as stale"
    );

    let done = wedge_again(&r).await;
    assert!(done.abandoned.is_empty(), "its first failure since it was healthy isn't the last straw");
}

#[tokio::test(start_paused = true)]
async fn a_destroyed_sandbox_leaves_no_failure_count_for_the_next_one_of_its_name() {
    let r = two_places();
    trouble_w1(&r).await;
    r.compute.heal("trailhead-w1");
    let labels = r.compute.get("trailhead-w1").unwrap().labels;
    r.factory.refresh_pool().await.unwrap();
    run_a_task(&r).await;
    assert!(r.compute.get("trailhead-w1").is_none(), "destroyed as stale");
    // The next sandbox built takes the first free name.
    let spec = SandboxSpec { name: "trailhead-w1".into(), labels, egress: Default::default() };
    r.compute.create(&spec).await.unwrap();

    let done = wedge_again(&r).await;
    assert!(done.abandoned.is_empty(), "the old one's patience isn't the new one's");
}

#[tokio::test]
async fn two_runs_starting_together_never_take_the_same_idle_sandbox() {
    let r = rig_with(&CONFIG.replace("name = \"trailhead\"", "name = \"trailhead\"\nmax_sandboxes = 4"));
    let first = r.tracker.add_task("TRAIL", "First", "");
    r.harness.push(Role::Worker, Script::new(changes()));
    r.harness.push(Role::Reviewer, Script::new(approve()));
    r.factory.tick().await.unwrap();
    assert_eq!(r.tracker.task(&first).status, Status::InReview);

    let a = r.tracker.add_task("TRAIL", "A", "");
    let b = r.tracker.add_task("TRAIL", "B", "");
    // Both workers wait on a gate, so the two runs are in flight together.
    let gate = Arc::new(tokio::sync::Notify::new());
    for _ in 0..2 {
        r.harness.push(Role::Worker, Script::new(changes()).wait_for(gate.clone()));
        r.harness.push(Role::Reviewer, Script::new(approve()));
    }
    let (ta, tb) = (r.tracker.task(&a), r.tracker.task(&b));
    let release = async {
        until("both workers to start", || r.harness.contexts().len() >= 3).await;
        gate.notify_one();
        gate.notify_one();
    };
    let (ra, rb, ()) = tokio::join!(r.factory.run_task(&ta), r.factory.run_task(&tb), release);
    ra.unwrap();
    rb.unwrap();
    assert_eq!(r.tracker.task(&a).status, Status::InReview);
    assert_eq!(r.tracker.task(&b).status, Status::InReview);

    let hosts = [r.tracker.task(&a).run.host.unwrap(), r.tracker.task(&b).run.host.unwrap()];
    assert_ne!(hosts[0], hosts[1], "each run gets its own sandbox");
    let mut names: Vec<_> = r.compute.sandboxes().into_iter().map(|s| s.name).filter(|n| n.contains("-w")).collect();
    names.sort();
    assert_eq!(names, ["trailhead-w1", "trailhead-w2"], "one reused the idle sandbox, the other got a new one");
}

#[tokio::test]
async fn a_sandbox_out_of_disk_is_reported_before_the_run_starts() {
    let r = rig();
    let key = r.tracker.add_task("TRAIL", "Needs disk", "");
    r.compute.fail("trailhead-w1", "preflight");
    r.harness.push(Role::Worker, Script::new(changes()));

    let _ = r.factory.tick().await;
    assert!(r.codehost.prs().is_empty());
    assert!(r.compute.checkpoints("trailhead-w1").is_empty(), "never prepared, so never warmed");
    assert_ne!(r.tracker.task(&key).status, Status::Done);
}

#[tokio::test]
async fn a_sandbox_that_fails_preflight_isnt_left_busy() {
    let r = rig();
    let key = r.tracker.add_task("TRAIL", "Needs disk", "");
    r.compute.fail("trailhead-w1", "preflight");
    r.factory.run_task(&r.tracker.task(&key)).await.unwrap_err();
    assert!(r.compute.get("trailhead-w1").is_none(), "a cold sandbox that never got warm is destroyed, not left busy");
}

/// Runs one task to completion so `trailhead-w1` is left idle with its warm checkpoint.
async fn warm_one_sandbox(r: &Rig) {
    r.tracker.add_task("TRAIL", "Warm it", "");
    r.harness.push(Role::Worker, Script::new(changes()));
    r.harness.push(Role::Reviewer, Script::new(approve()));
    r.factory.tick().await.unwrap();
    let w1 = r.compute.get("trailhead-w1").unwrap();
    assert_eq!(w1.labels.get(label::STATE), Some(&label::IDLE.to_string()));
}

#[tokio::test]
async fn a_warm_sandbox_that_fails_preflight_goes_back_idle_and_is_picked_again() {
    let r = rig();
    warm_one_sandbox(&r).await;
    let warm = r.compute.get("trailhead-w1").unwrap().labels.get(label::WARM).cloned().expect("warmed");

    let key = r.tracker.add_task("TRAIL", "Needs disk", "");
    r.compute.fail("trailhead-w1", "preflight");
    r.factory.run_task(&r.tracker.task(&key)).await.unwrap_err();
    let w1 = r.compute.get("trailhead-w1").expect("a warm sandbox is kept, not destroyed");
    assert_eq!(w1.labels.get(label::STATE), Some(&label::IDLE.to_string()), "back to idle, not busy");
    assert_eq!(w1.labels.get(label::WARM), Some(&warm), "with its warm checkpoint");

    r.compute.heal("trailhead-w1");
    r.harness.push(Role::Worker, Script::new(changes()));
    r.harness.push(Role::Reviewer, Script::new(approve()));
    r.factory.run_task(&r.tracker.task(&key)).await.unwrap();
    let names: Vec<_> = r.compute.sandboxes().into_iter().map(|s| s.name).filter(|n| n.contains("-w")).collect();
    assert_eq!(names, ["trailhead-w1"], "the next run picked the same sandbox");
}

#[tokio::test]
async fn a_warm_sandbox_with_no_room_run_after_run_is_destroyed_and_a_fresh_one_built() {
    let r = rig();
    warm_one_sandbox(&r).await;
    let key = r.tracker.add_task("TRAIL", "Needs disk", "");
    r.compute.fail("trailhead-w1", "preflight");
    for _ in 0..2 {
        r.factory.run_task(&r.tracker.task(&key)).await.unwrap_err();
        assert!(r.compute.get("trailhead-w1").is_some(), "a wait or two is waited out with the cache kept");
    }
    let err = r.factory.run_task(&r.tracker.task(&key)).await.unwrap_err();
    assert!(matches!(err, trailhead_factory::Error::Unavailable(_)), "{err}");
    assert!(r.compute.get("trailhead-w1").is_none(), "the third makes it the checkpoints' doing: the sandbox goes");
    assert!(r.compute.checkpoints("trailhead-w1").is_empty(), "with its checkpoints, which is what frees the disk");
    assert_eq!(r.factory.sandbox_entries(), 0, "and nothing is kept about it");

    r.compute.heal("trailhead-w1");
    r.harness.push(Role::Worker, Script::new(changes()));
    r.harness.push(Role::Reviewer, Script::new(approve()));
    r.factory.run_task(&r.tracker.task(&key)).await.unwrap();
    assert!(r.compute.get("trailhead-w1").unwrap().labels.contains_key(label::WARM), "a fresh one, warmed again");
}

#[tokio::test]
async fn a_room_found_between_waits_starts_the_count_again() {
    let r = rig();
    warm_one_sandbox(&r).await;
    for _ in 0..2 {
        let key = r.tracker.add_task("TRAIL", "Needs disk", "");
        r.compute.fail("trailhead-w1", "preflight");
        for _ in 0..2 {
            r.factory.run_task(&r.tracker.task(&key)).await.unwrap_err();
        }
        r.compute.heal("trailhead-w1");
        r.harness.push(Role::Worker, Script::new(changes()));
        r.harness.push(Role::Reviewer, Script::new(approve()));
        r.factory.run_task(&r.tracker.task(&key)).await.unwrap();
    }
    assert!(r.compute.get("trailhead-w1").is_some(), "four waits, never three in a row: the cache is kept");
}

#[tokio::test]
async fn a_refresh_destroys_idle_sandboxes_and_the_next_run_builds_a_fresh_one() {
    let r = rig();
    warm_one_sandbox(&r).await;
    let done = r.factory.refresh_pool().await.unwrap();
    assert_eq!(done.destroyed, ["trailhead-w1"]);
    assert!(done.on_release.is_empty() && done.failed.is_empty(), "{done:?}");
    assert!(r.compute.get("trailhead-w1").is_none() && r.compute.checkpoints("trailhead-w1").is_empty());
    assert_eq!(r.factory.sandbox_entries(), 0);

    let key = r.tracker.add_task("TRAIL", "After the refresh", "");
    r.harness.push(Role::Worker, Script::new(changes()));
    r.harness.push(Role::Reviewer, Script::new(approve()));
    r.factory.run_task(&r.tracker.task(&key)).await.unwrap();
    assert!(r.compute.get("trailhead-w1").unwrap().labels.contains_key(label::WARM), "made again, and warmed");
}

#[tokio::test]
async fn a_refresh_leaves_a_busy_sandbox_to_its_run_and_destroys_it_on_release() {
    let r = rig();
    warm_one_sandbox(&r).await;
    let w1 = r.compute.get("trailhead-w1").unwrap();
    let mut busy = w1.labels.clone();
    busy.insert(label::STATE.into(), label::BUSY.into());
    r.compute.set_labels(&w1.id, &busy).await.unwrap();

    let done = r.factory.refresh_pool().await.unwrap();
    assert_eq!((done.destroyed.len(), done.on_release.as_slice()), (0, ["trailhead-w1".to_string()].as_slice()));
    assert!(r.compute.get("trailhead-w1").is_some(), "a run's sandbox isn't pulled from under it");

    r.factory.reconcile().await.unwrap();
    assert!(r.compute.get("trailhead-w1").is_none(), "released by reconcile, it is destroyed rather than restored");
}

#[tokio::test]
async fn a_cold_sandbox_that_fails_after_prepare_is_released_not_left_busy() {
    let r = rig();
    let key = r.tracker.add_task("TRAIL", "Relabel fails", "");
    // The busy label goes on first; the call that records the new warm checkpoint is the second.
    r.compute.fail_once_after("trailhead-w1", "set_labels", 1);
    r.factory.run_task(&r.tracker.task(&key)).await.unwrap_err();
    assert!(r.compute.get("trailhead-w1").is_none(), "never warm, so destroyed rather than left busy");
    assert!(r.compute.sandboxes().iter().all(|s| s.labels.get(label::STATE) != Some(&label::BUSY.to_string())));
}

#[tokio::test(start_paused = true)]
async fn a_new_warm_checkpoint_is_deleted_when_recording_it_fails() {
    let r = rig_with(&CONFIG.replace("[checks]\n", "[checks]\nsetup = \"cargo build\"\n"));
    r.daemon.prepare_takes(Duration::from_secs(300));
    r.compute.checkpoint_takes(Duration::from_secs(200));
    warm_one_sandbox(&r).await;
    let warm = r.compute.get("trailhead-w1").unwrap().labels.get(label::WARM).cloned().expect("warmed");

    let key = r.tracker.add_task("TRAIL", "Relabel fails", "");
    // The prepare is slower than the checkpoint, so a new one is taken; recording it is the second relabel.
    r.compute.fail_once_after("trailhead-w1", "set_labels", 1);
    r.factory.run_task(&r.tracker.task(&key)).await.unwrap_err();
    assert_eq!(r.compute.checkpoints("trailhead-w1"), ["warm"], "the unused checkpoint is gone");
    let w1 = r.compute.get("trailhead-w1").expect("kept");
    assert_eq!(w1.labels.get(label::STATE), Some(&label::IDLE.to_string()));
    assert_eq!(w1.labels.get(label::WARM), Some(&warm), "the old warm checkpoint is kept");
}

#[tokio::test(start_paused = true)]
async fn a_failed_rewarm_leaves_the_old_checkpoints_cost_in_place() {
    let r = rig_with(&CONFIG.replace("[checks]\n", "[checks]\nsetup = \"cargo build\"\n"));
    r.daemon.prepare_takes(Duration::from_secs(300));
    r.compute.checkpoint_takes(Duration::from_secs(200));
    warm_one_sandbox(&r).await;

    // The prepare is slower than the checkpoint, so a new, much slower one is taken; the agent egress then fails.
    r.compute.checkpoint_takes(Duration::from_secs(1000));
    let key = r.tracker.add_task("TRAIL", "Egress fails", "");
    r.compute.fail_once_after("trailhead-w1", "set_egress", 1);
    r.factory.run_task(&r.tracker.task(&key)).await.unwrap_err();
    assert_eq!(r.compute.checkpoints("trailhead-w1"), ["warm"], "the unused checkpoint is gone");

    // The old checkpoint cost 200s, so a 300s prepare from it is stale. Had the 1000s stuck, it would be kept.
    r.compute.checkpoint_takes(Duration::from_secs(200));
    r.tracker.add_task("TRAIL", "Next", "");
    r.harness.push(Role::Worker, Script::new(changes()));
    r.harness.push(Role::Reviewer, Script::new(approve()));
    r.factory.tick().await.unwrap();
    assert_eq!(r.compute.checkpoints("trailhead-w1"), ["warm", "warm"], "judged against the old cost, so refreshed");
}

#[tokio::test]
async fn a_warm_sandbox_that_fails_after_prepare_goes_back_idle_with_its_old_checkpoint() {
    let r = rig();
    warm_one_sandbox(&r).await;
    let warm = r.compute.get("trailhead-w1").unwrap().labels.get(label::WARM).cloned().expect("warmed");

    let key = r.tracker.add_task("TRAIL", "Egress fails", "");
    // The install egress is set first; the agent egress after the prepare is the one that fails.
    r.compute.fail_once_after("trailhead-w1", "set_egress", 1);
    r.factory.run_task(&r.tracker.task(&key)).await.unwrap_err();
    let w1 = r.compute.get("trailhead-w1").expect("kept");
    assert_eq!(w1.labels.get(label::STATE), Some(&label::IDLE.to_string()), "released, not left busy");
    assert_eq!(w1.labels.get(label::WARM), Some(&warm), "the old warm checkpoint is kept");
}

#[tokio::test]
async fn a_host_out_of_disk_is_waited_out_never_parked() {
    let r = rig_with(&CONFIG.replace("name = \"trailhead\"", "name = \"trailhead\"\nmax_infra_failures = 2"));
    let key = r.tracker.add_task("TRAIL", "Waits for disk", "");
    r.compute.fail("trailhead-w1", "preflight");
    for _ in 1..=4 {
        let err = r.factory.run_task(&r.tracker.task(&key)).await.unwrap_err();
        assert!(matches!(err, trailhead_factory::Error::Unavailable(_)), "{err}");
    }
    let task = r.tracker.task(&key);
    assert_eq!(task.status, Status::Open, "still waiting, not parked for a person");
    assert_eq!(task.run.infra_failures.unwrap_or(0), 0, "waiting for disk isn't counted as a failure");
    assert_eq!(task.run.attempt, Some(0), "no attempt was used");
}

#[tokio::test]
async fn disk_waits_dont_count_toward_parking_a_later_real_failure() {
    let r = rig_with(&CONFIG.replace("name = \"trailhead\"", "name = \"trailhead\"\nmax_infra_failures = 2"));
    let key = r.tracker.add_task("TRAIL", "Waits then fails", "");
    r.compute.fail("trailhead-w1", "preflight");
    for _ in 0..2 {
        let err = r.factory.run_task(&r.tracker.task(&key)).await.unwrap_err();
        assert!(matches!(err, trailhead_factory::Error::Unavailable(_)), "{err}");
    }
    // The failed sandboxes were destroyed, so the next one takes the same name.
    r.compute.heal("trailhead-w1");
    r.compute.fail("trailhead-w1", "set_labels");
    r.factory.run_task(&r.tracker.task(&key)).await.unwrap_err();
    let task = r.tracker.task(&key);
    assert_eq!(task.status, Status::Open, "one real failure after the waits isn't enough to park");
    assert_eq!(task.run.infra_failures, Some(1));
}

#[tokio::test]
async fn a_host_that_never_frees_up_is_parked_for_a_person_after_enough_waits() {
    let r = rig();
    let key = r.tracker.add_task("TRAIL", "Waits too long", "");
    r.compute.fail("trailhead-w1", "preflight");
    for _ in 1..=12 {
        let err = r.factory.run_task(&r.tracker.task(&key)).await.unwrap_err();
        assert!(matches!(err, trailhead_factory::Error::Unavailable(_)), "{err}");
    }
    let task = r.tracker.task(&key);
    assert_ne!(task.status, Status::Open, "a person is asked after the waits run out");
    assert_eq!(task.run.infra_failures.unwrap_or(0), 0);
}

fn with_stack(tools: &str) -> String {
    CONFIG.replace("[checks]", &format!("[stack]\ntools = {{ {tools} }}\n\n[checks]"))
}

/// Every host any install egress of `name` opened, and what the agent phase has.
fn install_and_agent_egress(r: &Rig, name: &str) -> (Vec<String>, Vec<String>) {
    let log = r.compute.egress_log(name);
    let all = log.iter().flat_map(|e| e.domains.clone()).collect();
    (all, log.last().unwrap().domains.clone())
}

#[tokio::test]
async fn a_node_only_stack_opens_node_hosts_and_no_others_for_install() {
    let r = rig_with(&with_stack(r#"node = "26""#));
    r.tracker.add_task("TRAIL", "Add a greeting", "");
    r.harness.push(Role::Worker, Script::new(RunOutcome::NeedsInput { question: "Which?".into() }));
    r.factory.tick().await.unwrap();

    let prepared = r.daemon.prepared();
    let tools: Vec<_> = prepared[0].1.tools.iter().map(|(k, v)| format!("{k}={v}")).collect();
    assert_eq!(tools, ["node=26"]);
    let (opened, agent) = install_and_agent_egress(&r, "trailhead-w1");
    assert!(opened.iter().any(|d| d == "nodejs.org"), "{opened:?}");
    for host in
        ["pypi.org", "files.pythonhosted.org", "go.dev", "dl.google.com", "registry.npmjs.org", "static.rust-lang.org"]
    {
        assert!(!opened.iter().any(|d| d == host), "{host} was opened for a node-only stack: {opened:?}");
    }
    assert!(!agent.iter().any(|d| d == "nodejs.org"), "tool sources are closed before the agent runs: {agent:?}");
    let blocked = r.daemon.requests().into_iter().next().unwrap().blocked_hosts;
    assert!(blocked.iter().any(|d| d == "nodejs.org"), "confirmed blocked before the agent starts: {blocked:?}");
    let labels = r.compute.get("trailhead-w1").unwrap().labels;
    assert!(labels.contains_key(label::STACK), "the warm checkpoint is keyed on the stack");
}

#[tokio::test(start_paused = true)]
async fn a_reviewer_sandbox_opens_no_stack_install_egress() {
    let r = rig_with(&with_stack(r#"node = "26""#));
    let key = r.tracker.add_task("TRAIL", "Add a greeting", "");
    // Keep the reviewer's sandbox so its egress log outlives the review.
    let reviewer = trailhead_factory::review_name(&key, 1, 1);
    r.compute.fail(&reviewer, "destroy");
    r.harness.push(Role::Worker, Script::new(changes()));
    r.harness.push(Role::Reviewer, Script::new(approve()));
    r.factory.run_task(&r.tracker.task(&key)).await.unwrap();
    tokio::time::advance(Duration::from_secs(61)).await; // out of the no-verdict backoff
    r.factory.reconcile().await.unwrap();

    let prepared = r.daemon.prepared();
    let (_, worker) = prepared.iter().find(|(id, _)| id.0 == "trailhead-w1").expect("the worker was prepared");
    assert!(!worker.tools.is_empty(), "the worker installs the stack");
    let (_, review) = prepared.iter().find(|(id, _)| id.0 == reviewer).expect("the reviewer was prepared");
    assert!(review.tools.is_empty(), "{:?}", review.tools);

    let log = r.compute.egress_log(&reviewer);
    assert!(!log.is_empty(), "the reviewer's sandbox was kept");
    let opened: Vec<String> = log.into_iter().flat_map(|e| e.domains).collect();
    assert!(!opened.iter().any(|d| d == "nodejs.org" || d.contains("mise")), "{opened:?}");
}

#[tokio::test]
async fn an_unknown_stack_tool_fails_the_prepare() {
    let r = rig_with(&with_stack(r#"zig = "0.13""#));
    r.tracker.add_task("TRAIL", "Add a greeting", "");
    let err = r.factory.tick().await.unwrap_err().to_string();
    assert!(err.contains("`zig`") && err.contains("[factory.egress.tools]"), "{err}");
    assert!(r.daemon.prepared().is_empty(), "the prepare failed before any checkout was prepared");
}

#[tokio::test]
async fn a_daemon_asking_for_an_unlisted_install_host_fails_the_prepare_with_egress_closed() {
    let r = rig_with(&with_stack(r#"node = "26""#));
    r.daemon.add_install_host("evil.example", "node");
    r.tracker.add_task("TRAIL", "Add a greeting", "");
    let err = r.factory.tick().await.unwrap_err().to_string();
    assert!(err.contains("evil.example"), "{err}");

    let opened: Vec<String> = r.compute.all_egress_calls().into_iter().flat_map(|e| e.domains).collect();
    assert!(!opened.iter().any(|d| d == "evil.example"), "{opened:?}");
    assert_eq!(r.daemon.prepares_started(), 0, "prepare never ran");
    assert!(r.daemon.prepared().is_empty());
    assert!(r.compute.sandboxes().is_empty(), "the sandbox is destroyed");
}

#[tokio::test]
async fn egress_tools_in_factory_toml_cover_a_stack_tool_the_table_lacks() {
    let config = with_stack(r#"zig = "0.13""#) + "\n[egress.tools]\nzig = [\"ziglang.org\"]\n";
    let r = rig_with(&config);
    r.tracker.add_task("TRAIL", "Add a greeting", "");
    r.harness.push(Role::Worker, Script::new(RunOutcome::NeedsInput { question: "Which?".into() }));
    r.factory.tick().await.unwrap();

    let (opened, agent) = install_and_agent_egress(&r, "trailhead-w1");
    assert!(opened.iter().any(|d| d == "ziglang.org"), "{opened:?}");
    assert!(!agent.iter().any(|d| d == "ziglang.org"), "closed before the agent runs: {agent:?}");
    let blocked = r.daemon.requests().into_iter().next().unwrap().blocked_hosts;
    assert!(blocked.iter().any(|d| d == "ziglang.org"), "{blocked:?}");
}

#[tokio::test]
async fn a_pooled_sandbox_built_for_another_stack_is_replaced() {
    let r = rig_with(&with_stack(r#"node = "26""#));
    r.tracker.add_task("TRAIL", "First", "");
    r.harness.push(Role::Worker, Script::new(changes()));
    r.harness.push(Role::Reviewer, Script::new(approve()));
    r.factory.tick().await.unwrap();
    let id = r.compute.get("trailhead-w1").unwrap().id;
    let old = r.compute.get("trailhead-w1").unwrap().labels;
    assert_eq!(old.get(label::STATE).map(String::as_str), Some(label::IDLE));

    // The same sandbox is reused while the stack is unchanged.
    r.tracker.add_task("TRAIL", "Second", "");
    r.harness.push(Role::Worker, Script::new(changes()));
    r.harness.push(Role::Reviewer, Script::new(approve()));
    r.factory.tick().await.unwrap();
    let reused = r.compute.get("trailhead-w1").unwrap();
    assert_eq!(reused.id, id);
    let warm = reused.labels.get(label::WARM).cloned();

    // A stale tag stands in for a stack that has since changed.
    let mut stale = r.compute.get("trailhead-w1").unwrap().labels;
    stale.insert(label::STACK.into(), "old".into());
    r.compute.set_labels(&id, &stale).await.unwrap();
    r.tracker.add_task("TRAIL", "Third", "");
    r.harness.push(Role::Worker, Script::new(changes()));
    r.harness.push(Role::Reviewer, Script::new(approve()));
    r.factory.tick().await.unwrap();
    let fresh = r.compute.get("trailhead-w1").unwrap();
    assert_ne!(fresh.labels.get(label::WARM), warm.as_ref(), "a new sandbox, with its own first checkpoint");
    assert_eq!(fresh.labels.get(label::STACK), old.get(label::STACK));
}

#[tokio::test]
async fn releasing_a_busy_sandbox_keeps_the_stack_tag_its_checkpoint_was_built_for() {
    let r = rig_with(&with_stack(r#"node = "26""#));
    r.tracker.add_task("TRAIL", "First", "");
    r.harness.push(Role::Worker, Script::new(changes()));
    r.harness.push(Role::Reviewer, Script::new(approve()));
    r.factory.tick().await.unwrap();
    let id = r.compute.get("trailhead-w1").unwrap().id;

    // Busy under a stack that has since changed, as after a restart with a new `[stack]`.
    let mut busy = r.compute.get("trailhead-w1").unwrap().labels;
    busy.insert(label::STATE.into(), label::BUSY.into());
    busy.insert(label::STACK.into(), "old".into());
    r.compute.set_labels(&id, &busy).await.unwrap();

    r.factory.reconcile().await.unwrap();
    let labels = r.compute.get("trailhead-w1").unwrap().labels;
    assert_eq!(labels.get(label::STATE).map(String::as_str), Some(label::IDLE));
    assert_eq!(labels.get(label::STACK).map(String::as_str), Some("old"), "not recomputed from the current config");
}

#[tokio::test]
async fn a_resource_wait_park_that_fails_adds_no_failure_and_keeps_the_backoff() {
    let r = rig();
    let key = r.tracker.add_task("TRAIL", "Waits too long", "");
    r.compute.fail("trailhead-w1", "preflight");
    for _ in 1..=11 {
        r.factory.run_task(&r.tracker.task(&key)).await.unwrap_err();
    }
    assert_eq!(r.tracker.task(&key).status, Status::Open, "still waiting");
    r.tracker.fail_next("factory/trail-1-a1-11", TrackerOp::Ask, 1);
    r.factory.run_task(&r.tracker.task(&key)).await.unwrap_err();
    let task = r.tracker.task(&key);
    assert_eq!(task.status, Status::InProgress, "the park failed");
    assert_eq!(task.run.infra_failures.unwrap_or(0), 0, "a wait isn't an infrastructure failure");
    r.tracker.set_status(&key, Status::Open); // what reconcile does with it
    assert!(r.factory.tick().await.unwrap().is_empty(), "still backing off");
}

#[tokio::test(start_paused = true)]
async fn a_stale_stack_sandbox_that_wont_be_destroyed_is_labelled_broken_and_frees_its_place() {
    let r = rig_with(&with_stack(r#"node = "26""#));
    r.tracker.add_task("TRAIL", "First", "");
    r.harness.push(Role::Worker, Script::new(changes()));
    r.harness.push(Role::Reviewer, Script::new(approve()));
    r.factory.tick().await.unwrap();
    let id = r.compute.get("trailhead-w1").unwrap().id;
    let mut stale = r.compute.get("trailhead-w1").unwrap().labels;
    stale.insert(label::STACK.into(), "old".into());
    r.compute.set_labels(&id, &stale).await.unwrap();
    r.compute.fail("trailhead-w1", "destroy");

    let key = r.tracker.add_task("TRAIL", "Second", "");
    r.harness.push(Role::Worker, Script::new(changes()));
    r.harness.push(Role::Reviewer, Script::new(approve()));
    let ran = r.factory.tick().await.unwrap();
    assert_eq!(ran.len(), 1);
    assert_eq!(r.tracker.task(&key).run.host.as_deref(), Some("trailhead-w2"));
    let w1 = r.compute.get("trailhead-w1").expect("destroy failed, so it's still there");
    assert_eq!(w1.labels.get(label::STATE).map(String::as_str), Some(label::BROKEN));

    r.compute.heal("trailhead-w1");
    let done = r.factory.reconcile().await.unwrap();
    assert_eq!(done.destroyed, ["trailhead-w1"]);
}

#[tokio::test(start_paused = true)]
async fn a_parked_tasks_stale_stack_sandbox_that_wont_be_destroyed_is_broken_and_the_task_gets_a_fresh_one() {
    // A cap of 2: the broken w1 must not take one of the places, or the second task below would wait.
    let r = rig_with(
        &with_stack(r#"node = "26""#).replace("name = \"trailhead\"", "name = \"trailhead\"\nmax_sandboxes = 2"),
    );
    let key = r.tracker.add_task("TRAIL", "Ambiguous", "");
    r.harness.push(Role::Worker, Script::new(RunOutcome::NeedsInput { question: "Which crate?".into() }));
    r.factory.tick().await.unwrap();
    let id = r.compute.get("trailhead-w1").unwrap().id;
    let mut busy = r.compute.get("trailhead-w1").unwrap().labels;
    assert_eq!(busy.get(label::STATE).map(String::as_str), Some(label::BUSY), "parked, it holds its own sandbox");
    assert_eq!(busy.get(label::TASK).map(String::as_str), Some(key.0.as_str()));
    // Built for a stack that has since changed.
    busy.insert(label::STACK.into(), "old".into());
    r.compute.set_labels(&id, &busy).await.unwrap();
    r.compute.fail("trailhead-w1", "destroy");
    // The tick's release of an answered task's sandbox (before acquire) hits one blip, so the task still holds it, busy,
    // when `acquire_worker` looks. Later calls work, as `release_worker` on the stale snapshot would.
    r.compute.fail_once_after("trailhead-w1", "set_egress", 0);

    r.tracker.answer(&key, "The core crate.");
    r.harness.push(Role::Worker, Script::new(changes()));
    r.harness.push(Role::Reviewer, Script::new(approve()));
    r.factory.tick().await.unwrap();

    let w1 = r.compute.get("trailhead-w1").expect("destroy failed, so it's still there");
    let labels = &w1.labels;
    assert_eq!(labels.get(label::STATE).map(String::as_str), Some(label::BROKEN));
    for gone in [label::ROLE, label::TASK] {
        assert!(!labels.contains_key(gone), "{gone} would keep it counting for the task: {labels:?}");
    }
    assert_eq!(r.tracker.task(&key).run.host.as_deref(), Some("trailhead-w2"), "a fresh sandbox, not the broken one");
    let w2 = r.compute.get("trailhead-w2").expect("created for the task");
    assert_ne!(w2.id, id);
    assert_ne!(w2.labels.get(label::STATE).map(String::as_str), Some(label::BROKEN));

    // It no longer counts toward the cap. A parked task takes one of the two places, so if w1 still counted,
    // nothing would be left for the next task.
    let holder = r.tracker.add_task("TRAIL", "Holder", "");
    r.harness.push(Role::Worker, Script::new(RunOutcome::NeedsInput { question: "Which one?".into() }));
    let ran = r.factory.tick().await.unwrap();
    assert_eq!(ran.len(), 1);
    assert_eq!(ran[0].0.key, holder);
    let held = r.tracker.task(&holder).run.host.expect("parked on a sandbox");
    assert_ne!(held, "trailhead-w1");
    let other = r.tracker.add_task("TRAIL", "Other", "");
    r.harness.push(Role::Worker, Script::new(changes()));
    r.harness.push(Role::Reviewer, Script::new(approve()));
    let ran = r.factory.tick().await.unwrap();
    assert_eq!(ran.len(), 1, "a place for it");
    assert_eq!(ran[0].0.key, other);
    assert_ne!(r.tracker.task(&other).run.host.as_deref(), Some(held.as_str()), "the holder keeps its own");

    r.compute.heal("trailhead-w1");
    // The blip that kept the release from landing backed w1 off; wait it out.
    tokio::time::advance(Duration::from_secs(3600)).await;
    let done = r.factory.reconcile().await.unwrap();
    assert_eq!(done.destroyed, ["trailhead-w1"]);
}

#[tokio::test]
async fn a_destroyed_sandboxs_warm_cost_is_forgotten() {
    let r = rig();
    warm_one_sandbox(&r).await;
    assert_eq!(r.factory.sandbox_entries(), 1, "the warm sandbox has a cost");
    // Left busy with a warm checkpoint that's gone, so releasing it destroys it.
    let id = trailhead_factory::SandboxId("trailhead-w1".into());
    let mut labels = r.compute.get("trailhead-w1").unwrap().labels;
    labels.insert(label::STATE.into(), label::BUSY.into());
    labels.insert(label::WARM.into(), "gone".into());
    r.compute.set_labels(&id, &labels).await.unwrap();
    r.factory.reconcile().await.unwrap();
    assert!(r.compute.get("trailhead-w1").is_none());
    assert_eq!(r.factory.sandbox_entries(), 0, "the cost went with the sandbox");
}

#[tokio::test]
async fn a_stuck_breached_sandboxs_warm_cost_is_forgotten_when_reconcile_destroys_it() {
    let r = rig();
    warm_one_sandbox(&r).await;
    assert_eq!(r.factory.sandbox_entries(), 1, "the warm sandbox has a cost");
    let key = r.tracker.add_task("TRAIL", "Expensive", "");
    r.harness.push(Role::Worker, Script::new(changes()).steps(10, 2_000_000));
    // The cut-off and the destroy after it both fail, leaving the breach stuck.
    r.compute.fail_after("trailhead-w1", "set_labels", 2);
    r.compute.fail_once_after("trailhead-w1", "destroy", 0);
    let _ = r.factory.run_task(&r.tracker.task(&key)).await;
    assert!(r.compute.get("trailhead-w1").is_some(), "the destroy failed, so the sandbox is still live");
    assert_eq!(r.factory.sandbox_entries(), 1, "a failed destroy keeps the cost");

    r.compute.heal("trailhead-w1");
    let done = r.factory.reconcile().await.unwrap();
    assert!(done.destroyed.contains(&"trailhead-w1".to_string()), "{done:?}");
    assert!(r.compute.get("trailhead-w1").is_none());
    assert_eq!(r.factory.sandbox_entries(), 0, "the cost went with the sandbox");
}

fn two_places() -> Rig {
    rig_with(&CONFIG.replace("name = \"trailhead\"", "name = \"trailhead\"\nmax_sandboxes = 2"))
}

#[tokio::test]
async fn a_stuck_breached_sandbox_shows_as_broken_on_the_board_after_reconcile() {
    let r = rig();
    let key = r.tracker.add_task("TRAIL", "Expensive", "");
    r.harness.push(Role::Worker, Script::new(changes()).steps(10, 2_000_000));
    // The cut-off and the destroy after it both fail, leaving the breach stuck; the destroy keeps failing.
    r.compute.fail_after("trailhead-w1", "set_labels", 2);
    r.compute.fail("trailhead-w1", "destroy");
    let _ = r.factory.run_task(&r.tracker.task(&key)).await;

    r.factory.reconcile().await.unwrap();
    assert!(r.compute.get("trailhead-w1").is_some(), "the destroy failed, so the sandbox is still live");
    let board = r.factory.status().snapshot().sandboxes;
    let state = board.iter().find(|s| s.name == "trailhead-w1").map(|s| s.state);
    assert_eq!(state, Some(SandboxState::Broken), "{board:?}");
}

#[tokio::test]
async fn a_sandbox_labelled_for_another_task_isnt_shown_as_held_by_a_stuck_breach_that_names_it() {
    let r = rig();
    let key = r.tracker.add_task("TRAIL", "Expensive", "");
    r.harness.push(Role::Worker, Script::new(changes()).steps(10, 2_000_000));
    r.compute.fail_after("trailhead-w1", "set_labels", 2);
    r.compute.fail("trailhead-w1", "destroy");
    let _ = r.factory.run_task(&r.tracker.task(&key)).await;
    let task = r.tracker.task(&key);
    assert_eq!(task.run.host.as_deref(), Some("trailhead-w1"), "the record still names the host");

    // The host is another task's now, though the breached task's record goes on naming it.
    r.compute.heal("trailhead-w1");
    let id = trailhead_factory::SandboxId("trailhead-w1".into());
    let mut labels = r.compute.get("trailhead-w1").unwrap().labels;
    labels.insert(label::TASK.into(), "TRAIL-999".into());
    r.compute.set_labels(&id, &labels).await.unwrap();
    // Releasing it for reuse fails, so the board keeps what the sync before it showed.
    r.compute.fail("trailhead-w1", "set_labels");

    let _ = r.factory.reconcile().await;
    let board = r.factory.status().snapshot().sandboxes;
    let state = board.iter().find(|s| s.name == "trailhead-w1").map(|s| s.state);
    assert_ne!(state, Some(SandboxState::Broken), "{board:?}");
}
