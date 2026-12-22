use std::sync::Arc;

use trailhead_control::Outcome;
use trailhead_factory::{
    CiState, FollowUp, PrRef, Role, RunOutcome, Scope, Status, TaskKey, Tracker, VerdictKind, run_name,
};
use trailhead_testkit::{Script, TrackerOp};

use crate::common::*;

#[tokio::test(start_paused = true)]
async fn a_reviewer_that_breaches_parks_the_task_and_isnt_run_again() {
    let r = rig();
    let key = r.tracker.add_task("TRAIL", "Big diff", "");
    r.harness.push(Role::Worker, Script::new(changes()));
    let ran = r.factory.run_task(&r.tracker.task(&key)).await.unwrap();
    assert!(matches!(ran, Outcome::AwaitingReview { .. }), "{ran:?}");
    tokio::time::advance(std::time::Duration::from_secs(61)).await; // out of the no-verdict backoff

    let reviewed_before = r.harness.contexts().iter().filter(|c| c.role == Role::Reviewer).count();
    // Every reviewer would breach on steps; only the first should ever run.
    for _ in 0..3 {
        r.harness.push(Role::Reviewer, Script::new(approve()).steps(50, 1));
    }
    for _ in 0..3 {
        r.factory.reconcile().await.unwrap();
    }
    let task = r.tracker.task(&key);
    assert_eq!(task.status, Status::NeedsInput);
    let questions: Vec<_> = r.tracker.comments(&key).into_iter().filter(|c| c.kind == "question").collect();
    assert_eq!(questions.len(), 1);
    assert!(questions[0].body.contains("steps"), "{}", questions[0].body);
    assert_eq!(task.run.review_rounds, Some(0), "a fresh count once a human reopens it");
    let reviewers = r.harness.contexts().iter().filter(|c| c.role == Role::Reviewer).count();
    assert_eq!(reviewers - reviewed_before, 1, "the other two reviewer scripts were never used");
}

#[tokio::test]
async fn a_review_that_cant_start_doesnt_stop_reconcile() {
    let r = rig();
    let tracker: Arc<dyn Tracker> = Arc::new(r.tracker.clone());

    // TRAIL-1: its PR is open but unreviewed, and the reviewer's sandbox can't be set up.
    let unreviewed = r.tracker.add_task("TRAIL", "Unreviewed", "");
    r.harness.push(Role::Worker, Script::new(changes()));
    r.harness.push(Role::Reviewer, Script::new(RunOutcome::Failed { reason: "control plane died".into() }));
    let ran = r.factory.run_task(&r.tracker.task(&unreviewed)).await.unwrap();
    assert!(matches!(ran, Outcome::AwaitingReview { .. }), "{ran:?}");
    r.compute.fail(&format!("{}-1", trailhead_factory::review_name(&unreviewed, 1, 1)), "set_egress");

    // TRAIL-2: crashed mid-run, after it in the list.
    let crashed = r.tracker.add_task("TRAIL", "Crashed", "");
    let name = run_name(&crashed, 1);
    tracker.create_sub_agent(&name, "TRAIL", std::time::Duration::from_secs(3600)).await.unwrap();
    let sub = tracker.sub_agent(&name);
    sub.claim(&crashed).await.unwrap();
    sub.report(&crashed, update(1, &name)).await.unwrap();

    let done = r.factory.reconcile().await.unwrap();
    assert!(done.reviewed.is_empty(), "{done:?}");
    assert_eq!(done.requeued, [crashed.0], "the rest is still reconciled");
    assert_eq!(r.tracker.task(&unreviewed).status, Status::InReview, "left for the next reconcile");
}

#[tokio::test]
async fn a_review_whose_context_cant_be_read_creates_no_sandbox() {
    let r = rig();
    let key = r.tracker.add_task("TRAIL", "Unreviewed", "");
    r.harness.push(Role::Worker, Script::new(changes()));
    r.harness.push(Role::Reviewer, Script::new(RunOutcome::Failed { reason: "control plane died".into() }));
    let ran = r.factory.run_task(&r.tracker.task(&key)).await.unwrap();
    assert!(matches!(ran, Outcome::AwaitingReview { .. }), "{ran:?}");
    let before = r.compute.sandboxes().len();
    let agents = r.tracker.agents();
    let rounds = r.tracker.task(&key).run.review_rounds;

    r.tracker.fail_human_context(true);
    let done = r.factory.reconcile().await.unwrap();
    assert!(done.reviewed.is_empty(), "{done:?}");
    assert_eq!(r.compute.sandboxes().len(), before, "no sandbox is held for a review that couldn't start");
    assert_eq!(r.tracker.agents(), agents, "no reviewer sub-agent is created for a review that couldn't start");
    assert_eq!(r.tracker.task(&key).run.review_rounds, rounds, "a round that never ran isn't counted");
    assert_eq!(r.tracker.task(&key).status, Status::InReview);
}

#[tokio::test(start_paused = true)]
async fn a_review_left_from_before_a_restart_doesnt_hold_up_workers() {
    let r = rig();
    let unreviewed = r.tracker.add_task("TRAIL", "Unreviewed", "");
    r.harness.push(Role::Worker, Script::new(changes()));
    r.harness.push(Role::Reviewer, Script::new(RunOutcome::Failed { reason: "control plane died".into() }));
    r.factory.run_task(&r.tracker.task(&unreviewed)).await.unwrap();
    tokio::time::advance(std::time::Duration::from_secs(61)).await; // out of the no-verdict backoff

    // The boot review is slow; a ready task starts anyway.
    let gate = Arc::new(tokio::sync::Notify::new());
    r.harness.push(Role::Reviewer, Script::new(approve()).wait_for(gate.clone()));
    let ready = r.tracker.add_task("TRAIL", "Ready", "");
    r.harness.push(Role::Worker, Script::new(RunOutcome::NeedsInput { question: "?".into() }));

    let factory = Arc::new(r.factory);
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let handle =
        tokio::spawn(factory.run(Arc::new(tokio::sync::Notify::new()), std::time::Duration::from_millis(5), async {
            let _ = stopped.await;
        }));
    let tracker = r.tracker.clone();
    until("the ready task to run", || tracker.task(&ready).status == Status::NeedsInput).await;
    assert_eq!(tracker.task(&unreviewed).run.reviewed, None, "the review is still going");

    gate.notify_one();
    until("the review to land", || tracker.task(&unreviewed).run.reviewed == Some(1)).await;
    stop.send(()).unwrap();
    handle.await.unwrap().unwrap();
}

fn approve_with(follow_ups: Vec<FollowUp>) -> RunOutcome {
    RunOutcome::Verdict {
        kind: VerdictKind::Approve,
        body: "Fine.".into(),
        follow_ups,
        raise_grade: None,
        pr_title: None,
    }
}

fn follow_up(title: &str, priority: Option<u8>) -> FollowUp {
    FollowUp {
        title: title.into(),
        description: format!("Details of {title}."),
        priority: priority.and_then(Priority::new),
    }
}

#[tokio::test]
async fn an_approval_files_its_follow_ups_as_unqueued_tasks_linked_to_the_source() {
    let r = rig();
    let key = r.tracker.add_task("TRAIL", "Add a greeting", "Acceptance: `hi()` exists.");
    r.harness.push(Role::Worker, Script::new(changes()));
    let two = vec![follow_up("Cover the edge", Some(2)), follow_up("Rename it", None)];
    r.harness.push(Role::Reviewer, Script::new(approve_with(two)));

    let ran = r.factory.tick().await.unwrap();
    let Outcome::Reviewed { pr, .. } = &ran[0].1 else { panic!("{:?}", ran[0].1) };

    let filed: Vec<_> = r.tracker.tasks_in("TRAIL").into_iter().filter(|t| t.key != key).collect();
    assert_eq!(filed.len(), 2);
    assert_eq!(filed[0].title, "Cover the edge");
    assert_eq!(r.tracker.priority(&filed[0].key), Priority::new(2));
    assert_eq!(filed[1].title, "Rename it");
    for t in &filed {
        assert_eq!(t.status, Status::Open);
        assert!(t.description.contains(&key.0) && t.description.contains(&pr.url), "{}", t.description);
        assert!(
            r.tracker
                .ready(&[Scope::file("TRAIL", vec![TaskKey("TRAIL-102".into())])], 10)
                .await
                .unwrap()
                .iter()
                .all(|q| q.key != t.key)
        );
    }
    let comment = r.codehost.prs()[0].comments.last().unwrap().clone();
    for t in &filed {
        assert!(comment.contains(&format!("`{}` {}", t.key.0, t.title)), "{comment}");
    }
}

#[tokio::test]
async fn follow_ups_reuse_an_open_task_with_the_same_title() {
    let r = rig();
    r.tracker.add_task("TRAIL", "Add a greeting", "Acceptance: `hi()` exists.");
    let existing = r.tracker.add_task("TRAIL", "Cover the edge", "");
    r.harness.push(Role::Worker, Script::new(changes()));
    let list = vec![follow_up("cover the edge ", None), follow_up("Rename it", None), follow_up("RENAME IT", None)];
    r.harness.push(Role::Reviewer, Script::new(approve_with(list)));

    r.factory.tick().await.unwrap();

    assert_eq!(r.tracker.tasks_in("TRAIL").len(), 3, "one new task: the duplicate and the repeat aren't filed");
    let comment = r.codehost.prs()[0].comments.last().unwrap().clone();
    assert!(comment.contains(&format!("`{}` cover the edge (already open)", existing.0)), "{comment}");
}

#[tokio::test]
async fn no_tasks_are_filed_for_an_empty_list_or_a_request_for_changes() {
    let r = rig();
    r.tracker.add_task("TRAIL", "Add a greeting", "Acceptance: `hi()` exists.");
    r.harness.push(Role::Worker, Script::new(changes()));
    r.harness.push(Role::Reviewer, Script::new(approve_with(vec![])));
    r.factory.tick().await.unwrap();
    assert_eq!(r.tracker.tasks_in("TRAIL").len(), 1);
    assert!(!r.codehost.prs()[0].comments.last().unwrap().contains("Follow-ups"));

    let r = rig();
    r.tracker.add_task("TRAIL", "Add a greeting", "Acceptance: `hi()` exists.");
    r.harness.push(Role::Worker, Script::new(changes()));
    let outcome = RunOutcome::Verdict {
        kind: VerdictKind::RequestChanges,
        body: "Add a test.".into(),
        follow_ups: vec![follow_up("Rename it", None)],
        raise_grade: None,
        pr_title: None,
    };
    r.harness.push(Role::Reviewer, Script::new(outcome));
    r.factory.tick().await.unwrap();
    assert_eq!(r.tracker.tasks_in("TRAIL").len(), 1);
}

#[tokio::test]
async fn a_reviewers_title_renames_the_pr_with_no_rework() {
    let mut r = rig();
    r.factory = r.factory.with_codehost(Arc::new(r.codehost.clone()));
    let key = r.tracker.add_task("TRAIL", "Add a greeting", "Acceptance: `hi()` exists.");
    r.harness.push(Role::Worker, Script::new(changes()));
    let outcome = RunOutcome::Verdict {
        kind: VerdictKind::Approve,
        body: "Fine.".into(),
        follow_ups: vec![],
        raise_grade: None,
        pr_title: Some("fix(core): add a greeting [TRAIL-1]".into()),
    };
    r.harness.push(Role::Reviewer, Script::new(outcome));
    r.factory.tick().await.unwrap();
    assert_eq!(r.codehost.prs()[0].spec.title, "fix(core): add a greeting [TRAIL-1]");
    assert_eq!(r.tracker.task(&key).run.changes_requested, None);
}

#[tokio::test]
async fn requested_changes_start_a_rework_on_the_pr_branch_with_the_review() {
    let r = rig();
    let key = r.tracker.add_task("TRAIL", "Add a greeting", "Acceptance: `hi()` exists.");
    r.harness.push(Role::Worker, Script::new(changes()));
    r.harness.push(Role::Reviewer, Script::new(request_changes("Add a test for `hi()`.")));

    let ran = r.factory.tick().await.unwrap();
    let Outcome::Reviewed { pr, verdict } = &ran[0].1 else { panic!("{:?}", ran[0].1) };
    assert_eq!(verdict.kind, VerdictKind::RequestChanges);
    let task = r.tracker.task(&key);
    assert_eq!(
        (task.status, task.changes_requested),
        (Status::InReview, true),
        "waiting in review for a rework, not in the backlog"
    );
    assert_eq!(task.holder, None);
    let wanted = task.run.changes_requested.expect("the review is kept for the next run");
    assert_eq!(wanted.body, "Add a test for `hi()`.");
    assert_eq!(wanted.reviewer, "factory/trail-1-a1-r1");

    r.harness.push(Role::Worker, Script::new(changes()));
    r.harness.push(Role::Reviewer, Script::new(approve()));
    let ran = r.factory.tick().await.unwrap();
    assert_eq!(ran.len(), 1, "ready returns the reopened task");
    let Outcome::Reviewed { pr: again, verdict } = &ran[0].1 else { panic!("{:?}", ran[0].1) };
    assert_eq!(verdict.kind, VerdictKind::Approve);
    assert_eq!(again, pr, "the rework pushes to the same PR");

    let task = r.tracker.task(&key);
    assert_eq!(task.status, Status::InReview, "approved: Lane merges");
    assert_eq!(task.run.attempt, Some(2));
    assert_eq!(task.run.review_rounds, Some(2), "rounds count across reworks");
    assert_eq!(r.codehost.prs().len(), 1);
    assert_eq!(r.codehost.commits(&pr.repo, "factory/trail-1").len(), 2);

    let feedback = r.harness.feedbacks();
    assert_eq!(feedback.len(), 1, "only the rework is resumed with feedback");
    assert!(feedback[0].body.contains("Add a test for `hi()`."), "{}", feedback[0].body);
    let reqs = r.daemon.requests();
    let worker_reqs: Vec<_> = reqs.iter().filter(|q| q.role == Role::Worker).collect();
    assert_eq!(worker_reqs[0].feedback, None);
    assert!(worker_reqs[1].feedback.is_some());
    let prepared = r.daemon.prepared();
    assert!(prepared.iter().any(|(_, p)| p.branch.as_deref() == Some("factory/trail-1")));
    let on_pr = |worker: bool| {
        prepared.iter().filter(|(id, p)| p.branch.is_some() && id.0.starts_with("trailhead-w") == worker).count()
    };
    assert_eq!(on_pr(true), 1, "only the rework checks out the PR among workers");
    assert_eq!(on_pr(false), 2, "and both reviewers check it out");
}

#[tokio::test]
async fn a_request_for_changes_is_stale_once_the_pr_head_has_moved() {
    // The request waits for a worker unless the PR has been pushed to since, which a person did.
    async fn left_in_review(push: bool) -> (Rig, TaskKey) {
        let mut r = rig();
        r.factory = r.factory.with_codehost(Arc::new(r.codehost.clone()));
        let key = r.tracker.add_task("TRAIL", "Add a greeting", "Acceptance: `hi()` exists.");
        r.harness.push(Role::Worker, Script::new(changes()));
        r.harness.push(Role::Reviewer, Script::new(request_changes("Add a test for `hi()`.")));
        let ran = r.factory.tick().await.unwrap();
        let Outcome::Reviewed { pr, .. } = &ran[0].1 else { panic!("{:?}", ran[0].1) };
        assert!(r.tracker.task(&key).run.changes_requested.unwrap().head.is_some());
        if push {
            r.codehost.push_to(pr);
        }
        (r, key)
    }

    let (r, key) = left_in_review(false).await;
    assert!(r.factory.reconcile().await.unwrap().reworked.is_empty(), "the request is already recorded");
    assert!(r.tracker.task(&key).changes_requested, "the head is where it was, so it waits for a worker");

    let (r, key) = left_in_review(true).await;
    assert!(r.factory.reconcile().await.unwrap().reworked.is_empty(), "someone pushed since the request");
    assert!(!r.tracker.task(&key).changes_requested, "the request was answered, not left waiting");
    assert!(r.factory.reconcile().await.unwrap().reworked.is_empty(), "someone pushed since the request");
    assert_eq!(r.tracker.task(&key).status, Status::InReview);
}

#[tokio::test]
async fn a_rework_started_by_hand_gets_the_prs_last_review_as_feedback() {
    let r = rig();
    let key = r.tracker.add_task("TRAIL", "Add a greeting", "Acceptance: `hi()` exists.");
    r.harness.push(Role::Worker, Script::new(changes()));
    r.harness.push(Role::Reviewer, Script::new(approve()));
    r.factory.tick().await.unwrap();
    assert_eq!(r.tracker.task(&key).status, Status::InReview);

    // A review that never went through request_rework, then a person reopens the task.
    let verdict = trailhead_factory::Verdict {
        kind: VerdictKind::RequestChanges,
        body: "Add a test for `hi()`.".into(),
        reviewer: "factory/trail-1-a1-r1".into(),
        model: None,
        raise_grade: None,
        pr_title: None,
    };
    r.tracker.record_verdict(&key, &verdict).await.unwrap();
    assert_eq!(r.tracker.task(&key).run.changes_requested, None);
    r.tracker.set_status(&key, Status::Open);

    r.harness.push(Role::Worker, Script::new(changes()));
    r.harness.push(Role::Reviewer, Script::new(approve()));
    r.factory.tick().await.unwrap();

    let feedback = r.harness.feedbacks();
    assert_eq!(feedback.len(), 1);
    assert!(feedback[0].body.contains("Add a test for `hi()`."), "{}", feedback[0].body);
}

#[tokio::test]
async fn requested_changes_past_the_cap_park_the_task_with_the_last_review() {
    let r = rig_with(&CONFIG.replace("name = \"trailhead\"", "name = \"trailhead\"\nmax_review_rounds = 2"));
    let key = r.tracker.add_task("TRAIL", "Add a greeting", "");
    for body in ["first complaint", "second complaint"] {
        r.harness.push(Role::Worker, Script::new(changes()));
        r.harness.push(Role::Reviewer, Script::new(request_changes(body)));
    }
    r.factory.tick().await.unwrap();
    assert_eq!(r.tracker.task(&key).status, Status::InReview);
    r.factory.tick().await.unwrap();

    let task = r.tracker.task(&key);
    assert_eq!(task.status, Status::NeedsInput);
    let questions: Vec<_> = r.tracker.comments(&key).into_iter().filter(|c| c.kind == "question").collect();
    assert_eq!(questions.len(), 1);
    assert!(questions[0].body.contains("after 2 review rounds"), "{}", questions[0].body);
    assert!(questions[0].body.contains("second complaint"), "{}", questions[0].body);
    assert!(r.factory.tick().await.unwrap().is_empty(), "a parked task isn't reworked");
}

#[tokio::test]
async fn a_rework_that_fails_its_check_is_retried_not_parked() {
    let r = rig();
    let key = r.tracker.add_task("TRAIL", "Add a greeting", "");
    for body in ["first complaint", "second complaint"] {
        r.harness.push(Role::Worker, Script::new(changes()));
        r.harness.push(Role::Reviewer, Script::new(request_changes(body)));
        r.factory.tick().await.unwrap();
    }

    // Attempt 3 is the third run, but only the first failure since the last review asked for changes.
    r.daemon.fail_check("lint", "warning: unused variable");
    r.harness.push(Role::Worker, Script::new(changes()));
    let ran = r.factory.tick().await.unwrap();
    assert!(matches!(&ran[0].1, Outcome::Failed { .. }), "{:?}", ran[0].1);
    assert_eq!(r.tracker.task(&key).status, Status::InReview);

    r.daemon.pass_check("lint");
    r.harness.push(Role::Worker, Script::new(changes()));
    r.harness.push(Role::Reviewer, Script::new(approve()));
    let ran = r.factory.tick().await.unwrap();
    assert!(matches!(&ran[0].1, Outcome::Reviewed { verdict, .. } if verdict.kind == VerdictKind::Approve));
    assert_eq!(r.tracker.task(&key).run.attempt, Some(4));

    let feedback = r.harness.feedbacks();
    assert_eq!(feedback.len(), 3, "every rework is told the review");
    assert!(feedback[0].body.contains("first complaint"));
    assert!(feedback[1..].iter().all(|f| f.body.contains("second complaint")), "{feedback:?}");
}

#[tokio::test]
async fn a_parked_request_a_person_settled_is_not_reworked_by_reconcile() {
    let r = rig_with(&CONFIG.replace("name = \"trailhead\"", "name = \"trailhead\"\nmax_review_rounds = 1"));
    let key = r.tracker.add_task("TRAIL", "Add a greeting", "");
    r.harness.push(Role::Worker, Script::new(changes()));
    r.harness.push(Role::Reviewer, Script::new(request_changes("Add a test.")));
    r.factory.tick().await.unwrap();
    assert_eq!(r.tracker.task(&key).status, Status::NeedsInput);
    let run = r.tracker.task(&key).run;
    assert!(run.changes_requested.as_ref().is_some_and(|c| c.settled), "parking settles the request");
    assert_eq!(run.pending_changes(), None);

    // A person fixes the PR by hand and moves the task back to review.
    r.tracker.set_status(&key, Status::InReview);
    let done = r.factory.reconcile().await.unwrap();
    assert!(done.reworked.is_empty(), "{done:?}");
    assert_eq!(r.tracker.task(&key).status, Status::InReview);
}

#[tokio::test]
async fn a_park_whose_settling_write_was_lost_is_finished_before_a_person_answers() {
    let r = rig_with(&CONFIG.replace("name = \"trailhead\"", "name = \"trailhead\"\nmax_review_rounds = 1"));
    let key = r.tracker.add_task("TRAIL", "Add a greeting", "");
    r.harness.push(Role::Worker, Script::new(changes()));
    r.harness.push(Role::Reviewer, Script::new(request_changes("Add a test.")));
    // The factory's reports in this tick: the review's round and the park's own, which settles the request and resets
    // the counts, is the third (`fail_after` skips the first two); when that order changes, change the count.
    r.tracker.fail_after("factory", TrackerOp::Report, 2, 1);
    r.factory.tick().await.unwrap();
    let task = r.tracker.task(&key);
    assert_eq!(task.status, Status::NeedsInput);
    assert_eq!(task.run.review_rounds, Some(1), "the reset was lost with the settling");
    assert!(task.run.changes_requested.as_ref().is_some_and(|c| !c.settled));

    // Reconcile finishes it while the task waits, so a person who answers without pushing isn't second-guessed.
    r.factory.reconcile().await.unwrap();
    let task = r.tracker.task(&key);
    assert_eq!(task.run.review_rounds, Some(0));
    assert!(task.run.changes_requested.as_ref().is_some_and(|c| c.settled));
    assert_eq!(task.run.pending_changes(), None);

    // Reopened with nothing pushed: no rework.
    r.tracker.set_status(&key, Status::InReview);
    let done = r.factory.reconcile().await.unwrap();
    assert!(done.reworked.is_empty(), "{done:?}");
    assert_eq!(r.tracker.task(&key).status, Status::InReview);
}

#[tokio::test]
async fn a_parked_pr_a_person_fixed_gets_a_fresh_review() {
    async fn parked(push: bool) -> (Rig, TaskKey) {
        let mut r = rig_with(&CONFIG.replace("name = \"trailhead\"", "name = \"trailhead\"\nmax_review_rounds = 1"));
        r.factory = r.factory.with_codehost(Arc::new(r.codehost.clone()));
        let key = r.tracker.add_task("TRAIL", "Add a greeting", "");
        r.harness.push(Role::Worker, Script::new(changes()));
        r.harness.push(Role::Reviewer, Script::new(request_changes("Add a test.")));
        let ran = r.factory.tick().await.unwrap();
        let Outcome::Reviewed { pr, .. } = &ran[0].1 else { panic!("{:?}", ran[0].1) };
        assert_eq!(r.tracker.task(&key).status, Status::NeedsInput);
        if push {
            r.codehost.push_to(pr);
        }
        r.tracker.set_status(&key, Status::InReview);
        (r, key)
    }

    // A person's fix is work no one reviewed.
    let (r, key) = parked(true).await;
    r.harness.push(Role::Reviewer, Script::new(approve()));
    let done = r.factory.reconcile().await.unwrap();
    assert!(done.reworked.is_empty(), "{done:?}");
    assert_eq!(done.reviewed, vec![key.0.clone()]);

    // Moved back with the PR untouched: the review stands, and nothing new is due.
    let (r, _) = parked(false).await;
    let done = r.factory.reconcile().await.unwrap();
    assert!(done.reworked.is_empty() && done.reviewed.is_empty(), "{done:?}");
}

#[tokio::test]
async fn an_addressed_review_isnt_passed_to_later_runs() {
    let r = rig();
    let key = r.tracker.add_task("TRAIL", "Add a greeting", "");
    r.harness.push(Role::Worker, Script::new(changes()));
    r.harness.push(Role::Reviewer, Script::new(request_changes("Add a test.")));
    r.factory.tick().await.unwrap();
    r.harness.push(Role::Worker, Script::new(changes()));
    r.harness.push(Role::Reviewer, Script::new(approve()));
    r.factory.tick().await.unwrap();
    assert_eq!(r.tracker.task(&key).status, Status::InReview);

    // Lane sends the approved task back.
    r.tracker.set_status(&key, Status::Open);
    r.harness.push(Role::Worker, Script::new(changes()));
    r.harness.push(Role::Reviewer, Script::new(approve()));
    r.factory.tick().await.unwrap();
    assert_eq!(r.harness.feedbacks().len(), 1, "only the first rework was told the review");
    assert!(r.factory.reconcile().await.unwrap().reworked.is_empty());
}

#[tokio::test]
async fn a_rework_posts_a_flaky_check_as_a_pr_comment() {
    let r = rig();
    let key = r.tracker.add_task("TRAIL", "Add a greeting", "");
    r.harness.push(Role::Worker, Script::new(changes()));
    r.harness.push(Role::Reviewer, Script::new(request_changes("Tidy up.")));
    r.factory.tick().await.unwrap();

    r.daemon.fail_check_times("test", "flaked", 1);
    r.harness.push(Role::Worker, Script::new(changes()));
    r.harness.push(Role::Reviewer, Script::new(approve()));
    r.factory.tick().await.unwrap();

    let pr = &r.codehost.prs()[0];
    assert_eq!(r.tracker.task(&key).status, Status::InReview);
    assert!(
        pr.comments
            .iter()
            .any(|c| c.contains(trailhead_factory::messages::flaky_checks(&["test".into()]).trim_start())),
        "{:?}",
        pr.comments
    );
    assert!(!pr.spec.body.contains("when rerun"), "the body is only written when the PR opens");
}

#[tokio::test(start_paused = true)]
async fn reviews_that_fail_on_the_infrastructure_back_off_and_park_at_the_cap() {
    let r = rig_with(&CONFIG.replace("name = \"trailhead\"", "name = \"trailhead\"\nmax_infra_failures = 3"));
    let key = r.tracker.add_task("TRAIL", "Unreviewable", "");
    r.harness.push(Role::Worker, Script::new(changes()));
    r.harness.push(Role::Reviewer, Script::new(RunOutcome::Failed { reason: "control plane died".into() }));
    let ran = r.factory.run_task(&r.tracker.task(&key)).await.unwrap();
    assert!(matches!(ran, Outcome::AwaitingReview { .. }), "{ran:?}");
    let rounds = r.tracker.task(&key).run.review_rounds;

    r.daemon.fail_runs(3, "connection lost");
    let secs = std::time::Duration::from_secs;
    for (n, wait) in [60, 120].into_iter().enumerate() {
        let done = r.factory.reconcile().await.unwrap();
        assert!(done.reviewed.is_empty(), "failure {} isn't a review", n + 1);
        assert_eq!(r.tracker.task(&key).status, Status::InReview, "failure {} is retried", n + 1);
        assert_eq!(r.tracker.task(&key).run.review_rounds, rounds, "the failed round is given back");
        // Backing off: the reviewer isn't started again, so the failure queued for it stays unused.
        r.factory.reconcile().await.unwrap();
        tokio::time::advance(secs(wait - 1)).await;
        r.factory.reconcile().await.unwrap();
        assert_eq!(r.tracker.task(&key).status, Status::InReview, "still a second short of {wait}s");
        tokio::time::advance(secs(2)).await;
    }
    r.factory.reconcile().await.unwrap();
    let task = r.tracker.task(&key);
    assert_eq!(task.status, Status::NeedsInput);
    assert_eq!(task.run.review_rounds, rounds);
    let questions: Vec<_> = r.tracker.comments(&key).into_iter().filter(|c| c.kind == "question").collect();
    assert_eq!(questions.len(), 1);
    assert!(questions[0].body.contains("it's not the task") && questions[0].body.contains("connection lost"));
}

#[tokio::test(start_paused = true)]
async fn the_reviewers_infrastructure_failures_are_persisted_and_reset_by_a_finished_review() {
    let r = rig();
    let key = r.tracker.add_task("TRAIL", "Flaky review", "");
    r.harness.push(Role::Worker, Script::new(changes()));
    r.harness.push(Role::Reviewer, Script::new(RunOutcome::Failed { reason: "control plane died".into() }));
    let ran = r.factory.run_task(&r.tracker.task(&key)).await.unwrap();
    assert!(matches!(ran, Outcome::AwaitingReview { .. }), "{ran:?}");
    assert_eq!(r.tracker.task(&key).run.infra_failures, Some(1), "kept in the metadata, not only in memory");

    tokio::time::advance(std::time::Duration::from_secs(61)).await;
    r.daemon.fail_runs(1, "connection lost");
    r.factory.reconcile().await.unwrap();
    assert_eq!(r.tracker.task(&key).run.infra_failures, Some(2));

    tokio::time::advance(std::time::Duration::from_secs(121)).await;
    r.harness.push(Role::Reviewer, Script::new(approve()));
    let done = r.factory.reconcile().await.unwrap();
    assert_eq!(done.reviewed.len(), 1, "{done:?}");
    assert_eq!(r.tracker.task(&key).run.infra_failures.unwrap_or(0), 0, "a finished review ends the streak");
}

#[tokio::test(start_paused = true)]
async fn the_reviewers_infrastructure_failures_keep_counting_across_a_control_plane_restart() {
    let config = CONFIG.replace("name = \"trailhead\"", "name = \"trailhead\"\nmax_infra_failures = 3");
    let mut r = rig_with(&config);
    let key = r.tracker.add_task("TRAIL", "Flaky review", "");
    r.harness.push(Role::Worker, Script::new(changes()));
    r.harness.push(Role::Reviewer, Script::new(RunOutcome::Failed { reason: "control plane died".into() }));
    let ran = r.factory.run_task(&r.tracker.task(&key)).await.unwrap();
    assert!(matches!(ran, Outcome::AwaitingReview { .. }), "{ran:?}");
    assert_eq!(r.tracker.task(&key).run.infra_failures, Some(1));

    // A new factory has no backoff and no count in memory; the tracker's is what carries on.
    restart(&mut r, &config);
    r.daemon.fail_runs(1, "connection lost");
    r.factory.reconcile().await.unwrap();
    let task = r.tracker.task(&key);
    assert_eq!(task.status, Status::InReview, "failure 2 is retried");
    assert_eq!(task.run.infra_failures, Some(2), "the count keeps growing");

    restart(&mut r, &config);
    r.daemon.fail_runs(1, "connection lost");
    r.factory.reconcile().await.unwrap();
    let task = r.tracker.task(&key);
    assert_eq!(task.status, Status::NeedsInput, "parked at max_infra_failures");
    assert_eq!(task.run.infra_failures.unwrap_or(0), 0, "parking resets the count, so a reopened task starts again");
    let questions: Vec<_> = r.tracker.comments(&key).into_iter().filter(|c| c.kind == "question").collect();
    assert_eq!(questions.len(), 1);
    assert!(questions[0].body.contains("it's not the task"), "{}", questions[0].body);

    // Lane sends it back to review, and a new factory sees one more failure: the streak starts again at 1.
    r.tracker.set_status(&key, Status::InReview);
    restart(&mut r, &config);
    r.daemon.fail_runs(1, "connection lost");
    r.factory.reconcile().await.unwrap();
    let task = r.tracker.task(&key);
    assert_eq!(task.run.infra_failures, Some(1), "the reopened task's streak starts over");
    assert_eq!(task.status, Status::InReview, "retried, not parked");
}

#[tokio::test(start_paused = true)]
async fn a_review_cancelled_on_purpose_isnt_an_infrastructure_failure() {
    let r = rig_with(&CONFIG.replace("name = \"trailhead\"", "name = \"trailhead\"\nmax_infra_failures = 2"));
    let key = r.tracker.add_task("TRAIL", "Stopped mid-review", "");
    r.harness.push(Role::Worker, Script::new(changes()));
    let ran = r.factory.run_task(&r.tracker.task(&key)).await.unwrap();
    assert!(matches!(ran, Outcome::AwaitingReview { .. }), "{ran:?}");
    tokio::time::advance(std::time::Duration::from_secs(61)).await; // out of the no-verdict backoff
    let rounds = r.tracker.task(&key).run.review_rounds.unwrap_or(0);

    r.daemon.cancel_runs(1);
    r.factory.reconcile().await.unwrap();
    let task = r.tracker.task(&key);
    assert_eq!(task.status, Status::InReview, "not parked: a cancel isn't a second failure");
    assert_eq!(task.run.review_rounds.unwrap_or(0), rounds, "the round is given back");

    // No backoff either: the next pass reviews it at once.
    r.harness.push(Role::Reviewer, Script::new(approve()));
    let done = r.factory.reconcile().await.unwrap();
    assert_eq!(done.reviewed.len(), 1, "{done:?}");
}

#[tokio::test(start_paused = true)]
async fn a_reviewer_sandbox_that_wont_destroy_keeps_the_verdict() {
    let r = rig();
    let key = r.tracker.add_task("TRAIL", "Stubborn sandbox", "");
    r.harness.push(Role::Worker, Script::new(changes()));
    let ran = r.factory.run_task(&r.tracker.task(&key)).await.unwrap();
    assert!(matches!(ran, Outcome::AwaitingReview { .. }), "{ran:?}");
    tokio::time::advance(std::time::Duration::from_secs(61)).await; // out of the no-verdict backoff

    let stubborn = format!("{}-1", trailhead_factory::review_name(&key, 1, 1));
    r.compute.fail(&stubborn, "destroy");
    r.harness.push(Role::Reviewer, Script::new(approve()));
    let done = r.factory.reconcile().await.unwrap();
    assert_eq!(done.reviewed.len(), 1, "the finished verdict isn't thrown away: {done:?}");
    let task = r.tracker.task(&key);
    assert_eq!(task.run.review_rounds, Some(1), "the round counts");
    assert_eq!(task.run.reviewed, task.run.attempt);
    assert!(r.compute.get(&stubborn).is_some(), "the destroy failed, so the reviewer's sandbox is left for reconcile");

    r.compute.heal(&stubborn);
    r.factory.reconcile().await.unwrap();
    assert!(r.compute.get(&stubborn).is_none(), "a later reconcile destroys it");
}

#[tokio::test(start_paused = true)]
async fn a_reviewer_that_never_starts_doesnt_use_up_a_review_round() {
    let r = rig();
    let key = r.tracker.add_task("TRAIL", "Slow to review", "");
    r.harness.push(Role::Worker, Script::new(changes()));
    let ran = r.factory.run_task(&r.tracker.task(&key)).await.unwrap();
    assert!(matches!(ran, Outcome::AwaitingReview { .. }), "{ran:?}");
    tokio::time::advance(std::time::Duration::from_secs(61)).await; // out of the no-verdict backoff

    r.daemon.fail_runs(1, "connection lost");
    r.factory.reconcile().await.unwrap();
    assert_eq!(r.tracker.task(&key).run.review_rounds.unwrap_or(0), 0);

    tokio::time::advance(std::time::Duration::from_secs(121)).await;
    r.harness.push(Role::Reviewer, Script::new(request_changes("Add a test.")));
    r.factory.reconcile().await.unwrap();
    let task = r.tracker.task(&key);
    assert_eq!(task.run.review_rounds, Some(1));
    assert_eq!(task.status, Status::InReview, "reworks instead of parking at max_review_rounds");
}

#[tokio::test(start_paused = true)]
async fn reviews_that_end_without_a_verdict_back_off_and_park_at_the_cap() {
    let r = rig_with(&CONFIG.replace("name = \"trailhead\"", "name = \"trailhead\"\nmax_infra_failures = 3"));
    let key = r.tracker.add_task("TRAIL", "Unreadable", "");
    r.harness.push(Role::Worker, Script::new(changes()));
    for _ in 0..3 {
        r.harness.push(Role::Reviewer, Script::new(RunOutcome::Failed { reason: "prompt too big".into() }));
    }
    let ran = r.factory.run_task(&r.tracker.task(&key)).await.unwrap();
    assert!(matches!(ran, Outcome::AwaitingReview { .. }), "{ran:?}");
    let rounds = r.tracker.task(&key).run.review_rounds;

    // Backing off: the second failing reviewer isn't started until the wait is over.
    r.factory.reconcile().await.unwrap();
    assert_eq!(r.tracker.task(&key).status, Status::InReview);
    for wait in [61, 121] {
        tokio::time::advance(std::time::Duration::from_secs(wait)).await;
        r.factory.reconcile().await.unwrap();
    }
    let task = r.tracker.task(&key);
    assert_eq!(task.status, Status::NeedsInput);
    assert_eq!(task.run.review_rounds, rounds, "the failed rounds are given back");
    let questions: Vec<_> = r.tracker.comments(&key).into_iter().filter(|c| c.kind == "question").collect();
    assert_eq!(questions.len(), 1);
    let body = &questions[0].body;
    assert!(body.contains("ended without a verdict"), "{body}");
    // Only the no-verdict question points at the review prompt; the infrastructure one says the infrastructure failed.
    assert!(body.contains("review prompt"), "{body}");
    assert!(!body.contains("infrastructure failed"), "{body}");
}

const NO_REVIEW_GATE: &str = r#"
[gates.1]
require = ["checks", "ci"]
auto_merge = true

[merge]
mode = "shadow"
"#;

#[tokio::test(start_paused = true)]
async fn a_review_backed_off_after_an_infrastructure_failure_is_not_skipped_by_approval() {
    let (r, queue) = queued_rig_with(NO_REVIEW_GATE);
    let key = r.tracker.add_subtask(&queue, "Do it", "");
    r.tracker.set_grade(&key, 1);
    r.harness.push(Role::Worker, Script::new(changes_to("docs/a.md")));
    r.harness.push(Role::Reviewer, Script::new(RunOutcome::Failed { reason: "control plane died".into() }));
    r.factory.tick().await.unwrap();
    let pr = r.tracker.task(&key).run.pr.expect("a PR");
    assert_eq!(r.tracker.task(&key).run.reviewed, None);

    // CI passes while the review is backed off: the gates (which don't ask for the review) must not approve yet.
    r.codehost.set_ci(&pr, CiState::Passed);
    r.factory.reconcile().await.unwrap();
    assert_eq!(r.tracker.task(&key).status, Status::InReview);

    tokio::time::advance(std::time::Duration::from_secs(61)).await;
    r.harness.push(Role::Reviewer, Script::new(approve()));
    r.factory.reconcile().await.unwrap();
    assert_eq!(r.tracker.task(&key).run.reviewed, Some(1), "the review ran once the backoff was over");
}

#[tokio::test(start_paused = true)]
async fn failed_ci_is_reworked_while_a_review_is_backed_off() {
    let (r, queue) = queued_rig_with(NO_REVIEW_GATE);
    let key = r.tracker.add_subtask(&queue, "Do it", "");
    r.tracker.set_grade(&key, 1);
    r.harness.push(Role::Worker, Script::new(changes_to("docs/a.md")));
    r.harness.push(Role::Reviewer, Script::new(RunOutcome::Failed { reason: "control plane died".into() }));
    r.factory.tick().await.unwrap();
    let pr = r.tracker.task(&key).run.pr.expect("a PR");

    // Still inside the backoff: the failure is sent back for rework, and nothing is approved.
    r.codehost.set_ci(&pr, CiState::Failed { checks: vec!["test".into()] });
    r.factory.reconcile().await.unwrap();
    let task = r.tracker.task(&key);
    assert_eq!((task.status, task.changes_requested), (Status::InReview, true));
    assert!(task.run.changes_requested.expect("told why").body.contains("test"));
    assert!(task.run.merge.is_none_or(|d| d.approved_head.is_none()), "nothing was approved");
}

#[tokio::test]
async fn a_reviewer_is_shown_the_open_follow_ups_earlier_reviews_filed() {
    let r = rig();
    let key = r.tracker.add_task("TRAIL", "Reviewed", "");
    let other = r.tracker.add_task("TRAIL", "Another task", "");
    let open = r.tracker.add_task("TRAIL", "Cover the edge", &format!("Raised by the reviewer of {}.", key.0));
    let done = r.tracker.add_task("TRAIL", "Fixed already", &format!("Raised by the reviewer of {} (u).", key.0));
    r.tracker.add_task("TRAIL", "Not ours", &format!("Raised by the reviewer of {}.", other.0));
    r.tracker.set_status(&done, Status::Done);
    r.harness.push(Role::Worker, Script::new(changes()));
    r.harness.push(Role::Reviewer, Script::new(approve()));
    r.factory.run_task(&r.tracker.task(&key)).await.unwrap();

    let review = r.harness.contexts().into_iter().find(|c| c.role == Role::Reviewer).unwrap();
    let shown: Vec<_> = review.task.context.follow_ups.iter().map(|f| f.key.clone()).collect();
    assert_eq!(shown, [open], "only this task's open follow-ups");
}

#[tokio::test(start_paused = true)]
async fn a_breach_park_cut_short_is_finished_by_reconcile_without_a_rerun() {
    let r = rig();
    let key = r.tracker.add_task("TRAIL", "Big diff", "");
    r.harness.push(Role::Worker, Script::new(changes()));
    let ran = r.factory.run_task(&r.tracker.task(&key)).await.unwrap();
    assert!(matches!(ran, Outcome::AwaitingReview { .. }), "{ran:?}");
    tokio::time::advance(std::time::Duration::from_secs(61)).await;

    // The tracker fails to ask after the task was reopened and claimed.
    r.harness.push(Role::Reviewer, Script::new(approve()).steps(50, 1));
    r.tracker.fail_next("factory", TrackerOp::Ask, 1);
    let _ = r.factory.reconcile().await;
    let task = r.tracker.task(&key);
    assert_ne!(task.status, Status::NeedsInput);
    let breach = task.run.review_breach.expect("the breach is recorded before the park");
    assert!(!breach.parked);

    let done = r.factory.reconcile().await.unwrap();
    assert_eq!(done.breached, std::slice::from_ref(&key.0));
    let task = r.tracker.task(&key);
    assert_eq!(task.status, Status::NeedsInput);
    assert!(task.run.review_breach.unwrap().parked);
    assert_eq!(task.run.review_rounds, Some(0));
    let questions: Vec<_> = r.tracker.comments(&key).into_iter().filter(|c| c.kind == "question").collect();
    assert_eq!(questions.len(), 1);
    assert!(questions[0].body.contains("steps"), "{}", questions[0].body);
}

/// A task in review whose first review will breach its step budget, and the PR.
async fn breaching_rig() -> (Rig, TaskKey, PrRef) {
    let r = rig();
    let key = r.tracker.add_task("TRAIL", "Big diff", "");
    r.harness.push(Role::Worker, Script::new(changes()));
    let ran = r.factory.run_task(&r.tracker.task(&key)).await.unwrap();
    assert!(matches!(ran, Outcome::AwaitingReview { .. }), "{ran:?}");
    let pr = r.tracker.task(&key).run.pr.expect("a PR");
    tokio::time::advance(std::time::Duration::from_secs(61)).await;
    r.harness.push(Role::Reviewer, Script::new(approve()).steps(50, 1));
    (r, key, pr)
}

#[tokio::test(start_paused = true)]
async fn a_reviewer_breach_park_a_person_fixed_gets_a_fresh_review_under_a_new_name() {
    let mut r = rig();
    r.factory = r.factory.with_codehost(Arc::new(r.codehost.clone()));
    let key = r.tracker.add_task("TRAIL", "Big diff", "");
    r.harness.push(Role::Worker, Script::new(changes()));
    let ran = r.factory.run_task(&r.tracker.task(&key)).await.unwrap();
    assert!(matches!(ran, Outcome::AwaitingReview { .. }), "{ran:?}");
    let pr = r.tracker.task(&key).run.pr.expect("a PR");
    tokio::time::advance(std::time::Duration::from_secs(61)).await;

    r.harness.push(Role::Reviewer, Script::new(approve()).steps(50, 1));
    r.factory.reconcile().await.unwrap();
    assert!(r.tracker.task(&key).run.review_breach.expect("recorded").parked);

    // A person fixes the PR and moves the task back to review.
    r.codehost.push_to(&pr);
    r.tracker.set_status(&key, Status::InReview);
    tokio::time::advance(std::time::Duration::from_secs(3600)).await;
    r.harness.push(Role::Reviewer, Script::new(approve()));
    let done = r.factory.reconcile().await.unwrap();
    assert_eq!(done.reviewed, vec![key.0.clone()], "{done:?}");
    assert!(done.breached.is_empty(), "{done:?}");
    // A reused name would hit the revoked reviewer's sub-agent and fail with Forbidden, so a verdict proves a fresh one.
    let agents = r.tracker.agents();
    for name in ["factory/trail-1-a1-r1-1", "factory/trail-1-a1-r1-2"] {
        assert!(agents.iter().any(|a| a == name), "{name} in {agents:?}");
    }
    assert_ne!(r.tracker.task(&key).status, Status::NeedsInput);
}

#[tokio::test(start_paused = true)]
async fn a_breach_park_finished_from_open_claims_the_task_first() {
    let (r, key, _) = breaching_rig().await;
    // The claim fails after the reopen: the task is left Open.
    r.tracker.fail_next("factory", TrackerOp::Claim, 1);
    let _ = r.factory.reconcile().await;
    let task = r.tracker.task(&key);
    assert_eq!(task.status, Status::Open);
    assert!(!task.run.review_breach.expect("recorded before the reopen").parked);

    let done = r.factory.reconcile().await.unwrap();
    assert_eq!(done.breached, std::slice::from_ref(&key.0));
    let task = r.tracker.task(&key);
    assert_eq!(task.status, Status::NeedsInput);
    assert!(task.run.review_breach.unwrap().parked);
}

#[tokio::test(start_paused = true)]
async fn a_task_whose_breach_park_failed_is_not_started_as_rework() {
    let (r, key, _) = breaching_rig().await;
    r.tracker.fail_next("factory", TrackerOp::Claim, 1);
    let _ = r.factory.reconcile().await;
    assert_eq!(r.tracker.task(&key).status, Status::Open);

    // The task is Open and ready, but its park is owed: no worker starts on it.
    r.harness.push(Role::Worker, Script::new(changes()));
    let started = r.factory.tick().await.unwrap();
    assert!(started.is_empty(), "{started:?}");
    assert_eq!(r.tracker.task(&key).status, Status::Open);

    let done = r.factory.reconcile().await.unwrap();
    assert_eq!(done.breached, std::slice::from_ref(&key.0));
    assert_eq!(r.tracker.task(&key).status, Status::NeedsInput);
}

#[tokio::test(start_paused = true)]
async fn a_breach_park_is_finished_while_the_code_host_is_paused() {
    let (r, key, _) = breaching_rig().await;
    r.tracker.fail_next("factory", TrackerOp::Claim, 1);
    let _ = r.factory.reconcile().await;
    assert_eq!(r.tracker.task(&key).status, Status::Open);

    // The park needs only the tracker, so a nearly spent rate limit doesn't hold it back.
    let resets_at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64 + 3600;
    r.codehost.set_rate_limit(Some(trailhead_factory::RateLimit { limit: 5000, remaining: 400, resets_at }));
    let done = r.factory.reconcile().await.unwrap();
    assert_eq!(done.breached, std::slice::from_ref(&key.0));
    assert_eq!(r.tracker.task(&key).status, Status::NeedsInput);
}

#[tokio::test(start_paused = true)]
async fn a_breach_whose_reopen_failed_is_settled_by_the_next_review() {
    let (r, key, _) = breaching_rig().await;
    r.tracker.fail_next("factory", TrackerOp::Reopen, 1);
    let _ = r.factory.reconcile().await;
    let task = r.tracker.task(&key);
    assert_eq!(task.status, Status::InReview);
    assert!(!task.run.review_breach.expect("recorded").parked);

    // The review runs again and asks for changes, which reopens the task for a rework.
    tokio::time::advance(std::time::Duration::from_secs(3600)).await;
    r.harness.push(Role::Reviewer, Script::new(request_changes("tidy")));
    r.factory.reconcile().await.unwrap();
    assert!(r.tracker.task(&key).run.review_breach.unwrap().parked, "the review settled the breach");
    assert_eq!(r.tracker.task(&key).status, Status::InReview);

    let done = r.factory.reconcile().await.unwrap();
    assert!(done.breached.is_empty(), "{done:?}");
    assert_eq!(r.tracker.task(&key).status, Status::InReview, "left for the rework, not parked for the old breach");
}

#[tokio::test(start_paused = true)]
async fn an_answered_breach_question_is_not_asked_again_after_a_failed_ask() {
    let (r, key, _) = breaching_rig().await;
    // The mark is written before the ask, so no later report is left to fail; the ask is what fails here.
    r.tracker.fail_next("factory", TrackerOp::Ask, 1);
    let _ = r.factory.reconcile().await;
    let breach = r.tracker.task(&key).run.review_breach.unwrap();
    assert!(!breach.parked, "taken back when the ask failed");

    r.factory.reconcile().await.unwrap();
    let task = r.tracker.task(&key);
    assert_eq!(task.status, Status::NeedsInput);
    assert!(task.run.review_breach.unwrap().parked);

    // A person answers: the task reopens, and reconcile doesn't park it again.
    r.tracker.set_status(&key, Status::Open);
    let done = r.factory.reconcile().await.unwrap();
    assert!(done.breached.is_empty(), "{done:?}");
    let questions = r.tracker.comments(&key).into_iter().filter(|c| c.kind == "question").count();
    assert_eq!(questions, 1);
}

#[tokio::test]
async fn a_request_from_an_earlier_attempt_costs_no_host_call() {
    let mut r = rig();
    r.factory = r.factory.with_codehost(Arc::new(r.codehost.clone()));
    let key = r.tracker.add_task("TRAIL", "Add a greeting", "Acceptance: `hi()` exists.");
    r.harness.push(Role::Worker, Script::new(changes()));
    r.harness.push(Role::Reviewer, Script::new(request_changes("Add a test for `hi()`.")));
    r.factory.tick().await.unwrap();
    // The rework runs as attempt 2 but its review doesn't finish, so the attempt-1 request is still the pending one.
    r.harness.push(Role::Worker, Script::new(changes()));
    r.harness.push(Role::Reviewer, Script::new(RunOutcome::Failed { reason: "control plane died".into() }));
    r.factory.tick().await.unwrap();
    let task = r.tracker.task(&key);
    assert_eq!(task.run.attempt, Some(2));
    assert!(task.run.pending_changes().is_some_and(|c| c.attempt == 1), "{:?}", task.run);

    r.tracker.set_status(&key, Status::InReview);
    let (heads, cis) = (r.codehost.calls("head"), r.codehost.calls("ci"));
    r.factory.reconcile().await.unwrap();
    // Measured for one reconcile: no `head` lookup at all (the old request's recorded head is never asked for, and the
    // review's staleness check needs none here) and two `ci` lookups for the CI state.
    assert_eq!(r.codehost.calls("head") - heads, 0, "head lookups");
    assert_eq!(r.codehost.calls("ci") - cis, 2, "ci lookups");
}

#[tokio::test(start_paused = true)]
async fn a_reviewer_lost_after_spending_records_the_spend_and_counts_an_infrastructure_failure() {
    let r = rig();
    let key = r.tracker.add_task("TRAIL", "Dropped review", "");
    r.harness.push(Role::Worker, Script::new(changes()));
    r.harness.push(Role::Reviewer, Script::new(RunOutcome::Failed { reason: "control plane died".into() }));
    let ran = r.factory.run_task(&r.tracker.task(&key)).await.unwrap();
    assert!(matches!(ran, Outcome::AwaitingReview { .. }), "{ran:?}");
    let before = r.tracker.task(&key).run.spend.unwrap_or_default();
    let rounds = r.tracker.task(&key).run.review_rounds;
    assert_eq!(r.tracker.task(&key).run.infra_failures, Some(1));

    tokio::time::advance(std::time::Duration::from_secs(61)).await;
    r.harness.push(Role::Reviewer, Script::new(approve()).steps(1, 100_000).hang());
    r.daemon.fail_runs_midway(1, "connection lost");
    let done = r.factory.reconcile().await.unwrap();
    assert!(done.reviewed.is_empty(), "{done:?}");
    let task = r.tracker.task(&key);
    assert_eq!(task.status, Status::InReview, "retried");
    assert_eq!(task.run.review_rounds, rounds, "the failed round is given back");
    assert!(
        task.run.spend.is_some_and(|s| s > before),
        "the lost review's spend is recorded: {:?} vs {before:?}",
        task.run.spend
    );
    assert_eq!(task.run.infra_failures, Some(2));
}

/// A task in review whose conflict rework has run and whose reviewer asked for changes, with the one write that
/// counts that round (`request_rework`'s report) failing (TRAIL-322). It is the factory's third report in the tick
/// (`fail_after` skips the first two); when that order changes, change the count.
async fn interrupted_request_for_changes(r: &Rig, key: &TaskKey) {
    r.harness.push(Role::Worker, Script::new(changes_to("docs/b.md")));
    r.harness.push(Role::Reviewer, Script::new(request_changes("Add a test.")));
    r.tracker.fail_after("factory", TrackerOp::Report, 2, 1);
    r.factory.tick().await.unwrap_err();
    let task = r.tracker.task(key);
    assert_eq!(task.run.review_rounds, Some(1), "the interrupted round isn't counted");
    assert!(
        task.run.pending_changes().is_some_and(|c| !c.kind.is_review()),
        "the conflict's changes are still pending"
    );
}

async fn conflicted_in_review() -> Rig {
    let (r, queue) = queued_rig();
    let (key, pr) = reviewed(&r, &queue, 1, "docs/a.md").await;
    assert_eq!(r.tracker.task(&key).run.review_rounds, Some(1));
    r.codehost.set_mergeable(&pr, Some(false));
    r.factory.reconcile().await.unwrap();
    assert!(r.tracker.task(&key).run.pending_changes().is_some_and(|c| !c.kind.is_review()));
    r
}

#[tokio::test(start_paused = true)]
async fn an_interrupted_request_for_changes_after_a_conflict_rework_leaves_the_round_uncounted() {
    let r = conflicted_in_review().await;
    let key = TaskKey("TRAIL-2".into());
    interrupted_request_for_changes(&r, &key).await;
    let reviewers = r.harness.contexts().iter().filter(|c| c.role == Role::Reviewer).count();
    assert_eq!(reviewers, 2, "the round-2 reviewer ran");
}

/// The reviewer's verdict is recorded but its request never was. The tick finds the conflict gone and
/// `settle_gone_conflict` records the verdict as the request, since a handoff would
/// answer the verdict (TRAIL-1418, TRAIL-1466); reconcile then only confirms the round is counted once, with no
/// second review and no use of the revoked reviewer's name.
#[tokio::test(start_paused = true)]
async fn an_interrupted_request_for_changes_after_a_conflict_rework_counts_the_round_once_when_resumed() {
    let r = conflicted_in_review().await;
    let key = TaskKey("TRAIL-2".into());
    interrupted_request_for_changes(&r, &key).await;
    assert!(r.tracker.is_revoked("factory/trail-2-a2-r2"), "the interrupted reviewer's sub-agent");

    r.factory.tick().await.unwrap();
    r.factory.reconcile().await.unwrap();
    let task = r.tracker.task(&key);
    assert_eq!(task.run.infra_failures, None, "no review was run again");
    assert_eq!(task.run.review_rounds, Some(2), "the first review and this one, counted once");
    assert!(task.run.pending_changes().is_some_and(|c| c.kind.is_review()), "the review's changes are now pending");
    let reviewers = r.harness.contexts().iter().filter(|c| c.role == Role::Reviewer).count();
    assert_eq!(reviewers, 2, "no third reviewer");
}

/// TRAIL-1466: the tick that finds the conflict gone under a newer verdict takes the verdict up as the request, so the
/// next tick doesn't settle the same task again.
#[tokio::test(start_paused = true)]
async fn a_superseded_gone_conflict_takes_the_verdict_up_on_the_tick_and_isnt_settled_again() {
    let r = conflicted_in_review().await;
    let key = TaskKey("TRAIL-2".into());
    interrupted_request_for_changes(&r, &key).await;

    r.factory.tick().await.unwrap();
    let task = r.tracker.task(&key);
    assert!(task.run.pending_changes().is_some_and(|c| c.kind.is_review()), "{:?}", task.run);
    let again = r.factory.tick().await.unwrap();
    assert!(
        !again.iter().any(|(k, o)| k.key == key && matches!(o, Outcome::Settled { .. })),
        "settled again: {again:?}"
    );
}

#[tokio::test]
async fn reconciling_a_reviewed_task_at_its_reviewed_head_looks_up_the_head_once() {
    let mut r = rig();
    r.factory = r.factory.with_codehost(Arc::new(r.codehost.clone()));
    let key = r.tracker.add_task("TRAIL", "Add a greeting", "Acceptance: `hi()` exists.");
    r.harness.push(Role::Worker, Script::new(changes()));
    r.harness.push(Role::Reviewer, Script::new(approve()));
    r.factory.tick().await.unwrap();
    r.tracker.set_status(&key, Status::InReview);

    let (heads, cis, verdict_checks) =
        (r.codehost.calls("head"), r.codehost.calls("ci"), r.codehost.calls("carries_verdict"));
    r.factory.reconcile().await.unwrap();
    // The head the PR's state showed is the reviewed one, so the staleness check asks nothing more; the one lookup
    // left is inside `ci`, as on GitHub (the fake counts it as a `ci` call, not a `head` call).
    assert_eq!(r.codehost.calls("carries_verdict"), verdict_checks);
    assert_eq!(r.codehost.calls("head"), heads);
    assert_eq!(r.codehost.calls("ci"), cis + 1);
}

#[tokio::test]
async fn a_request_for_changes_still_pending_is_checked_against_the_head_the_pr_state_showed() {
    let mut r = rig();
    r.factory = r.factory.with_codehost(Arc::new(r.codehost.clone()));
    let key = r.tracker.add_task("TRAIL", "Add a greeting", "Acceptance: `hi()` exists.");
    r.harness.push(Role::Worker, Script::new(changes()));
    r.harness.push(Role::Reviewer, Script::new(request_changes("Add a test for `hi()`.")));
    r.factory.tick().await.unwrap();
    let task = r.tracker.task(&key);
    let pending = task.run.pending_changes().expect("the request is recorded");
    assert!(pending.attempt == task.run.attempt.unwrap_or(1) && pending.head.is_some(), "{:?}", task.run);
    r.tracker.set_status(&key, Status::InReview);

    let before = r.codehost.calls("head");
    r.factory.reconcile().await.unwrap();
    // The pending-change check reuses the head from the PR's state, so nothing is looked up for it.
    assert_eq!(r.codehost.calls("head"), before);
}

#[tokio::test]
async fn failed_ci_does_not_hold_back_a_review_while_a_request_is_pending_on_this_attempt() {
    let mut r = rig();
    r.factory = r.factory.with_codehost(Arc::new(r.codehost.clone()));
    let _key = r.tracker.add_task("TRAIL", "Add a greeting", "Acceptance: `hi()` exists.");
    r.harness.push(Role::Worker, Script::new(changes()));
    r.harness.push(Role::Reviewer, Script::new(request_changes("Add a test for `hi()`.")));
    let ran = r.factory.tick().await.unwrap();
    let Outcome::Reviewed { pr, .. } = &ran[0].1 else { panic!("{:?}", ran[0].1) };

    // A person pushes before the worker answers, and CI fails on their head. The request for this attempt is still
    // recorded, so no rework is asked for: the review is owed and runs.
    r.codehost.push_to(pr);
    r.codehost.set_ci(pr, CiState::Failed { checks: vec!["test".into()] });
    r.harness.push(Role::Reviewer, Script::new(approve()));
    r.factory.reconcile().await.unwrap();
    let reviews = r.harness.contexts().into_iter().filter(|c| c.role == Role::Reviewer).count();
    assert_eq!(reviews, 2, "the review ran again on the person's head");
}

#[tokio::test(start_paused = true)]
async fn a_reviewer_sandbox_short_of_room_is_waited_out_not_counted() {
    let r = rig_with(&CONFIG.replace("name = \"trailhead\"", "name = \"trailhead\"\nmax_infra_failures = 2"));
    let key = r.tracker.add_task("TRAIL", "Waits for room", "");
    r.harness.push(Role::Worker, Script::new(changes()));
    r.harness.push(Role::Reviewer, Script::new(RunOutcome::Failed { reason: "control plane died".into() }));
    let ran = r.factory.run_task(&r.tracker.task(&key)).await.unwrap();
    assert!(matches!(ran, Outcome::AwaitingReview { .. }), "{ran:?}");
    let rounds = r.tracker.task(&key).run.review_rounds;

    r.daemon.unavailable_runs(3, "out of disk");
    let secs = std::time::Duration::from_secs;
    for n in 1..=3 {
        // Past the setback the last failure left, so this pass runs a review.
        tokio::time::advance(secs(3600)).await;
        let before = r.daemon.requests().len();
        r.factory.reconcile().await.unwrap();
        assert_eq!(r.daemon.requests().len(), before + 1, "wait {n} ran a review");
        let task = r.tracker.task(&key);
        assert_eq!(task.status, Status::InReview, "wait {n} doesn't park, though max_infra_failures is 2");
        assert_eq!(task.run.infra_failures, Some(1), "a wait adds nothing to the count the first failure left");
        assert_eq!(task.run.review_rounds, rounds, "the round is given back");
    }
    assert!(r.tracker.comments(&key).iter().all(|c| c.kind != "question"));
}

#[tokio::test(start_paused = true)]
async fn a_reviewer_sandbox_short_of_room_for_too_long_parks_with_the_resource_wait_question() {
    const WAITS: usize = trailhead_control::MAX_RESOURCE_WAITS as usize;
    let r = rig_with(&CONFIG.replace("name = \"trailhead\"", "name = \"trailhead\"\nmax_infra_failures = 2"));
    let key = r.tracker.add_task("TRAIL", "Never finds room", "");
    r.harness.push(Role::Worker, Script::new(changes()));
    r.harness.push(Role::Reviewer, Script::new(RunOutcome::Failed { reason: "control plane died".into() }));
    let ran = r.factory.run_task(&r.tracker.task(&key)).await.unwrap();
    assert!(matches!(ran, Outcome::AwaitingReview { .. }), "{ran:?}");

    r.daemon.unavailable_runs(WAITS, "out of disk");
    for n in 1..=WAITS {
        tokio::time::advance(std::time::Duration::from_secs(3600)).await;
        let before = r.daemon.requests().len();
        r.factory.reconcile().await.unwrap();
        assert_eq!(r.daemon.requests().len(), before + 1, "wait {n} ran a review");
        if n < WAITS {
            assert_eq!(r.tracker.task(&key).status, Status::InReview, "wait {n} doesn't park");
        }
    }
    let task = r.tracker.task(&key);
    assert_eq!(task.status, Status::NeedsInput, "{WAITS} waits in a row park the task");
    let question = trailhead_factory::messages::resource_wait_question(WAITS as u32, "unavailable: out of disk");
    let asked: Vec<_> = r.tracker.comments(&key).into_iter().filter(|c| c.kind == "question").collect();
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert!(asked[0].body.contains(&question), "{:?}", asked[0].body);
}

#[tokio::test(start_paused = true)]
async fn a_breach_park_bumps_the_retries_the_reviewer_was_named_from_not_the_callers_snapshot() {
    let (r, key, pr) = breaching_rig().await;
    // The caller's snapshot is older than the tracker's: the reviewer is named from the tracker's count.
    let stale = r.tracker.task(&key);
    let update = trailhead_factory::RunPatch { retries: trailhead_factory::Patch::Set(2), ..Default::default() };
    r.tracker.report(&key, update).await.unwrap();

    let attempt = stale.run.attempt.unwrap_or(1);
    let outcome = r.factory.review(&stale, &pr, attempt, &[]).await.unwrap();
    assert!(matches!(outcome, Outcome::Parked { .. }), "{outcome:?}");
    assert_eq!(r.tracker.task(&key).run.retries, Some(3), "the bump lands on the count the reviewer's name used");
}

#[tokio::test(start_paused = true)]
async fn a_review_rounds_park_bumps_the_retries_the_reviewer_was_named_from_not_the_callers_snapshot() {
    let r = rig_with(&CONFIG.replace("name = \"trailhead\"", "name = \"trailhead\"\nmax_review_rounds = 1"));
    let key = r.tracker.add_task("TRAIL", "Add a greeting", "");
    r.harness.push(Role::Worker, Script::new(changes()));
    let ran = r.factory.run_task(&r.tracker.task(&key)).await.unwrap();
    assert!(matches!(ran, Outcome::AwaitingReview { .. }), "{ran:?}");
    let pr = r.tracker.task(&key).run.pr.expect("a PR");
    tokio::time::advance(std::time::Duration::from_secs(61)).await;
    r.harness.push(Role::Reviewer, Script::new(request_changes("Add a test.")));

    // The caller's snapshot is older than the tracker's: the reviewer is named from the tracker's count.
    let stale = r.tracker.task(&key);
    let update = trailhead_factory::RunPatch { retries: trailhead_factory::Patch::Set(2), ..Default::default() };
    r.tracker.report(&key, update).await.unwrap();

    let attempt = stale.run.attempt.unwrap_or(1);
    let outcome = r.factory.review(&stale, &pr, attempt, &[]).await.unwrap();
    assert!(matches!(outcome, Outcome::Reviewed { .. }), "{outcome:?}");
    let task = r.tracker.task(&key);
    assert_eq!(task.status, Status::NeedsInput, "the round limit parks the task");
    assert_eq!(task.run.retries, Some(3), "the bump lands on the count the reviewer's name used");
    assert!(task.run.changes_requested.as_ref().is_some_and(|c| c.settled));
}

#[tokio::test(start_paused = true)]
async fn a_review_that_cant_be_recorded_gives_its_round_back_and_is_run_again() {
    let r = rig();
    let key = r.tracker.add_task("TRAIL", "Unrecorded review", "");
    r.harness.push(Role::Worker, Script::new(changes()));
    r.harness.push(Role::Reviewer, Script::new(approve()));
    let reviewer = format!("factory/{}", trailhead_factory::review_name(&key, 1, 1));
    r.tracker.fail_next(&reviewer, TrackerOp::Report, 1);
    let ran = r.factory.run_task(&r.tracker.task(&key)).await;
    assert!(ran.is_err(), "{ran:?}");
    let task = r.tracker.task(&key);
    assert_eq!(task.status, Status::InReview);
    assert_eq!(task.run.review_rounds.unwrap_or(0), 0, "the round is given back");
    assert_eq!(task.run.reviewed, None, "an unrecorded verdict isn't acted on");
    assert_eq!(task.run.infra_failures, Some(1));
    assert!(r.compute.sandboxes().iter().all(|s| !s.name.contains("-r1")), "the reviewer's sandbox is gone");

    tokio::time::advance(std::time::Duration::from_secs(61)).await;
    r.harness.push(Role::Reviewer, Script::new(approve()));
    let done = r.factory.reconcile().await.unwrap();
    assert_eq!(done.reviewed.len(), 1, "{done:?}");
    assert_eq!(r.tracker.task(&key).run.review_rounds, Some(1));
}

#[tokio::test(start_paused = true)]
async fn a_reviewer_refused_for_good_parks_at_once() {
    let r = rig();
    let key = r.tracker.add_task("TRAIL", "Refused review", "");
    r.harness.push(Role::Worker, Script::new(changes()));
    r.harness.push(Role::Reviewer, Script::new(RunOutcome::Failed { reason: "control plane died".into() }));
    let ran = r.factory.run_task(&r.tracker.task(&key)).await.unwrap();
    assert!(matches!(ran, Outcome::AwaitingReview { .. }), "{ran:?}");
    let rounds = r.tracker.task(&key).run.review_rounds;

    tokio::time::advance(std::time::Duration::from_secs(61)).await;
    r.daemon.reject_runs("400 Bad Request: no such model");
    r.factory.reconcile().await.unwrap();
    let task = r.tracker.task(&key);
    assert_eq!(task.status, Status::NeedsInput, "not retried up to max_infra_failures");
    assert_eq!(task.run.review_rounds, rounds);
    let questions: Vec<_> = r.tracker.comments(&key).into_iter().filter(|c| c.kind == "question").collect();
    assert_eq!(questions.len(), 1);
    assert!(questions[0].body.contains("refused a request") && questions[0].body.contains("no such model"));
}

#[tokio::test(start_paused = true)]
async fn a_review_whose_park_failed_waits_out_its_backoff_before_the_next_try() {
    let r = rig_with(&CONFIG.replace("name = \"trailhead\"", "name = \"trailhead\"\nmax_infra_failures = 1"));
    let key = r.tracker.add_task("TRAIL", "Unparked", "");
    r.harness.push(Role::Worker, Script::new(changes()));
    r.harness.push(Role::Reviewer, Script::new(RunOutcome::Failed { reason: "control plane died".into() }));
    r.tracker.fail_next("factory", TrackerOp::Reopen, 1);
    let ran = r.factory.run_task(&r.tracker.task(&key)).await.unwrap();
    assert!(matches!(ran, Outcome::AwaitingReview { .. }), "{ran:?}");
    assert_eq!(r.tracker.task(&key).status, Status::InReview, "the park failed");

    r.harness.push(Role::Reviewer, Script::new(approve()));
    let done = r.factory.reconcile().await.unwrap();
    assert!(done.reviewed.is_empty(), "not reviewed again at once: {done:?}");
    tokio::time::advance(std::time::Duration::from_secs(61)).await;
    let done = r.factory.reconcile().await.unwrap();
    assert_eq!(done.reviewed.len(), 1, "{done:?}");
}

/// The host never works `mergeable` out. The check before a conflict rework reads the PR once, then waits before
/// each re-read, so it asks 1 + 3 times over 10 seconds rather than re-reading at once (TRAIL-1341).
#[tokio::test(start_paused = true)]
async fn the_pre_rework_check_waits_before_every_re_read_of_mergeable() {
    let r = conflicted_in_review().await;
    let key = TaskKey("TRAIL-2".into());
    let pr = r.tracker.task(&key).run.pr.expect("a PR");
    r.codehost.set_mergeable(&pr, None);
    r.harness.push(Role::Worker, Script::new(changes_to("docs/b.md")));
    r.harness.push(Role::Reviewer, Script::new(approve()));
    let (calls, start) = (r.codehost.calls("pr_state"), tokio::time::Instant::now());
    r.factory.tick().await.unwrap();
    // The pre-rework check asks 1 + 3 times; the worker's publish then asks 4 more, each after a wait.
    assert_eq!(r.codehost.calls("pr_state") - calls, 4 + 4, "no read without a wait before it");
    assert_eq!(start.elapsed().as_secs(), 10 + 10, "both checks wait out the whole backoff");
}
