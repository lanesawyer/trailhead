mod common;

use std::collections::BTreeMap;

use common::Env;
use jiff::SignedDuration;
use jiff::civil::date;
use serde_json::json;
use trailhead_core::parse_at;
use trailhead_core::{
    CommentKind, Error, EventFilter, Grade, GradeFilter, MatchField, NewComment, NewProject, NewTask, Priority,
    ProjectPatch, ProjectStatus, SearchFilter, Status, TaskFilter, TaskKey, TaskPatch, TaskPlan, TaskSort, Verdict,
};

fn gr(n: u8) -> Grade {
    Grade::new(n).unwrap()
}

fn pr(n: u8) -> Priority {
    Priority::new(n).unwrap()
}

fn status(s: Status) -> TaskPatch {
    TaskPatch { status: Some(s), ..Default::default() }
}

fn comment(kind: CommentKind, body: &str) -> NewComment {
    NewComment::new(kind, body)
}

#[tokio::test]
async fn task_keys_are_sequential_per_project() {
    let env = Env::new().await;
    env.store
        .create_project(&env.human, NewProject { key: "web".into(), name: "Web".into(), ..Default::default() })
        .await
        .unwrap();
    assert_eq!(env.task("a").await.key, "AUTH-1");
    assert_eq!(env.task("b").await.key, "AUTH-2");
    let w = env.task_with(NewTask { project: "WEB".into(), title: "c".into(), ..Default::default() }).await;
    assert_eq!(w.key, "WEB-1");
    assert_eq!(env.store.get_task(&env.human, "auth-2").await.unwrap().title, "b");
}

#[tokio::test]
async fn ready_queue_orders_and_filters() {
    let env = Env::new().await;
    let low = env.task_with(NewTask { title: "low".into(), priority: Some(pr(4)), ..Default::default() }).await;
    let late = env
        .task_with(NewTask {
            title: "late".into(),
            priority: Some(pr(2)),
            due_at: Some(env.at_in(SignedDuration::from_hours(9 * 24))),
            ..Default::default()
        })
        .await;
    let soon = env
        .task_with(NewTask {
            title: "soon".into(),
            priority: Some(pr(2)),
            due_at: Some(env.at_in(SignedDuration::from_hours(24))),
            ..Default::default()
        })
        .await;
    let undated = env.task_with(NewTask { title: "undated".into(), priority: Some(pr(2)), ..Default::default() }).await;
    let urgent = env.task_with(NewTask { title: "urgent".into(), priority: Some(pr(1)), ..Default::default() }).await;
    assert_eq!(
        env.ready_keys().await,
        [urgent.key.clone(), soon.key.clone(), late.key.clone(), undated.key.clone(), low.key.clone()]
    );

    env.store.add_dependency(&env.human, &low.key, &urgent.key).await.unwrap();
    let agent = env.agent("a").await;
    env.store.claim(&agent, &soon.key, None).await.unwrap();
    env.store.update_task(&env.human, &late.key, status(Status::Done), None).await.unwrap();
    assert_eq!(env.ready_keys().await, [undated.key.clone(), low.key.clone()]);

    let err = env.store.claim(&agent, &urgent.key, None).await.unwrap_err();
    assert!(matches!(err, Error::BlockedBy(ref b) if b.len() == 1 && b[0].key == low.key));
    env.store.update_task(&env.human, &low.key, status(Status::Cancelled), None).await.unwrap();
    assert_eq!(env.ready_keys().await, [urgent.key.clone(), undated.key.clone()]);
}

/// `lower` blocking `upper`, with `lower` in `lower_is`.
async fn stack(env: &Env, lower_is: Status) -> (TaskKey, TaskKey) {
    let lower = env.task("lower layer").await.key;
    let upper = env.task("upper layer").await.key;
    env.store.add_dependency(&env.human, &lower, &upper).await.unwrap();
    if lower_is == Status::Approved {
        env.store.update_task(&env.human, &lower, status(Status::InReview), None).await.unwrap();
    }
    env.store.update_task(&env.human, &lower, status(lower_is), None).await.unwrap();
    (lower, upper)
}

fn blocked_by<T: std::fmt::Debug>(r: trailhead_core::Result<T>) -> Vec<TaskKey> {
    match r {
        Err(Error::BlockedBy(blockers)) => blockers.into_iter().map(|b| b.key).collect(),
        other => panic!("expected blocked_by, got {other:?}"),
    }
}

#[tokio::test]
async fn a_stacked_claim_goes_past_blockers_in_review_or_approved() {
    let env = Env::new().await;
    let agent = env.agent("a").await;
    for lower_is in [Status::InReview, Status::Approved] {
        let (lower, upper) = stack(&env, lower_is).await;
        assert_eq!(blocked_by(env.store.claim(&agent, &upper, None).await), std::slice::from_ref(&lower));
        let untouched = env.store.task_detail(&env.human, &upper).await.unwrap();
        assert_eq!((untouched.task.status, untouched.claim.is_none()), (Status::Open, true));
        assert!(!env.ready_keys().await.contains(&upper), "stacking doesn't put it in the ready queue");

        let claimed = env.store.claim_stacked(&agent, &upper, None).await.unwrap();
        assert_eq!((claimed.task.status, claimed.claim.holder_id), (Status::InProgress, agent.actor_id()));
        assert_eq!(env.store.task_detail(&env.human, &upper).await.unwrap().blocked_by, [lower]);
    }
}

#[tokio::test]
async fn a_plain_claim_goes_ahead_once_every_blocker_is_finished() {
    let env = Env::new().await;
    let agent = env.agent("a").await;
    for lower_is in [Status::Done, Status::Cancelled] {
        let (_, upper) = stack(&env, lower_is).await;
        let claimed = env.store.claim(&agent, &upper, None).await.unwrap();
        assert_eq!((claimed.task.status, claimed.claim.holder_id), (Status::InProgress, agent.actor_id()));
    }
}

#[tokio::test]
async fn a_stacked_claim_is_refused_by_the_blockers_not_up_for_review() {
    let env = Env::new().await;
    let agent = env.agent("a").await;
    for lower_is in [Status::Open, Status::InProgress, Status::NeedsInput] {
        let (lower, upper) = stack(&env, lower_is).await;
        assert_eq!(blocked_by(env.store.claim_stacked(&agent, &upper, None).await), [lower]);
    }

    let (in_review, upper) = stack(&env, Status::InReview).await;
    let open = env.task("not started").await.key;
    env.store.add_dependency(&env.human, &open, &upper).await.unwrap();
    assert_eq!(blocked_by(env.store.claim(&agent, &upper, None).await), [in_review, open.clone()]);
    assert_eq!(blocked_by(env.store.claim_stacked(&agent, &upper, None).await), [open]);
    assert_eq!(env.store.get_task(&env.human, &upper).await.unwrap().status, Status::Open);
}

#[tokio::test]
async fn reworks_and_stacked_claims() {
    let env = Env::new().await;
    let agent = env.agent("a").await;
    let changes = || NewComment::review(Verdict::RequestChanges, "fix it");
    let (lower, upper) = stack(&env, Status::InReview).await;

    // Changes requested on both layers: the upper one's rework is claimed stacked.
    env.store.add_comment(&env.human, &lower, changes()).await.unwrap();
    env.store.update_task(&env.human, &upper, status(Status::InReview), None).await.unwrap();
    env.store.add_comment(&env.human, &upper, changes()).await.unwrap();
    assert_eq!(blocked_by(env.store.claim(&agent, &upper, None).await), std::slice::from_ref(&lower));
    env.store.claim_stacked(&agent, &upper, None).await.unwrap();
    env.store.release(&agent, &upper).await.unwrap();

    // Once someone takes the lower layer's rework, the layer above waits for it.
    env.store.claim(&env.agent("b").await, &lower, None).await.unwrap();
    assert_eq!(blocked_by(env.store.claim_stacked(&agent, &upper, None).await), [lower]);
}

#[tokio::test]
async fn a_stacked_claim_keeps_the_other_rules_of_a_claim() {
    let env = Env::new().await;
    let (a, b) = (env.agent("a").await, env.agent("b").await);
    let free = env.task("nothing to stack on").await.key;
    assert_eq!(env.store.claim_stacked(&a, &free, None).await.unwrap().task.status, Status::InProgress);

    let (_, upper) = stack(&env, Status::InReview).await;
    env.store.claim_stacked(&a, &upper, None).await.unwrap();
    assert!(matches!(env.store.claim_stacked(&b, &upper, None).await, Err(Error::ClaimHeld { .. })));
}

#[tokio::test]
async fn a_holder_claims_again_whatever_the_blockers_do_until_the_lease_lapses() {
    let env = Env::new().await;
    let agent = env.agent("a").await;
    let (lower, upper) = stack(&env, Status::InReview).await;
    let first = env.store.claim_stacked(&agent, &upper, Some(60)).await.unwrap().claim;
    env.store.update_task(&env.human, &lower, status(Status::InProgress), None).await.unwrap();

    env.advance(30);
    let again = env.store.claim(&agent, &upper, Some(60)).await.unwrap().claim;
    assert!(again.expires_at > first.expires_at);
    env.advance(20);
    let stacked = env.store.claim_stacked(&agent, &upper, Some(60)).await.unwrap().claim;
    assert!(stacked.expires_at > again.expires_at);

    env.advance(90);
    env.store.update_task(&env.human, &lower, status(Status::InReview), None).await.unwrap();
    assert_eq!(blocked_by(env.store.claim(&agent, &upper, None).await), [lower]);
}

#[tokio::test]
async fn expired_claims_free_the_task() {
    let env = Env::new().await;
    let t = env.task("lease").await;
    let a = env.agent("a").await;
    let b = env.agent("b").await;
    let claimed = env.store.claim(&a, &t.key, Some(60)).await.unwrap();
    assert_eq!(claimed.task.status, Status::InProgress);
    assert!(env.ready_keys().await.is_empty());
    match env.store.claim(&b, &t.key, None).await {
        Err(Error::ClaimHeld { holder, holder_id, .. }) => {
            assert_eq!(holder, "a");
            assert_eq!(holder_id, a.actor_id().to_string());
        }
        other => panic!("expected claim_held, got {other:?}"),
    }

    env.advance(40);
    env.store.renew(&a, &t.key, Some(60)).await.unwrap();
    env.advance(40);
    assert!(matches!(env.store.claim(&b, &t.key, None).await, Err(Error::ClaimHeld { .. })));

    env.advance(30);
    assert_eq!(env.ready_keys().await, vec![t.key.clone()]);
    let events = env
        .store
        .list_events(&env.human, EventFilter { task: Some(t.key.clone()), ..Default::default() })
        .await
        .unwrap();
    let expired = events.iter().find(|e| e.kind == "claim.expired").unwrap();
    assert_eq!(expired.actor_id, a.actor_id());
    assert!(matches!(env.store.renew(&a, &t.key, None).await, Err(Error::ClaimLost(_))));
    env.store.claim(&b, &t.key, None).await.unwrap();
}

#[tokio::test]
async fn ready_wakes_event_streams_only_when_it_frees_an_expired_claim() {
    let env = Env::new().await;
    let t = env.task("lease").await;
    let a = env.agent("a").await;
    env.store.claim(&a, &t.key, Some(60)).await.unwrap();
    let changes = env.store.changes();
    let seen = *changes.borrow();

    assert!(env.ready_keys().await.is_empty());
    assert_eq!(*changes.borrow(), seen, "a ready that changed nothing is only a read");

    env.advance(90);
    assert_eq!(env.ready_keys().await, vec![t.key.clone()]);
    assert_eq!(*changes.borrow(), seen + 1, "the expiry is an event");
    assert_eq!(env.ready_keys().await, vec![t.key.clone()]);
    assert_eq!(*changes.borrow(), seen + 1);
}

#[tokio::test]
async fn claim_ttl_comes_from_project_then_workspace() {
    let env = Env::new().await;
    let t = env.task("ttl").await;
    let a = env.agent("a").await;
    let c = env.store.claim(&a, &t.key, None).await.unwrap().claim;
    assert_eq!(c.expires_at.unwrap().duration_since(c.claimed_at), SignedDuration::from_mins(30));
    env.store
        .update_project(&env.human, "AUTH", ProjectPatch { claim_ttl: Some(Some(120)), ..Default::default() }, None)
        .await
        .unwrap();
    let c = env.store.renew(&a, &t.key, None).await.unwrap();
    assert_eq!(c.expires_at.unwrap().duration_since(env.now()), SignedDuration::from_secs(120));
    assert!(matches!(env.store.renew(&a, &t.key, Some(90_000)).await, Err(Error::Invalid(_))));
}

#[tokio::test]
async fn human_claims_never_expire_unless_given_a_ttl() {
    let env = Env::new().await;
    let t = env.task("mine").await;
    let a = env.agent("a").await;
    let c = env.store.claim(&env.human, &t.key, None).await.unwrap().claim;
    assert_eq!(c.expires_at, None);
    env.advance(30 * 86_400);
    assert_eq!(env.store.reap_expired_claims(&env.human).await.unwrap(), 0);
    assert!(env.ready_keys().await.is_empty());
    assert!(matches!(env.store.claim(&a, &t.key, None).await, Err(Error::ClaimHeld { expires_at: None, .. })));
    assert_eq!(env.store.renew(&env.human, &t.key, None).await.unwrap(), c);
    let held = env.store.my_claims(&env.human).await.unwrap();
    assert_eq!(held.len(), 1);
    assert_eq!(held[0].claim.expires_at, None);

    let leased = env.store.renew(&env.human, &t.key, Some(60)).await.unwrap();
    assert_eq!(leased.expires_at, Some(env.now() + SignedDuration::from_secs(60)));
    env.advance(61);
    env.store.claim(&a, &t.key, None).await.unwrap();
}

#[tokio::test]
async fn agents_respect_each_others_claims_but_humans_can_override() {
    let env = Env::new().await;
    let t = env.task("mine").await;
    let a = env.agent("a").await;
    let b = env.agent("b").await;
    env.store.claim(&a, &t.key, None).await.unwrap();
    let patch = TaskPatch { title: Some("hijack".into()), ..Default::default() };
    assert!(matches!(env.store.update_task(&b, &t.key, patch.clone(), None).await, Err(Error::ClaimHeld { .. })));
    assert!(matches!(env.store.release(&b, &t.key).await, Err(Error::NotClaimHolder)));
    env.store.update_task(&env.human, &t.key, patch, None).await.unwrap();
    let released = env.store.release(&env.human, &t.key).await.unwrap();
    assert_eq!(released.status, Status::Open);
}

#[tokio::test]
async fn finishing_drops_the_claim() {
    let env = Env::new().await;
    let t = env.task("finish").await;
    let a = env.agent("a").await;
    env.store.claim(&a, &t.key, None).await.unwrap();
    env.store.update_task(&a, &t.key, status(Status::Done), None).await.unwrap();
    assert!(env.store.task_detail(&env.human, &t.key).await.unwrap().claim.is_none());
    let reopened = env.store.update_task(&env.human, &t.key, status(Status::Open), None).await.unwrap();
    assert_eq!(reopened.status, Status::Open);
    assert!(matches!(
        env.store.update_task(&env.human, &t.key, status(Status::NeedsInput), None).await.map(|t| t.status),
        Ok(Status::NeedsInput)
    ));
    assert!(matches!(
        env.store.update_task(&env.human, &t.key, status(Status::InReview), None).await.map(|t| t.status),
        Ok(Status::InReview)
    ));
}

#[tokio::test]
async fn claim_takes_parked_and_reviewed_work_directly() {
    let env = Env::new().await;
    let a = env.agent("a").await;
    for to in [Status::NeedsInput, Status::InReview] {
        let t = env.task("take over").await;
        env.store.update_task(&env.human, &t.key, status(to), None).await.unwrap();
        let claimed = env.store.claim(&a, &t.key, None).await.unwrap();
        assert_eq!(claimed.task.status, Status::InProgress);
    }
}

#[tokio::test]
async fn review_requires_a_human() {
    let env = Env::new().await;
    env.store
        .update_project(&env.human, "AUTH", ProjectPatch { require_review: Some(true), ..Default::default() }, None)
        .await
        .unwrap();
    let t = env.task("reviewed").await;
    let a = env.agent("a").await;
    env.store.claim(&a, &t.key, None).await.unwrap();
    assert!(matches!(env.store.update_task(&a, &t.key, status(Status::Done), None).await, Err(Error::ReviewRequired)));
    env.store.update_task(&a, &t.key, status(Status::InReview), None).await.unwrap();
    assert!(matches!(env.store.update_task(&a, &t.key, status(Status::Done), None).await, Err(Error::ReviewRequired)));
    let done = env.store.update_task(&env.human, &t.key, status(Status::Done), None).await.unwrap();
    assert_eq!(done.status, Status::Done);
}

#[tokio::test]
async fn work_sent_for_review_keeps_needing_it_whatever_an_agent_moves_it_through() {
    let env = Env::new().await;
    let t = env.task("sent for review").await;
    let (a, b) = (env.agent("a").await, env.agent("b").await);
    env.store.claim(&a, &t.key, None).await.unwrap();
    env.store.update_task(&a, &t.key, status(Status::InReview), None).await.unwrap();
    assert!(
        matches!(env.store.update_task(&a, &t.key, status(Status::Done), None).await, Err(Error::ReviewRequired)),
        "in review, as before"
    );

    // Reopening and claiming takes the work over; it doesn't excuse it from review, for the agent or another.
    env.store.update_task(&a, &t.key, status(Status::Open), None).await.unwrap();
    env.store.claim(&a, &t.key, None).await.unwrap();
    assert!(
        matches!(env.store.update_task(&a, &t.key, status(Status::Done), None).await, Err(Error::ReviewRequired)),
        "reopened and claimed by the agent that sent it"
    );
    env.store.release(&a, &t.key).await.unwrap();
    env.store.claim(&b, &t.key, None).await.unwrap();
    assert!(
        matches!(env.store.update_task(&b, &t.key, status(Status::Done), None).await, Err(Error::ReviewRequired)),
        "or taken over by another"
    );
    env.store.update_task(&b, &t.key, status(Status::InReview), None).await.unwrap();

    // A person finishing it settles the review; work on it after that is new work.
    env.store.update_task(&env.human, &t.key, status(Status::Done), None).await.unwrap();
    env.store.update_task(&env.human, &t.key, status(Status::Open), None).await.unwrap();
    env.store.claim(&b, &t.key, None).await.unwrap();
    assert_eq!(
        env.store.update_task(&b, &t.key, status(Status::Done), None).await.unwrap().status,
        Status::Done,
        "this project doesn't require review of new work"
    );
}

#[tokio::test]
async fn an_agent_cannot_undo_its_way_past_review() {
    let env = Env::new().await;
    env.store
        .update_project(&env.human, "AUTH", ProjectPatch { require_review: Some(true), ..Default::default() }, None)
        .await
        .unwrap();
    let t = env.task("reopened").await;
    let a = env.agent("a").await;
    env.store.update_task(&env.human.next_batch(), &t.key, status(Status::Done), None).await.unwrap();
    // A person reopens it. Undoing that would finish it again, which an agent can't do here.
    let reopen = env.human.next_batch();
    env.store.update_task(&reopen, &t.key, status(Status::Open), None).await.unwrap();
    assert!(matches!(env.store.undo_batch(&a.next_batch(), reopen.batch_id).await, Err(Error::ReviewRequired)));
    assert_eq!(env.store.get_task(&env.human, &t.key).await.unwrap().status, Status::Open);
    env.store.undo_batch(&env.human.next_batch(), reopen.batch_id).await.unwrap();
    assert_eq!(env.store.get_task(&env.human, &t.key).await.unwrap().status, Status::Done);
}

#[tokio::test]
async fn an_agent_cannot_undo_around_another_agents_claim() {
    let env = Env::new().await;
    let t = env.task("held").await;
    let (a, b) = (env.agent("a").await, env.agent("b").await);
    let claim = b.next_batch();
    env.store.claim(&claim, &t.key, None).await.unwrap();
    // Undoing the claim would take the task from `b`.
    assert!(matches!(env.store.undo_batch(&a.next_batch(), claim.batch_id).await, Err(Error::ClaimHeld { .. })));
    // A person edits the task while `b` holds it. `a` can't edit it, so it can't undo the edit either.
    let edit = env.human.next_batch();
    let retitle = TaskPatch { title: Some("held, retitled".into()), ..Default::default() };
    env.store.update_task(&edit, &t.key, retitle, None).await.unwrap();
    assert!(matches!(env.store.undo_batch(&a.next_batch(), edit.batch_id).await, Err(Error::ClaimHeld { .. })));
    let detail = env.store.task_detail(&env.human, &t.key).await.unwrap();
    assert_eq!((detail.task.title.as_str(), detail.task.status), ("held, retitled", Status::InProgress));
    assert_eq!(detail.claim.map(|c| c.holder_id), Some(b.actor_id()));
    // The holder undoes its own edit under its claim.
    let own = b.next_batch();
    env.store
        .update_task(&own, &t.key, TaskPatch { title: Some("mine".into()), ..Default::default() }, None)
        .await
        .unwrap();
    env.store.undo_batch(&b.next_batch(), own.batch_id).await.unwrap();
    assert_eq!(env.store.get_task(&env.human, &t.key).await.unwrap().title, "held, retitled");
}

#[tokio::test]
async fn only_humans_can_loosen_review_or_archive() {
    let env = Env::new().await;
    let a = env.agent("a").await;
    let patch = |p: ProjectPatch| async { env.store.update_project(&a.next_batch(), "AUTH", p, None).await };

    // Tightening is fine, and so is restating the current setting.
    patch(ProjectPatch { require_review: Some(true), ..Default::default() }).await.unwrap();
    patch(ProjectPatch { require_review: Some(true), name: Some("Auth".into()), ..Default::default() }).await.unwrap();
    assert!(matches!(
        patch(ProjectPatch { require_review: Some(false), ..Default::default() }).await,
        Err(Error::Forbidden(_))
    ));
    assert!(matches!(
        patch(ProjectPatch { status: Some(ProjectStatus::Archived), ..Default::default() }).await,
        Err(Error::Forbidden(_))
    ));
    let project = env.store.get_project(&env.human, "AUTH").await.unwrap();
    assert!(project.require_review);
    assert_eq!(project.status, ProjectStatus::Active);

    // Nor by undoing a human's change: here, undoing the human turning review back on.
    env.store
        .update_project(&env.human, "AUTH", ProjectPatch { require_review: Some(false), ..Default::default() }, None)
        .await
        .unwrap();
    let on = env.human.next_batch();
    env.store
        .update_project(&on, "AUTH", ProjectPatch { require_review: Some(true), ..Default::default() }, None)
        .await
        .unwrap();
    assert!(matches!(env.store.undo_batch(&a.next_batch(), on.batch_id).await, Err(Error::Forbidden(_))));
    assert!(env.store.get_project(&env.human, "AUTH").await.unwrap().require_review);
    env.store.undo_batch(&env.human.next_batch(), on.batch_id).await.unwrap();
    assert!(!env.store.get_project(&env.human, "AUTH").await.unwrap().require_review);
}

#[tokio::test]
async fn handoff_is_returned_to_the_next_claimer() {
    let env = Env::new().await;
    let t = env.task("relay").await;
    let a = env.agent("a").await;
    let b = env.agent("b").await;
    env.store.claim(&a, &t.key, None).await.unwrap();
    env.store.add_comment(&a, &t.key, comment(CommentKind::Handoff, "old handoff")).await.unwrap();
    env.store.add_comment(&a, &t.key, comment(CommentKind::Handoff, "migrations written, tests left")).await.unwrap();
    env.store.add_comment(&a, &t.key, comment(CommentKind::Progress, "stopping")).await.unwrap();
    env.store.release(&a, &t.key).await.unwrap();
    let got = env.store.claim(&b, &t.key, None).await.unwrap();
    assert_eq!(got.handoff.unwrap().body, "migrations written, tests left");
}

#[tokio::test]
async fn questions_park_the_task_until_answered() {
    let env = Env::new().await;
    let t = env.task("ask").await;
    let a = env.agent("a").await;
    env.store.claim(&a, &t.key, None).await.unwrap();
    let q1 = env
        .store
        .add_comment(
            &a,
            &t.key,
            NewComment {
                kind: CommentKind::Question,
                body: "which provider?".into(),
                addressed_to: Some(env.human.user_id),
                verdict: None,
                model: None,
            },
        )
        .await
        .unwrap();
    let q2 = env.store.add_comment(&a, &t.key, comment(CommentKind::Question, "deadline?")).await.unwrap();
    assert_eq!(env.store.get_task(&env.human, &t.key).await.unwrap().status, Status::NeedsInput);

    env.store.resolve_comment(&env.human, q1.id, Some("GitHub".into())).await.unwrap();
    assert_eq!(env.store.get_task(&env.human, &t.key).await.unwrap().status, Status::NeedsInput);
    env.store.resolve_comment(&env.human, q2.id, None).await.unwrap();
    assert_eq!(env.store.get_task(&env.human, &t.key).await.unwrap().status, Status::InProgress);

    let comments = env.store.list_comments(&env.human, &t.key).await.unwrap();
    let answer = comments.iter().find(|c| c.body == "GitHub").unwrap();
    assert_eq!(answer.addressed_to, Some(a.actor_id()));

    // Unclaimed by the time it's answered: back to the ready queue.
    let u = env.task("unclaimed question").await;
    let q = env.store.add_comment(&a, &u.key, comment(CommentKind::Question, "?")).await.unwrap();
    assert!(!env.ready_keys().await.contains(&u.key));
    env.store.resolve_comment(&env.human, q.id, None).await.unwrap();
    assert!(env.ready_keys().await.contains(&u.key));
}

#[tokio::test]
async fn subtask_blocking_parent_unblocks_on_done() {
    let env = Env::new().await;
    let parent = env.task("parent").await;
    let a = env.agent("a").await;
    env.store.claim(&a, &parent.key, None).await.unwrap();
    let sub = env
        .store
        .create_task(
            &a,
            NewTask {
                project: "AUTH".into(),
                title: "sub".into(),
                parent: Some(parent.key.clone()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(sub.parent_id, Some(parent.id));
    env.store.add_dependency(&a, &sub.key, &parent.key).await.unwrap();
    env.store.release(&a, &parent.key).await.unwrap();
    assert_eq!(env.ready_keys().await, vec![sub.key.clone()]);
    env.store.update_task(&env.human, &sub.key, status(Status::Done), None).await.unwrap();
    assert_eq!(env.ready_keys().await, vec![parent.key.clone()]);
    let detail = env.store.task_detail(&env.human, &sub.key).await.unwrap();
    assert_eq!(detail.blocks, vec![parent.key.clone()]);
}

#[tokio::test]
async fn parent_cycles_are_rejected() {
    let env = Env::new().await;
    let a = env.task("a").await;
    let b = env.task("b").await;
    let c = env.task("c").await;
    let under = |p: &str| TaskPatch { parent: Some(Some(p.into())), ..Default::default() };
    env.store.update_task(&env.human, &a.key, under(&b.key), None).await.unwrap();
    env.store.update_task(&env.human, &b.key, under(&c.key), None).await.unwrap();
    // Direct and indirect ancestors can't become the parent.
    for (task, parent) in [(&b, &a), (&c, &a), (&c, &b), (&a, &a)] {
        let err = env.store.update_task(&env.human, &task.key, under(&parent.key), None).await.unwrap_err();
        assert!(matches!(err, Error::Invalid(_)), "{err:?}");
    }
    let d = env.task("d").await;
    env.store.update_task(&env.human, &d.key, under(&a.key), None).await.unwrap();
}

#[tokio::test]
async fn undo_refuses_to_restore_a_parent_cycle() {
    let env = Env::new().await;
    let a = env.task("a").await;
    let b = env.task("b").await;
    let under = |p: Option<&str>| TaskPatch { parent: Some(p.map(Into::into)), ..Default::default() };
    env.store.update_task(&env.human, &a.key, under(Some(&b.key)), None).await.unwrap();
    let unparent = env.human.next_batch();
    env.store.update_task(&unparent, &a.key, under(None), None).await.unwrap();
    env.store.update_task(&env.human, &b.key, under(Some(&a.key)), None).await.unwrap();
    // Undoing the unparenting would put a back under b while b is under a.
    let err = env.store.undo_batch(&env.human, unparent.batch_id).await.unwrap_err();
    assert!(matches!(err, Error::Invalid(_)), "{err:?}");
}

#[tokio::test]
async fn undo_refuses_to_restore_a_dependency_cycle() {
    let env = Env::new().await;
    let a = env.task("a").await;
    let b = env.task("b").await;
    env.store.add_dependency(&env.human, &a.key, &b.key).await.unwrap();
    let agent = env.agent("a").await;
    let unlink = agent.next_batch();
    env.store.remove_dependency(&unlink, &a.key, &b.key).await.unwrap();
    env.store.add_dependency(&env.human, &b.key, &a.key).await.unwrap();
    // Undoing the removal would leave each task waiting on the other.
    let err = env.store.undo_batch(&env.human, unlink.batch_id).await.unwrap_err();
    assert!(matches!(err, Error::DependencyCycle), "{err:?}");
    let report = env.store.revert_actor(&env.human, agent.actor_id(), jiff::Timestamp::UNIX_EPOCH).await.unwrap();
    assert_eq!((report.reverted.len(), report.skipped.len()), (0, 1), "{report:?}");
    assert!(report.skipped[0].reason.contains("cycle"), "{}", report.skipped[0].reason);
    assert!(env.store.blockers(&env.human, &b.key).await.unwrap().is_empty());
}

#[tokio::test]
async fn an_agent_cannot_undo_someone_elses_comment() {
    let env = Env::new().await;
    let t = env.task("reviewed").await;
    let (a, b) = (env.agent("a").await, env.agent("b").await);
    let review = env.human.next_batch();
    let asks = NewComment::review(Verdict::RequestChanges, "Add a test.");
    env.store.add_comment(&review, &t.key, asks).await.unwrap();
    let note = b.next_batch();
    env.store.add_comment(&note, &t.key, NewComment::new(CommentKind::Note, "mine")).await.unwrap();
    for theirs in [&review, &note] {
        let err = env.store.undo_batch(&a.next_batch(), theirs.batch_id).await.unwrap_err();
        assert!(matches!(err, Error::Forbidden(_)), "{err:?}");
    }
    // Its own it may take back, and a person anyone's.
    env.store.undo_batch(&b.next_batch(), note.batch_id).await.unwrap();
    env.store.undo_batch(&env.human.next_batch(), review.batch_id).await.unwrap();
    assert!(env.store.list_comments(&env.human, &t.key).await.unwrap().is_empty());
}

#[tokio::test]
async fn undoing_a_project_is_for_whoever_made_it_and_only_while_it_is_empty() {
    let env = Env::new().await;
    let (a, b) = (env.agent("a").await, env.agent("b").await);
    let made = a.next_batch();
    let new = NewProject { key: "OOPS".into(), name: "Oops".into(), ..Default::default() };
    env.store.create_project(&made, new).await.unwrap();
    let err = env.store.undo_batch(&b.next_batch(), made.batch_id).await.unwrap_err();
    assert!(matches!(err, Error::Forbidden(_)), "{err:?}");

    let add = env.human.next_batch();
    let task = NewTask { project: "OOPS".into(), title: "work".into(), ..Default::default() };
    env.store.create_task(&add, task).await.unwrap();
    for who in [&a, &env.human] {
        let err = env.store.undo_batch(&who.next_batch(), made.batch_id).await.unwrap_err();
        assert!(matches!(&err, Error::Invalid(m) if m.contains("archive")), "{err:?}");
    }

    env.store.undo_batch(&env.human.next_batch(), add.batch_id).await.unwrap();
    env.store.undo_batch(&a.next_batch(), made.batch_id).await.unwrap();
    assert!(matches!(env.store.get_project(&env.human, "OOPS").await, Err(Error::NotFound(_))));
}

#[tokio::test]
async fn moving_under_an_existing_parent_cycle_is_rejected_without_hanging() {
    let env = Env::new().await;
    let a = env.task("a").await;
    let b = env.task("b").await;
    let c = env.task("c").await;
    // The API can't build a cycle, so write one straight into the table.
    let conn = env.raw_conn().await;
    for (task, parent) in [(&a, &b), (&b, &a)] {
        conn.execute(
            "UPDATE tasks SET parent_id = ?1 WHERE id = ?2",
            libsql::params![parent.id.to_string(), task.id.to_string()],
        )
        .await
        .unwrap();
    }
    let under_a = TaskPatch { parent: Some(Some(a.key.clone())), ..Default::default() };
    // Local queries can finish without yielding, so a looping walk would never let a
    // `tokio::time::timeout` fire. Run the update on its own thread and wait with a deadline.
    let env = std::sync::Arc::new(env);
    let (tx, rx) = std::sync::mpsc::channel();
    let worker = env;
    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let res = rt.block_on(worker.store.update_task(&worker.human, &c.key, under_a, None));
        let _ = tx.send(res);
    });
    let res = rx.recv_timeout(std::time::Duration::from_secs(10)).expect("walk must terminate");
    match res {
        Err(Error::Invalid(msg)) => assert!(msg.contains("parent cycle that already exists"), "{msg}"),
        other => panic!("expected the existing-cycle error, got {other:?}"),
    }
}

#[tokio::test]
async fn dependency_cycles_are_rejected() {
    let env = Env::new().await;
    let a = env.task("a").await;
    let b = env.task("b").await;
    let c = env.task("c").await;
    env.store.add_dependency(&env.human, &a.key, &b.key).await.unwrap();
    env.store.add_dependency(&env.human, &b.key, &c.key).await.unwrap();
    assert!(matches!(env.store.add_dependency(&env.human, &c.key, &a.key).await, Err(Error::DependencyCycle)));
    assert!(matches!(env.store.add_dependency(&env.human, &a.key, &a.key).await, Err(Error::Invalid(_))));
}

#[tokio::test]
async fn undo_batch_reverses_a_claim() {
    let env = Env::new().await;
    let t = env.task("undo claim").await;
    let a = env.agent("a").await;
    env.store.claim(&a, &t.key, None).await.unwrap();
    let report = env.store.undo_batch(&env.human, a.batch_id).await.unwrap();
    assert_eq!(report.reverted.len(), 2);
    let detail = env.store.task_detail(&env.human, &t.key).await.unwrap();
    assert_eq!(detail.task.status, Status::Open);
    assert!(detail.claim.is_none());
    assert_eq!(env.ready_keys().await, vec![t.key.clone()]);
}

#[tokio::test]
async fn undo_create_soft_deletes_and_undo_again_restores() {
    let env = Env::new().await;
    let ctx = env.human.next_batch();
    let t = env
        .store
        .create_task(&ctx, NewTask { project: "AUTH".into(), title: "oops".into(), ..Default::default() })
        .await
        .unwrap();
    let undo_ctx = env.human.next_batch();
    env.store.undo_batch(&undo_ctx, ctx.batch_id).await.unwrap();
    assert!(matches!(env.store.get_task(&env.human, &t.key).await, Err(Error::NotFound(_))));
    env.store.undo_batch(&env.human.next_batch(), undo_ctx.batch_id).await.unwrap();
    let back = env.store.get_task(&env.human, &t.key).await.unwrap();
    assert_eq!(back.title, "oops");
}

#[tokio::test]
async fn undo_refuses_to_clobber_later_changes() {
    let env = Env::new().await;
    let t = env.task("v1").await;
    let first = env.human.next_batch();
    env.store
        .update_task(&first, &t.key, TaskPatch { title: Some("v2".into()), ..Default::default() }, None)
        .await
        .unwrap();
    env.store
        .update_task(
            &env.human.next_batch(),
            &t.key,
            TaskPatch { title: Some("v3".into()), ..Default::default() },
            None,
        )
        .await
        .unwrap();
    assert!(matches!(
        env.store.undo_batch(&env.human.next_batch(), first.batch_id).await,
        Err(Error::UndoConflict { .. })
    ));
    assert_eq!(env.store.get_task(&env.human, &t.key).await.unwrap().title, "v3");
}

#[tokio::test]
async fn revert_actor_skips_what_others_touched() {
    let env = Env::new().await;
    let keep = env.task("keep").await;
    let touched = env.task("touched").await;
    let a = env.agent("rogue").await;
    let since = env.now();
    env.advance(1);
    env.store
        .update_task(
            &a.next_batch(),
            &keep.key,
            TaskPatch { title: Some("vandalised".into()), ..Default::default() },
            None,
        )
        .await
        .unwrap();
    env.store
        .update_task(
            &a.next_batch(),
            &touched.key,
            TaskPatch { title: Some("vandalised".into()), ..Default::default() },
            None,
        )
        .await
        .unwrap();
    let junk = env
        .store
        .create_task(&a.next_batch(), NewTask { project: "AUTH".into(), title: "junk".into(), ..Default::default() })
        .await
        .unwrap();
    env.store.add_comment(&a.next_batch(), &keep.key, comment(CommentKind::Note, "spam")).await.unwrap();
    env.store
        .update_task(
            &env.human,
            &touched.key,
            TaskPatch { description: Some("human fix".into()), ..Default::default() },
            None,
        )
        .await
        .unwrap();

    let report = env.store.revert_actor(&env.human.next_batch(), a.actor_id(), since).await.unwrap();
    assert_eq!(report.skipped.len(), 1);
    assert_eq!(report.skipped[0].entity_id, touched.id.to_string());
    assert_eq!(env.store.get_task(&env.human, &keep.key).await.unwrap().title, "keep");
    assert_eq!(env.store.get_task(&env.human, &touched.key).await.unwrap().title, "vandalised");
    assert!(env.store.get_task(&env.human, &junk.key).await.is_err());
    assert!(env.store.list_comments(&env.human, &keep.key).await.unwrap().is_empty());
}

#[tokio::test]
async fn search_covers_titles_descriptions_and_comments() {
    let env = Env::new().await;
    let a = env.task("Rotate OAuth secrets").await;
    let b = env
        .task_with(NewTask { title: "Login page".into(), description: "uses oauthlib".into(), ..Default::default() })
        .await;
    let c = env.task("Billing").await;
    env.store.add_comment(&env.human, &c.key, comment(CommentKind::Note, "blocked on OAuth too")).await.unwrap();
    let mut hits: Vec<_> =
        env.store.search(&env.human, "oauth", None).await.unwrap().into_iter().map(|t| t.key).collect();
    hits.sort();
    assert_eq!(hits, [a.key, b.key, c.key]);
    assert!(env.store.search(&env.human, "\"unbalanced AND (", None).await.unwrap().is_empty());
}

#[tokio::test]
async fn imports_dedupe_on_external_id() {
    let env = Env::new().await;
    let new = NewTask {
        title: "from todoist".into(),
        source: Some("todoist".into()),
        external_id: Some("123".into()),
        ..Default::default()
    };
    let first = env.task_with(new.clone()).await;
    let again = env.task_with(new).await;
    assert_eq!(first.id, again.id);
}

#[tokio::test]
async fn metadata_merges_and_filters() {
    let env = Env::new().await;
    let t = env
        .task_with(NewTask {
            title: "m".into(),
            metadata: Some(json!({"team": "web", "size": 3})),
            ..Default::default()
        })
        .await;
    env.task("other").await;
    let patched = env
        .store
        .update_task(
            &env.human,
            &t.key,
            TaskPatch { metadata: Some(json!({"size": null, "area": {"x": 1}})), ..Default::default() },
            None,
        )
        .await
        .unwrap();
    assert_eq!(patched.metadata, json!({"team": "web", "area": {"x": 1}}));
    let filter = TaskFilter {
        metadata: vec![("team".into(), "web".into()), ("area.x".into(), "1".into())],
        ..Default::default()
    };
    let found = env.store.list_tasks(&env.human, filter).await.unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].key, t.key);
    let exists = |p: &str| TaskFilter { metadata_exists: vec![p.into()], ..Default::default() };
    assert_eq!(env.store.list_tasks(&env.human, exists("area.x")).await.unwrap().len(), 1);
    assert_eq!(env.store.list_tasks(&env.human, exists("team")).await.unwrap().len(), 1);
    assert!(env.store.list_tasks(&env.human, exists("size")).await.unwrap().is_empty());
}

#[tokio::test]
async fn every_write_is_attributed() {
    let env = Env::new().await;
    let a = env.agent("a").await;
    let t = env
        .store
        .create_task(&a, NewTask { project: "AUTH".into(), title: "x".into(), ..Default::default() })
        .await
        .unwrap();
    let events = env
        .store
        .list_events(&env.human, EventFilter { task: Some(t.key.clone()), ..Default::default() })
        .await
        .unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].actor_id, a.actor_id());
    assert_eq!(events[0].on_behalf_of, env.human.user_id);
    assert_eq!(events[0].batch_id, a.batch_id);
}

#[tokio::test]
async fn in_memory_store_works() {
    let store = trailhead_core::Store::open_local(":memory:").await.unwrap();
    let (ws, user) = store.bootstrap_local("Lane").await.unwrap();
    let ctx = trailhead_core::Ctx::user(ws.id, user.id);
    store
        .create_project(&ctx, NewProject { key: "T".repeat(2), name: "t".into(), ..Default::default() })
        .await
        .unwrap();
    store.create_task(&ctx, NewTask { project: "TT".into(), title: "x".into(), ..Default::default() }).await.unwrap();
    assert_eq!(store.ready(&ctx, None, None, GradeFilter::Any).await.unwrap().len(), 1);
    let (ws2, _) = store.bootstrap_local("ignored").await.unwrap();
    assert_eq!(ws.id, ws2.id);
}

#[tokio::test]
async fn due_tz_must_be_a_real_zone() {
    let env = Env::new().await;
    let due = Some(env.at_in(SignedDuration::from_hours(24)));
    let ok = NewTask {
        title: "ok".into(),
        due_at: due.clone(),
        due_tz: Some("America/Los_Angeles".into()),
        ..Default::default()
    };
    assert_eq!(env.task_with(ok).await.due_tz.as_deref(), Some("America/Los_Angeles"));
    let bad = NewTask {
        project: "AUTH".into(),
        title: "bad".into(),
        due_at: due.clone(),
        due_tz: Some("Mars/Olympus_Mons".into()),
        ..Default::default()
    };
    assert!(matches!(env.store.create_task(&env.human, bad).await, Err(Error::Invalid(_))));
    // Slim container images have no /usr/share/zoneinfo; jiff falls back to its bundled copy.
    assert!(jiff::tz::TimeZoneDatabase::bundled().get("America/Los_Angeles").is_ok());
}

#[tokio::test]
async fn scheduling_is_separate_from_the_due_date() {
    let env = Env::new().await;
    let day = |d: i8| Some(date(2026, 10, d));
    let due = Some(env.at_in(SignedDuration::from_hours(7 * 24)));
    let earlier = env.task_with(NewTask { title: "earlier".into(), scheduled_on: day(16), ..Default::default() }).await;
    let today = env
        .task_with(NewTask { title: "today".into(), scheduled_on: day(17), due_at: due.clone(), ..Default::default() })
        .await;
    env.task_with(NewTask { title: "later".into(), scheduled_on: day(18), ..Default::default() }).await;
    env.task("unscheduled").await;
    assert_eq!(today.scheduled_on, day(17));
    assert!(today.due_at.is_some());

    let through = |d| TaskFilter { scheduled_through: d, ..Default::default() };
    let keys = |ts: Vec<trailhead_core::Task>| {
        let mut keys = ts.into_iter().map(|t| t.key).collect::<Vec<_>>();
        keys.sort();
        keys
    };
    let plan = env.store.list_tasks(&env.human, through(day(17))).await.unwrap();
    assert_eq!(keys(plan), vec![earlier.key.clone(), today.key.clone()]);

    let ctx = env.human.next_batch();
    let patch = TaskPatch { scheduled_on: Some(day(18)), ..Default::default() };
    let moved = env.store.update_task(&ctx, &earlier.key, patch, None).await.unwrap();
    assert_eq!(moved.scheduled_on, day(18));
    assert_eq!(keys(env.store.list_tasks(&env.human, through(day(17))).await.unwrap()), vec![today.key.clone()]);

    env.store.undo_batch(&env.human.next_batch(), ctx.batch_id).await.unwrap();
    assert_eq!(env.store.get_task(&env.human, &earlier.key).await.unwrap().scheduled_on, day(16));

    let clear = TaskPatch { scheduled_on: Some(None), ..Default::default() };
    let cleared = env.store.update_task(&env.human, &today.key, clear, None).await.unwrap();
    assert_eq!(cleared.scheduled_on, None);
    assert_eq!(cleared.due_at, today.due_at);
}

#[tokio::test]
async fn scheduled_times_set_the_day_in_their_zone() {
    let env = Env::new().await;
    let la = Some("America/Los_Angeles".to_string());
    // 6pm in Los Angeles is already the 18th in UTC.
    let evening = parse_at("2026-10-17T18:00:00-07:00").unwrap();
    let new = |title: &str| NewTask { title: title.into(), ..Default::default() };
    let t = env
        .task_with(NewTask { scheduled_at: Some(evening.clone()), scheduled_tz: la.clone(), ..new("evening") })
        .await;
    assert_eq!(t.scheduled_on, Some(date(2026, 10, 17)));
    assert_eq!(t.scheduled_at, Some(evening.timestamp()));

    // Without a zone, the timestamp's own offset decides the day, and it sticks.
    let bare = env.task_with(NewTask { scheduled_at: Some(evening.clone()), ..new("bare") }).await;
    assert_eq!(bare.scheduled_on, Some(date(2026, 10, 17)));
    let renamed = TaskPatch { title: Some("renamed".into()), ..Default::default() };
    let bare = env.store.update_task(&env.human, &bare.key, renamed, None).await.unwrap();
    assert_eq!(bare.scheduled_on, Some(date(2026, 10, 17)));

    let wrong_day = NewTask {
        project: "AUTH".into(),
        scheduled_on: Some(date(2026, 10, 18)),
        scheduled_at: Some(evening.clone()),
        scheduled_tz: la.clone(),
        ..new("wrong")
    };
    assert!(matches!(env.store.create_task(&env.human, wrong_day).await, Err(Error::Invalid(_))));
    let zone_alone = NewTask { project: "AUTH".into(), scheduled_tz: la.clone(), ..new("zone") };
    assert!(matches!(env.store.create_task(&env.human, zone_alone).await, Err(Error::Invalid(_))));

    // Dropping the time keeps the day; a new day drops the time; moving the time moves the day.
    let untimed = TaskPatch { scheduled_at: Some(None), ..Default::default() };
    let t2 = env.store.update_task(&env.human, &t.key, untimed, None).await.unwrap();
    assert_eq!((t2.scheduled_on, t2.scheduled_at, t2.scheduled_tz.as_deref()), (Some(date(2026, 10, 17)), None, None));
    let timed =
        TaskPatch { scheduled_at: Some(Some(evening.clone())), scheduled_tz: Some(la.clone()), ..Default::default() };
    env.store.update_task(&env.human, &t.key, timed, None).await.unwrap();
    let next_day = TaskPatch { scheduled_on: Some(Some(date(2026, 10, 19))), ..Default::default() };
    let t3 = env.store.update_task(&env.human, &t.key, next_day, None).await.unwrap();
    assert_eq!((t3.scheduled_on, t3.scheduled_at), (Some(date(2026, 10, 19)), None));
    let morning = parse_at("2026-10-20T09:00:00-07:00").unwrap();
    let moved =
        TaskPatch { scheduled_at: Some(Some(morning.clone())), scheduled_tz: Some(la.clone()), ..Default::default() };
    let t4 = env.store.update_task(&env.human, &t.key, moved, None).await.unwrap();
    assert_eq!((t4.scheduled_on, t4.scheduled_at), (Some(date(2026, 10, 20)), Some(morning.timestamp())));
}

#[tokio::test]
async fn deadlines_are_a_day_with_an_optional_time() {
    let env = Env::new().await;
    let la = Some("America/Los_Angeles".to_string());
    let new = |title: &str| NewTask { title: title.into(), ..Default::default() };
    let friday = Some(date(2026, 10, 23));
    let day_only = env.task_with(NewTask { due_on: friday, due_tz: la.clone(), ..new("by friday") }).await;
    assert_eq!((day_only.due_on, day_only.due_at), (friday, None));
    let five = parse_at("2026-10-23T17:00:00-07:00").unwrap();
    let timed = env.task_with(NewTask { due_at: Some(five.clone()), due_tz: la.clone(), ..new("friday 5pm") }).await;
    assert_eq!((timed.due_on, timed.due_at), (friday, Some(five.timestamp())));

    // A day-only deadline lasts to the end of its day in its zone.
    let keys = |f: TaskFilter| async {
        env.store.list_tasks(&env.human, f).await.unwrap().into_iter().map(|t| t.key).collect::<Vec<_>>()
    };
    let before = |t| TaskFilter { due_before: Some(t), ..Default::default() };
    assert_eq!(keys(before(parse_at("2026-10-23T18:00:00-07:00").unwrap().timestamp())).await, vec![timed.key.clone()]);
    assert_eq!(
        keys(before(parse_at("2026-10-24T00:00:00-07:00").unwrap().timestamp())).await,
        vec![timed.key.clone(), day_only.key.clone()]
    );
    assert_eq!(keys(TaskFilter::default()).await, vec![timed.key.clone(), day_only.key.clone()]);

    let zone_alone = NewTask { project: "AUTH".into(), due_tz: la.clone(), ..new("zone") };
    assert!(matches!(env.store.create_task(&env.human, zone_alone).await, Err(Error::Invalid(_))));

    let untimed = TaskPatch { due_at: Some(None), ..Default::default() };
    let t = env.store.update_task(&env.human, &timed.key, untimed, None).await.unwrap();
    assert_eq!((t.due_on, t.due_at, t.due_tz.as_deref()), (friday, None, Some("America/Los_Angeles")));
    let moved = TaskPatch { due_on: Some(Some(date(2026, 10, 26))), ..Default::default() };
    let t = env.store.update_task(&env.human, &timed.key, moved, None).await.unwrap();
    assert_eq!((t.due_on, t.due_at), (Some(date(2026, 10, 26)), None));
    let cleared = TaskPatch { due_on: Some(None), ..Default::default() };
    let t = env.store.update_task(&env.human, &timed.key, cleared, None).await.unwrap();
    assert_eq!((t.due_on, t.due_at, t.due_tz), (None, None, None));
}

#[tokio::test]
async fn scheduled_sort_puts_timed_tasks_in_order_within_a_day() {
    let env = Env::new().await;
    let new = |title: &str| NewTask { title: title.into(), ..Default::default() };
    let day = Some(date(2026, 10, 17));
    env.task_with(NewTask { scheduled_on: day, priority: Some(pr(1)), ..new("untimed urgent") }).await;
    env.task_with(NewTask { scheduled_at: Some(parse_at("2026-10-17T15:00:00Z").unwrap()), ..new("3pm") }).await;
    env.task_with(NewTask { scheduled_at: Some(parse_at("2026-10-17T09:00:00Z").unwrap()), ..new("9am") }).await;
    env.task_with(NewTask { scheduled_on: Some(date(2026, 10, 16)), ..new("yesterday") }).await;
    env.task_with(new("unscheduled")).await;
    let filter = TaskFilter { sort: TaskSort::Scheduled, ..Default::default() };
    let titles: Vec<_> = env.store.list_tasks(&env.human, filter).await.unwrap().into_iter().map(|t| t.title).collect();
    assert_eq!(titles, ["yesterday", "9am", "3pm", "untimed urgent", "unscheduled"]);
}

#[test]
fn snapshots_from_before_scheduling_still_load() {
    let mut v = serde_json::to_value(trailhead_core::Task {
        id: uuid::Uuid::nil(),
        workspace_id: uuid::Uuid::nil(),
        project_id: uuid::Uuid::nil(),
        key: "AUTH-1".into(),
        title: "t".into(),
        description: String::new(),
        status: Status::Open,
        priority: pr(3),
        grade: None,
        duplicate_of: None,
        due_on: None,
        due_at: None,
        due_tz: None,
        scheduled_on: Some(date(2026, 10, 17)),
        scheduled_at: None,
        scheduled_tz: None,
        parent_id: None,
        metadata: json!({}),
        version: 1,
        source: None,
        external_id: None,
        created_by: uuid::Uuid::nil(),
        created_at: jiff::Timestamp::UNIX_EPOCH,
        updated_at: jiff::Timestamp::UNIX_EPOCH,
        deleted_at: None,
    })
    .unwrap();
    assert_eq!(v["scheduled_on"], "2026-10-17");
    for k in ["scheduled_on", "scheduled_at", "scheduled_tz", "due_on"] {
        v.as_object_mut().unwrap().remove(k);
    }
    let old: trailhead_core::Task = serde_json::from_value(v).unwrap();
    assert_eq!(old.scheduled_on, None);
}

#[tokio::test]
async fn lost_claims_are_reported_on_renew() {
    let env = Env::new().await;
    let t = env.task("lease").await;
    let a = env.agent("a").await;
    let b = env.agent("b").await;
    env.store.claim(&a, &t.key, Some(60)).await.unwrap();
    let mine = env.store.my_claims(&a).await.unwrap();
    assert_eq!(mine.len(), 1);
    assert_eq!(mine[0].key, t.key.as_str());
    assert!(env.store.my_claims(&b).await.unwrap().is_empty());

    // Expired but not yet reaped.
    env.advance(61);
    assert!(env.store.my_claims(&a).await.unwrap().is_empty());
    assert!(matches!(env.store.renew(&a, &t.key, None).await, Err(Error::ClaimLost(ref r)) if r.contains("expired")));

    // Reaped, then taken by someone else.
    env.store.claim(&b, &t.key, None).await.unwrap();
    match env.store.renew(&a, &t.key, None).await {
        Err(Error::ClaimLost(reason)) => assert!(reason.starts_with("b claimed it"), "{reason}"),
        other => panic!("expected claim_lost, got {other:?}"),
    }

    // Never held it at all: plain not_claim_holder.
    let c = env.agent("c").await;
    assert!(matches!(env.store.renew(&c, &t.key, None).await, Err(Error::NotClaimHolder)));
}

#[tokio::test]
async fn agent_names_are_unique() {
    let env = Env::new().await;
    env.store.create_agent(&env.human, "bot").await.unwrap();
    assert!(matches!(env.store.create_agent(&env.human, "bot").await, Err(Error::AlreadyExists(_))));
    assert!(matches!(env.store.create_agent(&env.human, " bot ").await, Err(Error::AlreadyExists(_))));
}

#[tokio::test]
async fn creating_an_agent_emits_an_event_that_undo_leaves_alone() {
    let env = Env::new().await;
    let bot = env.store.create_agent(&env.human, "bot").await.unwrap();
    let filter = EventFilter { kinds: vec!["agent.".into()], ..Default::default() };
    let events = env.store.list_events(&env.human, filter).await.unwrap();
    assert_eq!(events.len(), 1);
    let e = &events[0];
    assert_eq!((e.kind.as_str(), e.entity_id.as_str()), ("agent.created", bot.id.to_string().as_str()));
    assert_eq!(e.after.as_ref().unwrap()["name"], "bot");
    let report = env.store.undo_event(&env.human, e.id).await.unwrap();
    assert!(report.reverted.is_empty() && report.skipped.is_empty());
    assert!(env.store.list_agents(&env.human).await.unwrap().iter().any(|a| a.id == bot.id));
}

#[tokio::test]
async fn changes_only_skips_agent_creation_so_undo_last_reaches_the_real_change() {
    let env = Env::new().await;
    let t = env.task("before the agent").await;
    env.store.create_agent(&env.human, "worker").await.unwrap();
    let filter = EventFilter {
        actor_id: Some(env.human.actor_id()),
        newest_first: true,
        changes_only: true,
        limit: Some(1),
        ..Default::default()
    };
    let last = env.store.list_events(&env.human, filter).await.unwrap().pop().unwrap();
    assert_eq!((last.kind.as_str(), last.entity.as_str()), ("task.created", "task"));
    assert_eq!(last.task_id.as_ref().map(|i| i.to_string()), Some(t.id.to_string()));
    let report = env.store.undo_batch(&env.human, last.batch_id).await.unwrap();
    assert!(!report.reverted.is_empty());
}

#[tokio::test]
async fn changes_only_skips_a_lapsed_lease_so_undo_last_reaches_the_real_change() {
    let env = Env::new().await;
    let (a, b) = (env.agent("a").await, env.agent("b").await);
    let (leased, edited) = (env.task("leased").await, env.task("edited").await);
    env.store.claim(&a, &leased.key, Some(60)).await.unwrap();
    let rename = |t: &str| TaskPatch { title: Some(t.into()), ..Default::default() };
    env.store.update_task(&a, &edited.key, rename("a's edit"), None).await.unwrap();
    env.advance(120);
    env.store.ready(&b, None, None, GradeFilter::Any).await.unwrap();

    let mine = |changes_only| EventFilter {
        actor_id: Some(a.actor_id()),
        newest_first: true,
        changes_only,
        limit: Some(1),
        ..Default::default()
    };
    let newest = env.store.list_events(&a, mine(false)).await.unwrap().pop().unwrap();
    assert_eq!((newest.kind.as_str(), newest.task_id), ("task.updated", Some(leased.id)), "the lapse is the newest");
    let last = env.store.list_events(&a, mine(true)).await.unwrap().pop().unwrap();
    assert_eq!((last.kind.as_str(), last.task_id), ("task.updated", Some(edited.id)));
}

#[tokio::test]
async fn delegated_reviewers_can_approve() {
    let env = Env::new().await;
    let worker = env.agent("worker").await;
    let lead = env.agent("lead").await;
    let lead_name = vec!["lead".to_string()];
    // Agents can't hand themselves approval rights.
    assert!(matches!(
        env.store
            .update_project(
                &lead,
                "AUTH",
                ProjectPatch { reviewers: Some(lead_name.clone()), ..Default::default() },
                None
            )
            .await,
        Err(Error::Forbidden(_))
    ));
    let patch = ProjectPatch { require_review: Some(true), reviewers: Some(lead_name), ..Default::default() };
    let project = env.store.update_project(&env.human, "AUTH", patch, None).await.unwrap();
    assert_eq!(project.reviewers, vec![lead.agent_id.unwrap()]);

    let t = env.task("needs review").await;
    env.store.claim(&worker, &t.key, None).await.unwrap();
    assert!(matches!(
        env.store.update_task(&worker, &t.key, status(Status::Done), None).await,
        Err(Error::ReviewRequired)
    ));
    env.store.update_task(&worker, &t.key, status(Status::InReview), None).await.unwrap();
    assert!(matches!(
        env.store.update_task(&worker, &t.key, status(Status::Done), None).await,
        Err(Error::ReviewRequired)
    ));
    let done = env.store.update_task(&lead, &t.key, status(Status::Done), None).await.unwrap();
    assert_eq!(done.status, Status::Done);
}

#[tokio::test]
async fn only_a_human_says_where_a_project_is_built() {
    let env = Env::new().await;
    let agent = env.agent("planner").await;
    let meta = |m: serde_json::Value| ProjectPatch { metadata: Some(m), ..Default::default() };
    let pointed = json!({"factory": {"repo": "o/apps", "path": "apps/a"}});
    let forbidden = |r: Result<_, Error>| matches!(r, Err(Error::Forbidden(_)));
    assert!(forbidden(env.store.update_project(&agent, "AUTH", meta(pointed.clone()), None).await));
    let new =
        NewProject { key: "APP".into(), name: "App".into(), metadata: Some(pointed.clone()), ..Default::default() };
    assert!(forbidden(env.store.create_project(&agent, new).await));

    env.store.update_project(&env.human, "AUTH", meta(pointed), None).await.unwrap();
    // Other keys stay open to agents.
    let other = env.store.update_project(&agent, "AUTH", meta(json!({"color": "green"})), None).await.unwrap();
    assert_eq!(other.repo().unwrap().path.as_deref(), Some("apps/a"));
    for change in
        [json!({"factory": {"repo": "o/other"}}), json!({"factory": {"path": "apps/b"}}), json!({"factory": null})]
    {
        assert!(forbidden(env.store.update_project(&agent, "AUTH", meta(change.clone()), None).await), "{change}");
    }
    let cleared = env.store.update_project(&env.human, "AUTH", meta(json!({"factory": null})), None).await.unwrap();
    assert_eq!(cleared.repo(), None);
}

#[tokio::test]
async fn approved_sits_between_review_and_done() {
    let env = Env::new().await;
    let worker = env.agent("worker").await;
    let lead = env.agent("lead").await;
    let patch = ProjectPatch { reviewers: Some(vec!["lead".to_string()]), ..Default::default() };
    env.store.update_project(&env.human, "AUTH", patch, None).await.unwrap();

    let t = env.task("approve me").await;
    env.store.claim(&worker, &t.key, None).await.unwrap();
    // Only work in review can be approved.
    assert!(matches!(
        env.store.update_task(&env.human, &t.key, status(Status::Approved), None).await,
        Err(Error::InvalidTransition { .. })
    ));
    env.store.update_task(&worker, &t.key, status(Status::InReview), None).await.unwrap();
    // The worker can't approve or finish its own work.
    for to in [Status::Approved, Status::Done] {
        assert!(matches!(env.store.update_task(&worker, &t.key, status(to), None).await, Err(Error::ReviewRequired)));
    }
    // A delegated reviewer approves; the claim stays released and the task isn't ready.
    let approved = env.store.update_task(&lead, &t.key, status(Status::Approved), None).await.unwrap();
    assert_eq!(approved.status, Status::Approved);
    assert!(env.store.task_detail(&env.human, &t.key).await.unwrap().claim.is_none());
    assert!(env.ready_keys().await.is_empty());
    let listed = TaskFilter { statuses: vec![Status::Approved], ..Default::default() };
    assert_eq!(env.store.list_tasks(&env.human, listed).await.unwrap().len(), 1);
    // Finishing needs the same rights as finishing from review, but the refusal says the task is approved.
    match env.store.update_task(&worker, &t.key, status(Status::Done), None).await {
        Err(Error::Forbidden(why)) => assert!(why.contains("approved"), "{why}"),
        other => panic!("expected Forbidden, got {other:?}"),
    }
    // Changes needed: back to review, then approved again, then done by a human.
    let back = env.store.update_task(&env.human, &t.key, status(Status::InReview), None).await.unwrap();
    assert_eq!(back.status, Status::InReview);
    env.store.update_task(&env.human, &t.key, status(Status::Approved), None).await.unwrap();
    let done = env.store.update_task(&env.human, &t.key, status(Status::Done), None).await.unwrap();
    assert_eq!(done.status, Status::Done);

    // Approved can also go back to open, and in_review can finish directly.
    let u = env.task("sent back").await;
    env.store.update_task(&env.human, &u.key, status(Status::InReview), None).await.unwrap();
    let ev = env.store.update_task(&env.human, &u.key, status(Status::Approved), None).await.unwrap();
    assert_eq!(ev.status, Status::Approved);
    env.store.update_task(&env.human, &u.key, status(Status::Open), None).await.unwrap();
    assert_eq!(env.ready_keys().await, vec![u.key.clone()]);
    env.store.update_task(&env.human, &u.key, status(Status::InReview), None).await.unwrap();
    let direct = env.store.update_task(&env.human, &u.key, status(Status::Done), None).await.unwrap();
    assert_eq!(direct.status, Status::Done);
}

#[tokio::test]
async fn reviewers_cannot_approve_their_own_work() {
    let env = Env::new().await;
    let lead = env.agent("lead").await;
    let other = env.agent("other").await;
    let patch = ProjectPatch {
        require_review: Some(true),
        reviewers: Some(vec!["lead".into(), "other".into()]),
        ..Default::default()
    };
    env.store.update_project(&env.human, "AUTH", patch, None).await.unwrap();

    let t = env.task("mine").await;
    env.store.claim(&lead, &t.key, None).await.unwrap();
    // Holding it, it can't skip review.
    assert!(matches!(
        env.store.update_task(&lead, &t.key, status(Status::Approved), None).await,
        Err(Error::InvalidTransition { .. })
    ));
    env.store.update_task(&lead, &t.key, status(Status::InReview), None).await.unwrap();
    for to in [Status::Approved, Status::Done] {
        assert!(matches!(env.store.update_task(&lead, &t.key, status(to), None).await, Err(Error::Forbidden(_))));
    }
    env.store.update_task(&other, &t.key, status(Status::Approved), None).await.unwrap();
    // Nor can it finish what another reviewer approved.
    assert!(matches!(env.store.update_task(&lead, &t.key, status(Status::Done), None).await, Err(Error::Forbidden(_))));
    let done = env.store.update_task(&other, &t.key, status(Status::Done), None).await.unwrap();
    assert_eq!(done.status, Status::Done);

    // A reviewer who only moved a task to review (no claim) can't approve it either.
    let u = env.task("pushed").await;
    env.store.update_task(&lead, &u.key, status(Status::InReview), None).await.unwrap();
    assert!(matches!(
        env.store.update_task(&lead, &u.key, status(Status::Approved), None).await,
        Err(Error::Forbidden(_))
    ));

    // A reviewer holding in-progress work can't skip review either.
    let w = env.task("held").await;
    env.store.claim(&lead, &w.key, None).await.unwrap();
    assert!(matches!(
        env.store.update_task(&lead, &w.key, status(Status::Done), None).await,
        Err(Error::ReviewRequired)
    ));
}

#[tokio::test]
async fn a_reviewer_finishes_its_own_work_when_review_is_not_required() {
    let env = Env::new().await;
    let lead = env.agent("lead").await;
    let patch = ProjectPatch { reviewers: Some(vec!["lead".into()]), ..Default::default() };
    env.store.update_project(&env.human, "AUTH", patch, None).await.unwrap();

    // Without require_review, a reviewer's own in-progress work can go straight to done.
    let t = env.task("mine").await;
    env.store.claim(&lead, &t.key, None).await.unwrap();
    let done = env.store.update_task(&lead, &t.key, status(Status::Done), None).await.unwrap();
    assert_eq!(done.status, Status::Done);
}

#[tokio::test]
async fn a_reviewer_approves_work_it_only_parked_in_an_earlier_round() {
    let env = Env::new().await;
    let factory = env.agent("factory").await;
    let worker = env.agent("worker").await;
    let patch = ProjectPatch { reviewers: Some(vec!["factory".into()]), ..Default::default() };
    env.store.update_project(&env.human, "AUTH", patch, None).await.unwrap();

    // The factory claims a task only to park it; a worker later does the work.
    let t = env.task("parked once").await;
    env.store.claim(&factory, &t.key, None).await.unwrap();
    env.store.update_task(&factory, &t.key, status(Status::Open), None).await.unwrap();
    env.store.claim(&worker, &t.key, None).await.unwrap();
    env.store.update_task(&worker, &t.key, status(Status::InReview), None).await.unwrap();
    env.store.update_task(&factory, &t.key, status(Status::Approved), None).await.unwrap();
    let done = env.store.update_task(&factory, &t.key, status(Status::Done), None).await.unwrap();
    assert_eq!(done.status, Status::Done);

    // The last claim before the move into review still counts when someone else makes the move.
    let u = env.task("sent by another").await;
    env.store.claim(&factory, &u.key, None).await.unwrap();
    env.store.update_task(&env.human, &u.key, status(Status::InReview), None).await.unwrap();
    assert!(matches!(
        env.store.update_task(&factory, &u.key, status(Status::Done), None).await,
        Err(Error::Forbidden(_))
    ));
}

#[tokio::test]
async fn held_work_cannot_skip_to_approved() {
    let env = Env::new().await;
    let lead = env.agent("lead").await;
    let patch = ProjectPatch { reviewers: Some(vec!["lead".to_string()]), ..Default::default() };
    env.store.update_project(&env.human, "AUTH", patch, None).await.unwrap();
    // A held task can't jump to approved.
    let held = env.task("held").await;
    env.store.claim(&lead, &held.key, None).await.unwrap();
    assert!(matches!(
        env.store.update_task(&lead, &held.key, status(Status::Approved), None).await,
        Err(Error::InvalidTransition { .. })
    ));
    // A reviewer still finishes its own work in a project without required review.
    let own = env.task("own").await;
    env.store.claim(&lead, &own.key, None).await.unwrap();
    let done = env.store.update_task(&lead, &own.key, status(Status::Done), None).await.unwrap();
    assert_eq!(done.status, Status::Done);
}

#[tokio::test]
async fn undo_reverses_approval() {
    let env = Env::new().await;
    let t = env.task("undo approve").await;
    env.store.update_task(&env.human, &t.key, status(Status::InReview), None).await.unwrap();
    let human = env.human.next_batch();
    env.store.update_task(&human, &t.key, status(Status::Approved), None).await.unwrap();
    env.store.undo_batch(&env.human, human.batch_id).await.unwrap();
    assert_eq!(env.store.get_task(&env.human, &t.key).await.unwrap().status, Status::InReview);
}

#[tokio::test]
async fn list_tasks_sorts_and_pages() {
    let env = Env::new().await;
    let a = env.task_with(NewTask { title: "a".into(), priority: Some(pr(1)), ..Default::default() }).await;
    env.advance(1);
    let b = env.task_with(NewTask { title: "b".into(), priority: Some(pr(3)), ..Default::default() }).await;
    env.advance(1);
    let c = env.task_with(NewTask { title: "c".into(), priority: Some(pr(2)), ..Default::default() }).await;
    env.advance(1);
    env.store.update_task(&env.human, &a.key, status(Status::Done), None).await.unwrap();
    let list = async |sort: &str, limit, offset| {
        let filter = TaskFilter {
            statuses: vec![Status::Open, Status::Done],
            sort: sort.parse().unwrap(),
            limit,
            offset,
            ..Default::default()
        };
        env.store.list_tasks(&env.human, filter).await.unwrap().into_iter().map(|t| t.key).collect::<Vec<_>>()
    };
    assert_eq!(list("priority", None, None).await, [a.key.clone(), c.key.clone(), b.key.clone()]);
    assert_eq!(list("created_at", None, None).await, [a.key.clone(), b.key.clone(), c.key.clone()]);
    assert_eq!(list("-created_at", None, None).await, [c.key.clone(), b.key.clone(), a.key.clone()]);
    assert_eq!(list("-updated_at", None, None).await, [a.key.clone(), c.key.clone(), b.key.clone()]);
    assert_eq!(list("updated_at", Some(2), None).await, [b.key.clone(), c.key.clone()]);
    assert_eq!(list("updated_at", Some(2), Some(2)).await, std::slice::from_ref(&a.key));
    assert!(matches!("updated".parse::<TaskSort>(), Err(Error::Invalid(_))));
}

#[tokio::test]
async fn list_events_filters_kinds_before_limit() {
    let env = Env::new().await;
    let t = env.task("x").await;
    let a = env.agent("a").await;
    env.store.claim(&a, &t.key, None).await.unwrap();
    for i in 0..5 {
        let patch = TaskPatch { title: Some(format!("x{i}")), ..Default::default() };
        env.store.update_task(&env.human, &t.key, patch, None).await.unwrap();
    }
    env.store.add_comment(&a, &t.key, comment(CommentKind::Note, "hi")).await.unwrap();
    let filter = EventFilter {
        kinds: vec!["claim.".into(), "comment.created".into()],
        newest_first: true,
        limit: Some(2),
        ..Default::default()
    };
    let kinds: Vec<_> = env.store.list_events(&env.human, filter).await.unwrap().into_iter().map(|e| e.kind).collect();
    assert_eq!(kinds.len(), 2);
    assert_eq!(kinds[0], "comment.created");
    assert!(kinds[1].starts_with("claim."), "{kinds:?}");
}

#[tokio::test]
async fn list_events_filters_by_project_and_pages_back() {
    let env = Env::new().await;
    env.store
        .create_project(&env.human, NewProject { key: "WEB".into(), name: "Web".into(), ..Default::default() })
        .await
        .unwrap();
    let auth = env.task("auth").await;
    let web = env.task_with(NewTask { project: "WEB".into(), title: "web".into(), ..Default::default() }).await;
    env.store.add_comment(&env.human, &auth.key, comment(CommentKind::Note, "a")).await.unwrap();
    env.store.add_comment(&env.human, &web.key, comment(CommentKind::Note, "w")).await.unwrap();
    let list = async |project: &str, before, limit| {
        let filter = EventFilter {
            project: Some(project.into()),
            before_id: before,
            limit,
            newest_first: true,
            ..Default::default()
        };
        env.store.list_events(&env.human, filter).await.unwrap()
    };
    let web_events = list("web", None, None).await;
    assert_eq!(
        web_events.iter().map(|e| e.kind.as_str()).collect::<Vec<_>>(),
        ["comment.created", "task.created", "project.created"]
    );
    assert!(web_events.iter().all(|e| e.task_key.as_deref().is_none_or(|k| k == web.key.as_str())));
    let first = list("WEB", None, Some(1)).await;
    let rest = list("WEB", Some(first[0].id), None).await;
    assert_eq!(rest.len(), 2);
    assert_eq!(rest[0].kind, "task.created");
    assert!(matches!(
        env.store.list_events(&env.human, EventFilter { project: Some("NOPE".into()), ..Default::default() }).await,
        Err(Error::NotFound(_))
    ));
}

#[tokio::test]
async fn search_filters_and_says_where_it_matched() {
    let env = Env::new().await;
    env.store
        .create_project(&env.human, NewProject { key: "WEB".into(), name: "Web".into(), ..Default::default() })
        .await
        .unwrap();
    let titled = env.task("Rotate the signing keys").await;
    let described = env
        .task_with(NewTask {
            title: "Housekeeping".into(),
            description: "Before launch we must rotate every credential the old vendor saw.".into(),
            ..Default::default()
        })
        .await;
    let commented =
        env.task_with(NewTask { project: "WEB".into(), title: "Login page".into(), ..Default::default() }).await;
    let note = env
        .store
        .add_comment(&env.human, &commented.key, comment(CommentKind::Note, "remember to rotate the cookie secret"))
        .await
        .unwrap();
    env.store.update_task(&env.human, &titled.key, status(Status::Done), None).await.unwrap();

    let search = async |project: Option<&str>, statuses: Vec<Status>| {
        let filter = SearchFilter { query: "rotate".into(), project: project.map(Into::into), statuses, limit: None };
        env.store.search_hits(&env.human, filter).await.unwrap()
    };
    let hits = search(None, vec![]).await;
    let by_key = |k: &str| hits.iter().find(|h| h.task.key == k).unwrap();
    assert_eq!(hits.last().unwrap().task.key, titled.key, "finished work sorts last");
    assert_eq!(by_key(&titled.key).matched.field, MatchField::Title);
    assert_eq!(by_key(&described.key).matched.field, MatchField::Description);
    assert!(by_key(&described.key).matched.snippet.contains("rotate every credential"));
    let c = &by_key(&commented.key).matched;
    assert_eq!(c.field, MatchField::Comment);
    assert_eq!(c.comment_id, Some(note.id));
    assert_eq!(c.snippet, "remember to rotate the cookie secret");

    let web: Vec<_> = search(Some("WEB"), vec![]).await.into_iter().map(|h| h.task.key).collect();
    assert_eq!(web, std::slice::from_ref(&commented.key));
    let open: Vec<_> = search(None, vec![Status::Open]).await.into_iter().map(|h| h.task.key).collect();
    assert_eq!(open.len(), 2);
    assert!(!open.contains(&titled.key));
}

#[tokio::test]
async fn search_by_key_puts_that_task_first() {
    let env = Env::new().await;
    let target = env.task("Rate limits per process").await;
    let mentions = env.task("Shared limiter").await;
    env.store
        .add_comment(&env.human, &mentions.key, comment(CommentKind::Note, &format!("split out of {}", target.key)))
        .await
        .unwrap();

    let hits = env.store.search(&env.human, &target.key.to_lowercase(), None).await.unwrap();
    let keys: Vec<_> = hits.iter().map(|t| t.key.clone()).collect();
    assert_eq!(keys, [target.key.clone(), mentions.key.clone()]);

    let filter = SearchFilter { query: target.key.0.clone(), statuses: vec![Status::Done], ..Default::default() };
    assert!(env.store.search_hits(&env.human, filter).await.unwrap().is_empty(), "filters still apply");
}

#[tokio::test]
async fn reviews_need_a_verdict_and_only_reviews_have_one() {
    let env = Env::new().await;
    let t = env.task("rotate keys").await;
    let s = &env.store;

    let r = s.add_comment(&env.human, &t.key, NewComment::review(Verdict::Approve, "looks right")).await.unwrap();
    assert_eq!((r.kind, r.verdict), (CommentKind::Review, Some(Verdict::Approve)));
    let back = s.list_comments(&env.human, &t.key).await.unwrap();
    assert_eq!(back, [r]);

    let no_verdict = NewComment::new(CommentKind::Review, "hmm");
    assert!(matches!(s.add_comment(&env.human, &t.key, no_verdict).await, Err(Error::Invalid(_))));
    let stray = NewComment { verdict: Some(Verdict::Approve), ..NewComment::new(CommentKind::Note, "x") };
    assert!(matches!(s.add_comment(&env.human, &t.key, stray).await, Err(Error::Invalid(_))));
    let stray = NewComment { model: Some("opus".into()), ..NewComment::new(CommentKind::Note, "x") };
    assert!(matches!(s.add_comment(&env.human, &t.key, stray).await, Err(Error::Invalid(_))));
    assert_eq!(s.get_task(&env.human, &t.key).await.unwrap().status, Status::Open, "a review doesn't move the task");
}

#[tokio::test]
async fn only_humans_can_set_lower_or_clear_a_grade() {
    let env = Env::new().await;
    let a = env.agent("a").await;
    let graded = |g: Option<Option<Grade>>| TaskPatch { grade: g, ..Default::default() };
    let new = |title: &str, grade| NewTask { project: "AUTH".into(), title: title.into(), grade, ..Default::default() };

    // An agent can't create a graded task, though an ungraded one is fine.
    assert!(matches!(
        env.store.create_task(&a.next_batch(), new("graded", Some(gr(2)))).await,
        Err(Error::Forbidden(_))
    ));
    let task = env.store.create_task(&a.next_batch(), new("plain", None)).await.unwrap();
    assert_eq!(task.grade, None);

    // Nor set the first grade; a human can, and validates the range.
    let update =
        async |ctx: &trailhead_core::Ctx, g| env.store.update_task(&ctx.next_batch(), &task.key, graded(g), None).await;
    assert!(matches!(update(&a, Some(Some(gr(1)))).await, Err(Error::Forbidden(_))));
    assert_eq!(update(&env.human, Some(Some(gr(2)))).await.unwrap().grade, Some(gr(2)));

    // An agent can raise it, restate it, and change other fields, but not lower or clear it.
    update(&a, Some(Some(gr(2)))).await.unwrap();
    assert_eq!(update(&a, Some(Some(gr(3)))).await.unwrap().grade, Some(gr(3)));
    assert!(matches!(update(&a, Some(Some(gr(2)))).await, Err(Error::Forbidden(_))));
    assert!(matches!(update(&a, Some(None)).await, Err(Error::Forbidden(_))));
    let retitled = TaskPatch { title: Some("renamed".into()), ..Default::default() };
    env.store.update_task(&a.next_batch(), &task.key, retitled, None).await.unwrap();
    assert_eq!(env.store.get_task(&env.human, &task.key).await.unwrap().grade, Some(gr(3)));

    // A human can lower and clear it.
    assert_eq!(update(&env.human, Some(Some(gr(1)))).await.unwrap().grade, Some(gr(1)));
    assert_eq!(update(&env.human, Some(None)).await.unwrap().grade, None);

    // The event log records the change.
    let log =
        env.store.list_events(&env.human, EventFilter { task: Some(task.key.clone()), ..Default::default() }).await;
    assert!(log.unwrap().iter().any(|e| e.kind == "task.updated" && e.after.as_ref().is_some_and(|t| t["grade"] == 3)));
}

#[tokio::test]
async fn agents_cannot_undo_or_revert_a_humans_grade_change() {
    let env = Env::new().await;
    let a = env.agent("a").await;
    let task = env.task_with(NewTask { title: "t".into(), grade: Some(gr(1)), ..Default::default() }).await;
    assert_eq!(task.grade, Some(gr(1)));
    let patch = |g| TaskPatch { grade: Some(g), ..Default::default() };

    // The human raises 1 to 3. An agent undoing that would lower it.
    let raise = env.human.next_batch();
    env.store.update_task(&raise, &task.key, patch(Some(gr(3))), None).await.unwrap();
    assert!(matches!(env.store.undo_batch(&a.next_batch(), raise.batch_id).await, Err(Error::Forbidden(_))));
    assert_eq!(env.store.get_task(&env.human, &task.key).await.unwrap().grade, Some(gr(3)));

    // Likewise undoing the human clearing it would set a grade.
    let clear = env.human.next_batch();
    env.store.update_task(&clear, &task.key, patch(None), None).await.unwrap();
    assert!(matches!(env.store.undo_batch(&a.next_batch(), clear.batch_id).await, Err(Error::Forbidden(_))));
    assert_eq!(env.store.get_task(&env.human, &task.key).await.unwrap().grade, None);

    // A human can undo it, and an agent can undo its own raise only by being human, so it can't.
    env.store.undo_batch(&env.human.next_batch(), clear.batch_id).await.unwrap();
    assert_eq!(env.store.get_task(&env.human, &task.key).await.unwrap().grade, Some(gr(3)));
    let own = a.next_batch();
    env.store.update_task(&own, &task.key, patch(Some(gr(4))), None).await.unwrap();
    assert!(matches!(env.store.undo_batch(&a.next_batch(), own.batch_id).await, Err(Error::Forbidden(_))));
    env.store.undo_batch(&env.human.next_batch(), own.batch_id).await.unwrap();
    assert_eq!(env.store.get_task(&env.human, &task.key).await.unwrap().grade, Some(gr(3)));

    // Reverting an agent's work is for a person: another agent's revert is refused whole, not skipped.
    let b = env.agent("b").await;
    let other = env.task_with(NewTask { title: "other".into(), grade: Some(gr(2)), ..Default::default() }).await;
    let since = env.now() - jiff::SignedDuration::from_secs(60);
    // The agent also retitled two other tasks, one before and one after the grade change, so whichever order the
    // revert walks them in, some of its work is reverted before the refusal.
    let before = env.task("before").await;
    let after = env.task("after").await;
    let retitle = |t: &str| TaskPatch { title: Some(t.into()), ..Default::default() };
    env.store.update_task(&a.next_batch(), &before.key, retitle("before, retitled"), None).await.unwrap();
    env.store.update_task(&a.next_batch(), &other.key, patch(Some(gr(4))), None).await.unwrap();
    env.store.update_task(&a.next_batch(), &after.key, retitle("after, retitled"), None).await.unwrap();
    let report = env.store.revert_actor(&b.next_batch(), a.actor_id(), since).await;
    assert!(matches!(report, Err(Error::Forbidden(_))), "an agent's revert is refused whole: {report:?}");
    assert_eq!(env.store.get_task(&env.human, &other.key).await.unwrap().grade, Some(gr(4)));
    // All or nothing: the agent's other changes are still in place after the refusal.
    assert_eq!(env.store.get_task(&env.human, &before.key).await.unwrap().title, "before, retitled");
    assert_eq!(env.store.get_task(&env.human, &after.key).await.unwrap().title, "after, retitled");
    env.store.revert_actor(&env.human.next_batch(), a.actor_id(), since).await.unwrap();
    assert_eq!(env.store.get_task(&env.human, &other.key).await.unwrap().grade, Some(gr(2)));
    assert_eq!(env.store.get_task(&env.human, &before.key).await.unwrap().title, "before");
    assert_eq!(env.store.get_task(&env.human, &after.key).await.unwrap().title, "after");
}

#[tokio::test]
async fn ready_and_list_filter_by_grade() {
    let env = Env::new().await;
    let graded = |title: &str, g| NewTask { title: title.into(), grade: Some(g), ..Default::default() };
    env.task("none").await;
    env.task_with(graded("one", gr(1))).await;
    env.task_with(graded("three", gr(3))).await;
    let titles = |tasks: Vec<trailhead_core::Task>| tasks.into_iter().map(|t| t.title).collect::<Vec<_>>();
    let ready = async |g| titles(env.store.ready(&env.human, None, None, g).await.unwrap());
    let list = async |g| {
        let f = TaskFilter { grade: g, sort: TaskSort::CreatedAt, ..Default::default() };
        titles(env.store.list_tasks(&env.human, f).await.unwrap())
    };
    assert_eq!(ready(GradeFilter::Any).await.len(), 3);
    assert_eq!(ready(GradeFilter::Ungraded).await, ["none"]);
    assert_eq!(ready(GradeFilter::Is(gr(3))).await, ["three"]);
    assert_eq!(list(GradeFilter::Graded).await, ["one", "three"]);
    assert_eq!(list(GradeFilter::Ungraded).await, ["none"]);
    assert_eq!(list(GradeFilter::Is(gr(1))).await, ["one"]);
    assert!(GradeFilter::parse("9").is_err());
    assert_eq!(GradeFilter::parse("graded").unwrap(), GradeFilter::Graded);
}

#[tokio::test]
async fn a_cancelled_task_records_what_it_duplicates() {
    let env = Env::new().await;
    let orig = env.task("CI is red on main").await;
    let dup = env.task("main CI broken").await;
    let dup_of =
        |key: Option<&str>, status| TaskPatch { status, duplicate_of: Some(key.map(Into::into)), ..Default::default() };

    // Only a cancelled task can be a duplicate, and not of itself.
    let open = dup_of(Some(&orig.key), None);
    assert!(matches!(env.store.update_task(&env.human, &dup.key, open, None).await, Err(Error::Invalid(_))));
    let itself = dup_of(Some(&dup.key), Some(Status::Cancelled));
    assert!(matches!(env.store.update_task(&env.human, &dup.key, itself, None).await, Err(Error::Invalid(_))));

    let done = dup_of(Some(&orig.key), Some(Status::Cancelled));
    let cancelled = env.store.update_task(&env.human, &dup.key, done, None).await.unwrap();
    assert_eq!(cancelled.duplicate_of, Some(orig.id));
    let d = env.store.task_detail(&env.human, &dup.key).await.unwrap();
    assert_eq!(d.duplicate_of.as_deref(), Some(orig.key.as_str()));
    let d = env.store.task_detail(&env.human, &orig.key).await.unwrap();
    assert_eq!(d.duplicates, vec![dup.key.clone()]);

    // Reopening clears it.
    let reopened = env.store.update_task(&env.human, &dup.key, status(Status::Open), None).await.unwrap();
    assert_eq!(reopened.duplicate_of, None);
    assert!(env.store.task_detail(&env.human, &orig.key).await.unwrap().duplicates.is_empty());
}

#[tokio::test]
async fn undoing_a_duplicate_cancel_restores_the_task() {
    let env = Env::new().await;
    let orig = env.task("CI is red on main").await;
    let dup = env.task("main CI broken").await;
    let patch =
        TaskPatch { status: Some(Status::Cancelled), duplicate_of: Some(Some(orig.key.clone())), ..Default::default() };
    let batch = env.human.next_batch();
    env.store.update_task(&batch, &dup.key, patch, None).await.unwrap();
    env.store.undo_batch(&env.human, batch.batch_id).await.unwrap();
    let back = env.store.get_task(&env.human, &dup.key).await.unwrap();
    assert_eq!((back.status, back.duplicate_of), (Status::Open, None));
}

#[tokio::test]
async fn similar_tasks_finds_unfinished_titles_that_share_most_words() {
    let env = Env::new().await;
    let ci = env.task("CI is failing on the main branch").await;
    env.task("Write the release notes").await;
    let finished = env.task("main branch CI failing again").await;
    env.store.update_task(&env.human, &finished.key, status(Status::Cancelled), None).await.unwrap();
    let new = env.task("Fix failing CI on main").await;

    let keys = |ts: Vec<trailhead_core::Task>| ts.into_iter().map(|t| t.key).collect::<Vec<_>>();
    let similar = env.store.similar_tasks(&env.human, "AUTH", &new.title, Some(new.id)).await.unwrap();
    assert_eq!(keys(similar), vec![ci.key.clone()]);
    // One shared word isn't enough.
    assert!(env.store.similar_tasks(&env.human, "AUTH", "Notes on main", None).await.unwrap().is_empty());
}

#[tokio::test]
async fn similar_tasks_counts_capitalized_two_letter_acronyms() {
    let env = Env::new().await;
    let ui = env.task("UI and CI tests").await;
    let similar = env.store.similar_tasks(&env.human, "AUTH", "CI UI", None).await.unwrap();
    assert_eq!(similar.into_iter().map(|t| t.key).collect::<Vec<_>>(), vec![ui.key]);
    // Lowercase two-letter words are still noise.
    assert!(env.store.similar_tasks(&env.human, "AUTH", "ci ui", None).await.unwrap().is_empty());
}

#[tokio::test]
async fn similar_tasks_ignores_two_letter_function_words_in_all_caps_titles() {
    let env = Env::new().await;
    env.task("MOVE DB TO PG").await;
    // Shared function words (TO) are not enough to match.
    assert!(env.store.similar_tasks(&env.human, "AUTH", "SEND IT TO OR IN ON", None).await.unwrap().is_empty());
    assert!(env.store.similar_tasks(&env.human, "AUTH", "FIX BUG TO ON PG", None).await.unwrap().is_empty());
    // Acronyms still count.
    assert_eq!(env.store.similar_tasks(&env.human, "AUTH", "DB PG", None).await.unwrap().len(), 1);
}

#[tokio::test]
async fn listing_by_title_ignores_case_and_surrounding_space() {
    let env = Env::new().await;
    let wanted = env.task("Cover the edge").await;
    env.task("Cover the edge case").await;
    let by = |t: &str| TaskFilter { title: Some(t.into()), ..Default::default() };
    for title in ["Cover the edge", "  cover THE edge\n"] {
        let found = env.store.list_tasks(&env.human, by(title)).await.unwrap();
        assert_eq!(found.into_iter().map(|t| t.key).collect::<Vec<_>>(), vec![wanted.key.clone()], "{title:?}");
    }
    assert!(env.store.list_tasks(&env.human, by("cover")).await.unwrap().is_empty());
}

#[tokio::test]
async fn changes_requested_is_computed_from_the_latest_verdict_and_handoff() {
    let env = Env::new().await;
    let s = &env.store;
    let a = env.agent("a").await;
    let wanting = TaskFilter { changes_requested: Some(true), statuses: vec![Status::InReview], ..Default::default() };
    let t = env.task("reworked").await;
    s.update_task(&env.human, &t.key, status(Status::InReview), None).await.unwrap();
    assert_eq!(s.task_detail(&env.human, &t.key).await.unwrap().changes_requested, None);

    // A request_changes verdict is the flag; the status stays in_review.
    let ask =
        s.add_comment(&env.human, &t.key, NewComment::review(Verdict::RequestChanges, "fix the tests")).await.unwrap();
    let d = s.task_detail(&env.human, &t.key).await.unwrap();
    assert_eq!((d.task.status, d.changes_requested), (Status::InReview, Some(ask.id)));
    let listed: Vec<_> = s.list_tasks(&env.human, wanting.clone()).await.unwrap().into_iter().map(|t| t.key).collect();
    assert_eq!(listed, std::slice::from_ref(&t.key));

    // A rework that is claimed and given back, or whose lease lapses, returns to review, not to open.
    s.claim(&a, &t.key, None).await.unwrap();
    assert_eq!(s.task_detail(&env.human, &t.key).await.unwrap().changes_requested, None);
    assert_eq!(s.release(&a, &t.key).await.unwrap().status, Status::InReview);
    s.claim(&a, &t.key, Some(60)).await.unwrap();
    env.advance(120);
    s.reap_expired_claims(&env.human).await.unwrap();
    assert_eq!(s.get_task(&env.human, &t.key).await.unwrap().status, Status::InReview);

    // A handoff after the verdict answers it.
    s.claim(&a, &t.key, None).await.unwrap();
    s.add_comment(&a, &t.key, comment(CommentKind::Handoff, "fixed")).await.unwrap();
    s.update_task(&a, &t.key, status(Status::InReview), None).await.unwrap();
    assert_eq!(s.task_detail(&env.human, &t.key).await.unwrap().changes_requested, None);
    assert!(s.list_tasks(&env.human, wanting.clone()).await.unwrap().is_empty());
    let answered =
        TaskFilter { changes_requested: Some(false), statuses: vec![Status::InReview], ..Default::default() };
    assert_eq!(s.list_tasks(&env.human, answered).await.unwrap().len(), 1);

    // Only the newest verdict counts: an approval after a request clears it, and a later request sets it again.
    s.add_comment(&env.human, &t.key, NewComment::review(Verdict::RequestChanges, "again")).await.unwrap();
    s.add_comment(&env.human, &t.key, NewComment::review(Verdict::Approve, "fine")).await.unwrap();
    assert_eq!(s.task_detail(&env.human, &t.key).await.unwrap().changes_requested, None);
    let again = s.add_comment(&env.human, &t.key, NewComment::review(Verdict::RequestChanges, "no")).await.unwrap();
    assert_eq!(s.task_detail(&env.human, &t.key).await.unwrap().changes_requested, Some(again.id));

    // Outside review there is no flag, and a task never claimed from review goes back to open.
    s.update_task(&env.human, &t.key, status(Status::Open), None).await.unwrap();
    assert_eq!(s.task_detail(&env.human, &t.key).await.unwrap().changes_requested, None);
    s.claim(&a, &t.key, None).await.unwrap();
    assert_eq!(s.release(&a, &t.key).await.unwrap().status, Status::Open);
}

#[tokio::test]
async fn revert_actor_skips_a_parent_cycle_and_still_reverts_the_rest() {
    let env = Env::new().await;
    let a = env.task("a").await;
    let b = env.task("b").await;
    let other = env.task("other").await;
    let under = |p: Option<&str>| TaskPatch { parent: Some(p.map(Into::into)), ..Default::default() };
    env.store.update_task(&env.human, &a.key, under(Some(&b.key)), None).await.unwrap();
    let agent = env.agent("rogue").await;
    let since = env.now();
    env.advance(1);
    env.store.update_task(&agent.next_batch(), &a.key, under(None), None).await.unwrap();
    env.store
        .update_task(
            &agent.next_batch(),
            &other.key,
            TaskPatch { title: Some("vandalised".into()), ..Default::default() },
            None,
        )
        .await
        .unwrap();
    env.store.update_task(&env.human, &b.key, under(Some(&a.key)), None).await.unwrap();

    // Restoring a under b would form a cycle with the human's move, so it's skipped, not fatal.
    let report = env.store.revert_actor(&env.human.next_batch(), agent.actor_id(), since).await.unwrap();
    assert_eq!(report.skipped.len(), 1);
    assert_eq!(report.skipped[0].entity_id, a.id.to_string());
    assert_eq!(report.skipped[0].later_event, None);
    assert!(report.skipped[0].reason.contains("can't become its parent"), "{}", report.skipped[0].reason);
    assert_eq!(env.store.get_task(&env.human, &other.key).await.unwrap().title, "other");
    assert_eq!(env.store.get_task(&env.human, &a.key).await.unwrap().parent_id, None);
}

#[tokio::test]
async fn with_unfinished_blockers_names_only_tasks_held_up_by_open_blockers() {
    let env = Env::new().await;
    let open = env.task("open").await;
    let finished = env.task("finished").await;
    let held = env.task("held").await;
    let freed = env.task("freed").await;
    let free = env.task("free").await;
    env.store.add_dependency(&env.human, &open.key, &held.key).await.unwrap();
    env.store.add_dependency(&env.human, &finished.key, &freed.key).await.unwrap();
    env.store.update_task(&env.human, &finished.key, status(Status::Done), None).await.unwrap();

    let ids = [held.id, freed.id, free.id];
    let blocked = env.store.with_unfinished_blockers(&ids).await.unwrap();
    assert_eq!(blocked, std::collections::HashSet::from([held.id]));
}

#[tokio::test]
async fn a_lapsing_claim_returns_to_review_after_the_claim_is_undone_and_redone() {
    let env = Env::new().await;
    let s = &env.store;
    let a = env.agent("a").await;
    let t = env.task("reworked after undo").await;
    s.update_task(&env.human, &t.key, status(Status::InReview), None).await.unwrap();
    s.add_comment(&env.human, &t.key, NewComment::review(Verdict::RequestChanges, "fix it")).await.unwrap();

    // Claim, undo the claim (back to in_review), then undo that undo (claimed again).
    let claim = a.next_batch();
    s.claim(&claim, &t.key, Some(60)).await.unwrap();
    let undo = env.human.next_batch();
    s.undo_batch(&undo, claim.batch_id).await.unwrap();
    assert_eq!(s.get_task(&env.human, &t.key).await.unwrap().status, Status::InReview);
    s.undo_batch(&env.human.next_batch(), undo.batch_id).await.unwrap();
    assert_eq!(s.get_task(&env.human, &t.key).await.unwrap().status, Status::InProgress);

    // The lapsed lease still goes back to review.
    env.advance(120);
    s.reap_expired_claims(&env.human).await.unwrap();
    assert_eq!(s.get_task(&env.human, &t.key).await.unwrap().status, Status::InReview);
}

#[tokio::test]
async fn a_lapsing_claim_ignores_an_undone_claim_from_review() {
    let env = Env::new().await;
    let s = &env.store;
    let a = env.agent("a").await;
    let t = env.task("claimed from open after an undone claim").await;
    s.update_task(&env.human, &t.key, status(Status::InReview), None).await.unwrap();
    s.add_comment(&env.human, &t.key, NewComment::review(Verdict::RequestChanges, "fix it")).await.unwrap();

    // Claim from review, undo it, send the task back to open, then claim it from there.
    let claim = a.next_batch();
    s.claim(&claim, &t.key, None).await.unwrap();
    s.undo_batch(&env.human.next_batch(), claim.batch_id).await.unwrap();
    s.update_task(&env.human, &t.key, status(Status::Open), None).await.unwrap();
    s.claim(&a, &t.key, Some(60)).await.unwrap();
    env.advance(120);
    s.reap_expired_claims(&env.human).await.unwrap();
    assert_eq!(s.get_task(&env.human, &t.key).await.unwrap().status, Status::Open);
}

#[tokio::test]
async fn blocks_and_duplicates_sort_by_key_number() {
    let env = Env::new().await;
    let root = env.task("root").await;
    let late = env.task("late").await;
    let early = env.task("early").await;
    // Keys only reach four digits after a long time, so rewrite them.
    let prefix = root.key.0.rsplit_once('-').unwrap().0.to_string();
    let conn = env.raw_conn().await;
    for (task, n) in [(&late, 1000), (&early, 999)] {
        conn.execute(
            "UPDATE tasks SET key = ?1 WHERE id = ?2",
            libsql::params![format!("{prefix}-{n}"), task.id.to_string()],
        )
        .await
        .unwrap();
    }
    let keys = [format!("{prefix}-999"), format!("{prefix}-1000")];
    for key in &keys {
        env.store.add_dependency(&env.human, &root.key, key).await.unwrap();
        let cancel = TaskPatch {
            status: Some(Status::Cancelled),
            duplicate_of: Some(Some(root.key.clone())),
            ..Default::default()
        };
        env.store.update_task(&env.human, key, cancel, None).await.unwrap();
    }
    let d = env.store.task_detail(&env.human, &root.key).await.unwrap();
    let got = |v: &[trailhead_core::TaskKey]| v.iter().map(|k| k.0.clone()).collect::<Vec<_>>();
    assert_eq!(got(&d.blocks), keys);
    assert_eq!(got(&d.duplicates), keys);
}

#[tokio::test]
async fn parent_cycles_lists_each_existing_cycle() {
    let env = Env::new().await;
    assert!(env.store.parent_cycles(&env.human).await.unwrap().is_empty());
    let a = env.task("a").await;
    let b = env.task("b").await;
    let c = env.task("c").await;
    let d = env.task("d").await;
    let e = env.task("e").await;
    let f = env.task("f").await;
    // a -> b -> c -> a is a cycle; d hangs under it; e <-> f is another; the API can't build them.
    let conn = env.raw_conn().await;
    for (task, parent) in [(&a, &b), (&b, &c), (&c, &a), (&d, &a), (&e, &f), (&f, &e)] {
        conn.execute(
            "UPDATE tasks SET parent_id = ?1 WHERE id = ?2",
            libsql::params![parent.id.to_string(), task.id.to_string()],
        )
        .await
        .unwrap();
    }
    let keys = |t: &[&trailhead_core::Task]| t.iter().map(|t| t.key.to_string()).collect::<Vec<_>>();
    let cycles = env.store.parent_cycles(&env.human).await.unwrap();
    assert_eq!(cycles, vec![keys(&[&a, &b, &c]), keys(&[&e, &f])]);
}

#[tokio::test]
async fn a_person_sets_a_parked_task_aside_in_one_undoable_write() {
    let env = Env::new().await;
    let t = env.task_with(NewTask { title: "t".into(), grade: Some(gr(2)), ..Default::default() }).await;
    let agent = env.agent("factory").await;
    env.store.claim(&agent, &t.key, None).await.unwrap();
    env.store
        .update_task(
            &agent,
            &t.key,
            TaskPatch { metadata: Some(json!({"factory": {"attempt": 3}})), ..Default::default() },
            None,
        )
        .await
        .unwrap();
    env.store.add_comment(&agent, &t.key, comment(CommentKind::Question, "Which first?")).await.unwrap();
    env.store.add_comment(&agent, &t.key, comment(CommentKind::Question, "And then?")).await.unwrap();

    let refused = env.store.set_aside(&agent, &t.key, None).await.unwrap_err();
    assert!(matches!(refused, Error::Forbidden(_)), "an agent can't: {refused:?}");

    // The agent still holds its claim: a person sets it aside all the same, and the claim goes.
    let ctx = env.human.next_batch();
    let after = env.store.set_aside(&ctx, &t.key, Some("  too big for now  ".into())).await.unwrap();
    assert_eq!((after.status, after.grade), (Status::Open, None));
    assert_eq!(after.metadata["factory"]["attempt"], json!(3), "the factory's record is kept");
    let marker = &after.metadata["factory"]["set_aside"];
    assert_eq!(marker["by"], json!("Lane"));
    assert_eq!(marker["question"], json!("And then?"));
    assert_eq!(marker["note"], json!("too big for now"));
    let detail = env.store.task_detail(&env.human, &t.key).await.unwrap();
    assert!(detail.claim.is_none(), "the claim was dropped");

    let comments = env.store.list_comments(&env.human, &t.key).await.unwrap();
    assert!(comments.iter().filter(|c| c.kind == CommentKind::Question).all(|c| c.resolved_at.is_some()));
    let note = comments.iter().find(|c| c.kind == CommentKind::Note).unwrap();
    assert_eq!(note.body, "Set aside by Lane: the factory leaves it until it is graded again.\ntoo big for now");
    assert_eq!(note.addressed_to, Some(agent.actor_id()), "it answers the question's author");

    env.store.undo_batch(&env.human.next_batch(), ctx.batch_id).await.unwrap();
    let back = env.store.get_task(&env.human, &t.key).await.unwrap();
    assert_eq!((back.status, back.grade), (Status::NeedsInput, Some(gr(2))));
    assert!(back.metadata["factory"].get("set_aside").is_none());
}

#[tokio::test]
async fn a_task_in_progress_or_closed_cant_be_set_aside() {
    let env = Env::new().await;
    let t = env.task("t").await;
    let agent = env.agent("a").await;
    env.store.claim(&agent, &t.key, None).await.unwrap();
    env.store.update_task(&agent, &t.key, status(Status::InProgress), None).await.unwrap();
    let err = env.store.set_aside(&env.human, &t.key, None).await.unwrap_err();
    assert!(matches!(&err, Error::Invalid(why) if why.contains("in progress")), "{err:?}");
    env.store.update_task(&env.human, &t.key, status(Status::Done), None).await.unwrap();
    assert!(matches!(env.store.set_aside(&env.human, &t.key, None).await, Err(Error::Invalid(_))));

    // In review, it is set aside with no question to answer.
    let r = env.task_with(NewTask { title: "r".into(), grade: Some(gr(1)), ..Default::default() }).await;
    env.store.update_task(&env.human, &r.key, status(Status::InReview), None).await.unwrap();
    let after = env.store.set_aside(&env.human, &r.key, None).await.unwrap();
    assert_eq!((after.status, after.grade), (Status::Open, None));
    assert_eq!(after.metadata["factory"]["set_aside"]["question"], json!(null));
    let notes = env.store.list_comments(&env.human, &r.key).await.unwrap();
    assert_eq!(notes.iter().filter(|c| c.kind == CommentKind::Note && c.addressed_to.is_none()).count(), 1);
}

#[tokio::test]
async fn approving_a_plan_grades_its_open_ungraded_subtasks_and_marks_the_spec_task() {
    let env = Env::new().await;
    let spec = env
        .task_with(NewTask {
            title: "spec".into(),
            metadata: Some(json!({"plan": {"spec": {}}})),
            ..Default::default()
        })
        .await;
    let child = |title: &str, grade: Option<Grade>| NewTask {
        title: title.into(),
        parent: Some(spec.key.clone()),
        grade,
        ..Default::default()
    };
    let a = env.task_with(child("a", None)).await;
    let b = env.task_with(child("b", None)).await;
    let mine = env.task_with(child("already graded", Some(gr(3)))).await;
    let agent = env.agent("factory").await;
    env.store.claim(&agent, &spec.key, None).await.unwrap();
    let both = BTreeMap::from([(a.key.0.clone(), gr(1)), (b.key.0.to_lowercase(), gr(2))]);
    let busy = env.store.approve_plan(&env.human, &spec.key, &both).await.unwrap_err();
    assert!(matches!(&busy, Error::Invalid(why) if why.contains("planner is working")), "{busy:?}");
    let ask = NewComment::new(CommentKind::Question, "Here is the plan");
    env.store.add_comment(&agent, &spec.key, ask).await.unwrap();
    assert_eq!(env.store.get_task(&env.human, &spec.key).await.unwrap().status, Status::NeedsInput);

    let forbidden = env.store.approve_plan(&agent, &spec.key, &both).await.unwrap_err();
    assert!(matches!(forbidden, Error::Forbidden(_)), "{forbidden:?}");
    let one = BTreeMap::from([(a.key.0.clone(), gr(1))]);
    let missing = env.store.approve_plan(&env.human, &spec.key, &one).await.unwrap_err();
    assert!(matches!(&missing, Error::Invalid(why) if why.contains(&b.key.0)), "{missing:?}");
    let mut stray = both.clone();
    stray.insert(mine.key.0.clone(), gr(1));
    let refused = env.store.approve_plan(&env.human, &spec.key, &stray).await.unwrap_err();
    assert!(matches!(&refused, Error::Invalid(why) if why.contains(&mine.key.0)), "{refused:?}");
    assert_eq!(env.store.get_task(&env.human, &a.key).await.unwrap().grade, None, "a refusal grades nothing");

    let after = env.store.approve_plan(&env.human, &spec.key, &both).await.unwrap();
    assert_eq!((after.status, after.grade), (Status::Open, None));
    let plan = TaskPlan::of(&after.metadata).unwrap();
    assert!(plan.spec.unwrap().approved.is_some() && !TaskPlan::of(&after.metadata).unwrap().awaits_planner());
    let grade = async |key: &TaskKey| env.store.get_task(&env.human, key).await.unwrap().grade;
    assert_eq!(
        (grade(&a.key).await, grade(&b.key).await, grade(&mine.key).await),
        (Some(gr(1)), Some(gr(2)), Some(gr(3)))
    );
    let comments = env.store.list_comments(&env.human, &spec.key).await.unwrap();
    assert!(comments.iter().all(|c| c.kind != CommentKind::Question || c.resolved_at.is_some()));
    assert!(comments.iter().any(|c| c.kind == CommentKind::Note && c.body.contains("Plan approved by")));

    let twice = env.store.approve_plan(&env.human, &spec.key, &both).await.unwrap_err();
    assert!(matches!(&twice, Error::Invalid(why) if why.contains("already approved")), "{twice:?}");
    let plain = env.task("plain").await;
    assert!(matches!(env.store.approve_plan(&env.human, &plain.key, &both).await, Err(Error::Invalid(_))));
}

#[tokio::test]
async fn a_reviewer_finishes_a_parent_whose_subtasks_are_all_finished_without_a_review_of_its_own() {
    let env = Env::new().await;
    let reviewer = env.agent("factory").await;
    let project = env.store.get_project(&env.human, "AUTH").await.unwrap();
    let patch =
        ProjectPatch { require_review: Some(true), reviewers: Some(vec!["factory".into()]), ..ProjectPatch::default() };
    env.store.update_project(&env.human, &project.key, patch, None).await.unwrap();
    let parent = env.task("parent").await;
    let child = |title: &str| NewTask { title: title.into(), parent: Some(parent.key.clone()), ..Default::default() };
    let (a, b) = (env.task_with(child("a")).await, env.task_with(child("b")).await);
    let finish = async || env.store.update_task(&reviewer, &parent.key, status(Status::Done), None).await;

    assert!(matches!(finish().await, Err(Error::ReviewRequired)), "its subtasks are unfinished");
    env.store.update_task(&env.human, &a.key, status(Status::Cancelled), None).await.unwrap();
    env.store.update_task(&env.human, &b.key, status(Status::Cancelled), None).await.unwrap();
    assert!(matches!(finish().await, Err(Error::ReviewRequired)), "all cancelled is dropped, not finished");
    env.store.update_task(&env.human, &b.key, status(Status::Open), None).await.unwrap();
    env.store.update_task(&env.human, &b.key, status(Status::Done), None).await.unwrap();
    assert_eq!(finish().await.unwrap().status, Status::Done);

    let alone = env.task("no subtasks").await;
    let refused = env.store.update_task(&reviewer, &alone.key, status(Status::Done), None).await;
    assert!(matches!(refused, Err(Error::ReviewRequired)), "{refused:?}");
    let other = env.agent("worker").await;
    let again = env.task("another parent").await;
    let kid = NewTask { title: "kid".into(), parent: Some(again.key.clone()), ..Default::default() };
    let kid = env.task_with(kid).await;
    env.store.update_task(&env.human, &kid.key, status(Status::Done), None).await.unwrap();
    let refused = env.store.update_task(&other, &again.key, status(Status::Done), None).await;
    assert!(matches!(refused, Err(Error::ReviewRequired)), "only a reviewer closes a finished parent: {refused:?}");
}

#[tokio::test]
async fn parent_cycles_order_keys_by_number() {
    let env = Env::new().await;
    let mut tasks = Vec::new();
    for i in 0..10 {
        tasks.push(env.task(&format!("t{i}")).await);
    }
    // Tasks 9 and 10 (AUTH-9, AUTH-10) form a cycle; it starts at the lower number.
    let (nine, ten) = (&tasks[8], &tasks[9]);
    let conn = env.raw_conn().await;
    for (task, parent) in [(nine, ten), (ten, nine)] {
        conn.execute(
            "UPDATE tasks SET parent_id = ?1 WHERE id = ?2",
            libsql::params![parent.id.to_string(), task.id.to_string()],
        )
        .await
        .unwrap();
    }
    let cycles = env.store.parent_cycles(&env.human).await.unwrap();
    assert_eq!(cycles, vec![vec![nine.key.to_string(), ten.key.to_string()]]);
}
