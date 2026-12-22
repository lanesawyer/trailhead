use trailhead_factory::{RaiseGrade, Role, RunOutcome, Status, VerdictKind};
use trailhead_testkit::{Script, TrackerOp};

use crate::common::*;

#[tokio::test]
async fn an_ungraded_task_is_skipped_and_reported_once_until_a_human_grades_it() {
    let (r, queue) = queued_rig();
    let key = r.tracker.add_subtask(&queue, "Document it", "");
    r.harness.push(Role::Worker, Script::new(changes_to("docs/a.md")));
    r.harness.push(Role::Reviewer, Script::new(approve()));

    for _ in 0..3 {
        assert!(r.factory.tick().await.unwrap().is_empty());
    }
    assert_eq!(r.tracker.task(&key).status, Status::Open);
    assert_eq!(notes(&r, &key), ["no grade; set one to queue it"], "said once, not on every poll");
    assert_eq!(r.tracker.task(&key).run.ungraded, Some(true), "recorded, so a restart doesn't say it again");

    r.tracker.set_grade(&key, 1);
    let ran = r.factory.tick().await.unwrap();
    assert_eq!(ran.len(), 1);
    assert_eq!(r.tracker.task(&key).status, Status::InReview);
    assert_ne!(r.tracker.task(&key).run.ungraded, Some(true), "graded, so the flag is cleared");
}

#[tokio::test]
async fn a_task_whose_grade_is_cleared_is_reported_ungraded_again() {
    let (r, queue) = queued_rig();
    let key = r.tracker.add_subtask(&queue, "Document it", "");
    r.harness.push(Role::Worker, Script::new(changes_to("docs/a.md")));
    r.harness.push(Role::Reviewer, Script::new(approve()));
    assert!(r.factory.tick().await.unwrap().is_empty());
    assert_eq!(r.tracker.task(&key).run.ungraded, Some(true));

    // Graded and picked up, the flag is cleared.
    r.tracker.set_grade(&key, 1);
    assert_eq!(r.factory.tick().await.unwrap().len(), 1);
    assert_ne!(r.tracker.task(&key).run.ungraded, Some(true));

    // Reopened with its grade taken away, it's said again.
    r.tracker.set_status(&key, Status::Open);
    r.tracker.clear_grade(&key);
    assert!(r.factory.tick().await.unwrap().is_empty());
    assert_eq!(notes(&r, &key), ["no grade; set one to queue it", "no grade; set one to queue it"]);
    assert_eq!(r.tracker.task(&key).run.ungraded, Some(true));
}

#[tokio::test]
async fn ungraded_tasks_dont_crowd_graded_ones_out_of_the_cap() {
    let (r, queue) = queued_rig();
    let first = r.tracker.add_subtask(&queue, "Ungraded", "");
    let second = r.tracker.add_subtask(&queue, "Graded", "");
    r.tracker.set_grade(&second, 1);
    r.harness.push(Role::Worker, Script::new(changes_to("docs/a.md")));
    r.harness.push(Role::Reviewer, Script::new(approve()));
    let ran = r.factory.tick().await.unwrap();
    assert_eq!(ran.len(), 1);
    assert_eq!(ran[0].0.key, second);
    assert_eq!(r.tracker.task(&first).status, Status::Open);
}

#[tokio::test]
async fn a_grade_one_task_that_changes_cargo_toml_is_raised_to_three() {
    let (r, queue) = queued_rig();
    let key = r.tracker.add_subtask(&queue, "Bump a dependency", "");
    r.tracker.set_grade(&key, 1);
    r.harness.push(Role::Worker, Script::new(changes_to("Cargo.toml")));
    r.harness.push(Role::Reviewer, Script::new(approve()));
    r.factory.tick().await.unwrap();

    let task = r.tracker.task(&key);
    assert_eq!(task.grade, Grade::new(3), "the task is raised to match the PR");
    let grade = task.run.grade.expect("recorded in the factory metadata");
    assert_eq!((grade.grade, grade.task), (gr(3), Grade::new(1)));
    assert_eq!(grade.reasons, ["Cargo.toml changed"]);
    assert_eq!(notes(&r, &key), ["Raised to grade 3 (task was 1): Cargo.toml changed"]);
    let comment = r.codehost.prs()[0].comments[0].clone();
    assert!(comment.ends_with("\n\nGrade 3 (task was 1; Cargo.toml changed)"), "{comment}");

    // A rework's review sees the same PR and neither raises nor notes again.
    r.harness.push(Role::Reviewer, Script::new(approve()));
    let shown = r.tracker.task(&key);
    r.factory.review(&shown, shown.run.pr.as_ref().unwrap(), 1, &[]).await.unwrap();
    assert_eq!(notes(&r, &key).len(), 1);
    let comment = r.codehost.prs()[0].comments[1].clone();
    assert!(comment.ends_with("\n\nGrade 3 (task was 1; Cargo.toml changed)"), "{comment}");
}

#[tokio::test]
async fn a_docs_only_change_keeps_the_tasks_grade() {
    let (r, queue) = queued_rig();
    let key = r.tracker.add_subtask(&queue, "Document it", "");
    r.tracker.set_grade(&key, 1);
    r.harness.push(Role::Worker, Script::new(changes_to("docs/a.md")));
    r.harness.push(Role::Reviewer, Script::new(approve()));
    r.factory.tick().await.unwrap();
    assert_eq!(r.tracker.task(&key).grade, Grade::new(1));
    assert!(notes(&r, &key).is_empty());
    assert!(r.codehost.prs()[0].comments[0].ends_with("\n\nGrade 1"));
}

#[tokio::test]
async fn a_reviewer_can_raise_the_grade() {
    let (r, queue) = queued_rig();
    let key = r.tracker.add_subtask(&queue, "Document it", "");
    r.tracker.set_grade(&key, 1);
    r.harness.push(Role::Worker, Script::new(changes_to("docs/a.md")));
    let raise = RaiseGrade { grade: gr(4), reason: "the docs change the token policy".into() };
    let verdict = RunOutcome::Verdict {
        kind: VerdictKind::Approve,
        body: "Fine.".into(),
        follow_ups: vec![],
        raise_grade: Some(raise),
        pr_title: None,
    };
    r.harness.push(Role::Reviewer, Script::new(verdict));
    r.factory.tick().await.unwrap();

    let task = r.tracker.task(&key);
    assert_eq!(task.grade, Grade::new(4));
    assert_eq!(task.run.grade.map(|g| (g.grade, g.task)), Some((gr(4), Grade::new(1))));
    assert_eq!(
        notes(&r, &key),
        ["Raised to grade 4 (task was 1): the reviewer raised it: the docs change the token policy"]
    );
    let comment = r.codehost.prs()[0].comments[0].clone();
    assert!(
        comment.ends_with("\n\nGrade 4 (task was 1; the reviewer raised it: the docs change the token policy)"),
        "{comment}"
    );
}

/// The raise is on the task before the attempt is marked reviewed, so a control plane that stops or fails between the
/// two can't merge at the old grade (TRAIL-1746).
#[tokio::test(start_paused = true)]
async fn a_raise_outlives_a_review_that_couldnt_be_recorded() {
    let (r, queue) = queued_rig();
    let key = r.tracker.add_subtask(&queue, "Document it", "");
    r.tracker.set_grade(&key, 1);
    r.harness.push(Role::Worker, Script::new(changes_to("docs/a.md")));
    let raise = RaiseGrade { grade: gr(4), reason: "the docs change the token policy".into() };
    let verdict = RunOutcome::Verdict {
        kind: VerdictKind::Approve,
        body: "Fine.".into(),
        follow_ups: vec![],
        raise_grade: Some(raise),
        pr_title: None,
    };
    r.harness.push(Role::Reviewer, Script::new(verdict));
    let reviewer = format!("factory/{}", trailhead_factory::review_name(&key, 1, 1));
    r.tracker.fail_next(&reviewer, TrackerOp::Report, 1);
    r.factory.tick().await.unwrap_err();

    let task = r.tracker.task(&key);
    assert_eq!(task.run.reviewed, None, "the review wasn't recorded");
    assert_eq!(task.grade, Grade::new(4));

    // The next reviewer raises nothing, and the grade stands.
    tokio::time::advance(std::time::Duration::from_secs(3600)).await;
    r.harness.push(Role::Reviewer, Script::new(approve()));
    r.factory.reconcile().await.unwrap();
    let task = r.tracker.task(&key);
    assert_eq!(task.run.reviewed, task.run.attempt);
    assert_eq!((task.grade, task.run.grade.map(|g| g.grade)), (Grade::new(4), Some(gr(4))));
}

/// The verdict is in the tracker, so a host that won't take the PR comment doesn't have the PR reviewed again.
#[tokio::test(start_paused = true)]
async fn a_review_comment_the_host_wont_take_keeps_the_verdict() {
    let (r, queue) = queued_rig();
    let key = r.tracker.add_subtask(&queue, "Document it", "");
    r.tracker.set_grade(&key, 1);
    r.harness.push(Role::Worker, Script::new(changes_to("docs/a.md")));
    r.harness.push(Role::Reviewer, Script::new(approve()));
    r.codehost.flaky_comment(1_000);
    r.factory.tick().await.unwrap();
    let task = r.tracker.task(&key);
    assert_eq!(task.run.reviewed, task.run.attempt);
}

#[tokio::test]
async fn a_reviewer_cant_lower_the_grade() {
    let (r, queue) = queued_rig();
    let key = r.tracker.add_subtask(&queue, "Bump a dependency", "");
    r.tracker.set_grade(&key, 3);
    r.harness.push(Role::Worker, Script::new(changes_to("Cargo.toml")));
    let lower = RaiseGrade { grade: gr(1), reason: "trivial".into() };
    let verdict = RunOutcome::Verdict {
        kind: VerdictKind::Approve,
        body: "Fine.".into(),
        follow_ups: vec![],
        raise_grade: Some(lower),
        pr_title: None,
    };
    r.harness.push(Role::Reviewer, Script::new(verdict));
    r.factory.tick().await.unwrap();
    assert_eq!(r.tracker.task(&key).grade, Grade::new(3));
    assert!(r.codehost.prs()[0].comments[0].ends_with("\n\nGrade 3"));
}

#[tokio::test]
async fn a_failed_reviewer_revoke_doesnt_drop_the_verdict() {
    let (r, queue) = queued_rig();
    let key = r.tracker.add_subtask(&queue, "Document it", "");
    r.tracker.set_grade(&key, 1);
    r.harness.push(Role::Worker, Script::new(changes_to("docs/a.md")));
    let raise = RaiseGrade { grade: gr(4), reason: "the docs change the token policy".into() };
    let verdict = RunOutcome::Verdict {
        kind: VerdictKind::Approve,
        body: "Fine.".into(),
        follow_ups: vec![],
        raise_grade: Some(raise),
        pr_title: None,
    };
    r.harness.push(Role::Reviewer, Script::new(verdict));
    // The worker's revoke and the reviewer's both fail.
    r.tracker.fail_next("factory", TrackerOp::RevokeSubAgent, 2);
    r.factory.tick().await.unwrap();

    assert_eq!(r.tracker.task(&key).grade, Grade::new(4), "the verdict was still acted on");
}
