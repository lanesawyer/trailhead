//! The trailhead's queue and the resort, as plain lists from the mirrors with no window: the next few ready tasks the
//! factory will take, in the order it takes them, waiting at the foot of their project's trail; and the last few
//! tasks it merged, at the resort the gondolas come down to.
//!
//! The factory's order (`docs/factory/operating.md`, "Handing it work"; `docs/factory/ordering.md`): an open, graded
//! direct subtask of one of its queue tasks, with no unfinished blocker, by priority raised to the highest of the open
//! tasks it blocks (directly or through a chain), then a rework of an open pull request before a fresh task, then by
//! due date and age. The mirror has no rank, so tasks a person ranked by hand within a priority may stand in another
//! order than the factory takes them; and a project pointed at a repo with no queue task isn't read here.

use std::collections::{BTreeMap, HashMap, HashSet};

use trailhead_factory::RunRecord;
use trailhead_model::{Dependency, Status, Task};
use uuid::Uuid;

use crate::factory::project_of;

/// How many of a trail's queue wait at its foot.
pub const QUEUE_SHOWN: usize = 4;
/// How many merges the resort holds.
pub const RESORT_HOLDS: usize = 5;

/// The tasks waiting in line at each trail's foot, by key, each with its place in its project's line (`0` next), at
/// most [`QUEUE_SHOWN`] to a project. `queues` are the factory's queue tasks' keys; `busy` the keys it is already
/// working (a run, a sandbox held).
pub fn queue(tasks: &[&Task], dependencies: &[&Dependency], queues: &[String], busy: &[&str]) -> Vec<(String, usize)> {
    let by_id: HashMap<Uuid, &Task> = tasks.iter().map(|t| (t.id, *t)).collect();
    let open = |id: &Uuid| by_id.get(id).is_some_and(|t| !t.status.is_closed());
    let mut blocks: HashMap<Uuid, Vec<Uuid>> = HashMap::new();
    let mut blocked: HashSet<Uuid> = HashSet::new();
    for d in dependencies {
        blocks.entry(d.blocker_id).or_default().push(d.blocked_id);
        // A blocker the mirror lacks (the nil id: outside the token's scope) is unfinished as far as anyone can tell.
        if d.blocker_id.is_nil() || open(&d.blocker_id) {
            blocked.insert(d.blocked_id);
        }
    }
    let in_queue = |t: &Task| {
        t.parent_id.and_then(|p| by_id.get(&p)).is_some_and(|parent| queues.iter().any(|q| q == parent.key.as_str()))
    };
    let mut ready: Vec<(&Task, u8, bool)> = tasks
        .iter()
        .filter(|t| t.status == Status::Open && t.grade.is_some() && in_queue(t))
        .filter(|t| !blocked.contains(&t.id) && !busy.contains(&t.key.as_str()))
        .map(|t| (*t, raised(t, &blocks, &by_id), rework(t)))
        .collect();
    ready.sort_by(|a, b| {
        (a.1, !a.2, a.0.due_on.is_none(), a.0.due_on, a.0.created_at, a.0.key.as_str()).cmp(&(
            b.1,
            !b.2,
            b.0.due_on.is_none(),
            b.0.due_on,
            b.0.created_at,
            b.0.key.as_str(),
        ))
    });
    let mut places: BTreeMap<&str, usize> = BTreeMap::new();
    let mut out = Vec::new();
    for (task, _, _) in ready {
        let Some(project) = project_of(task.key.as_str()) else { continue };
        let place = places.entry(project).or_default();
        if *place < QUEUE_SHOWN {
            out.push((task.key.to_string(), *place));
        }
        *place += 1;
    }
    out
}

/// `task`'s priority raised to the highest (lowest number) among the open tasks it blocks, directly or through a
/// chain.
fn raised(task: &Task, blocks: &HashMap<Uuid, Vec<Uuid>>, by_id: &HashMap<Uuid, &Task>) -> u8 {
    let mut best = task.priority.get();
    let mut seen = HashSet::from([task.id]);
    let mut next: Vec<Uuid> = blocks.get(&task.id).cloned().unwrap_or_default();
    while let Some(id) = next.pop() {
        if !seen.insert(id) {
            continue;
        }
        if let Some(t) = by_id.get(&id).filter(|t| !t.status.is_closed()) {
            best = best.min(t.priority.get());
            next.extend(blocks.get(&id).into_iter().flatten().copied());
        }
    }
    best
}

/// Whether `task` is a rework: its pull request is open, waiting on a fix.
fn rework(task: &Task) -> bool {
    RunRecord::of(task).is_ok_and(|run| run.pr.is_some() && run.merged.is_none())
}

/// The tasks the factory merged most recently, newest first, at most [`RESORT_HOLDS`].
pub fn resort(tasks: &[&Task]) -> Vec<String> {
    let mut merged: Vec<&Task> = tasks
        .iter()
        .copied()
        .filter(|t| t.status == Status::Done && RunRecord::of(t).is_ok_and(|run| run.merged.is_some()))
        .collect();
    merged.sort_by(|a, b| b.updated_at.cmp(&a.updated_at).then(a.key.as_str().cmp(b.key.as_str())));
    merged.into_iter().take(RESORT_HOLDS).map(|t| t.key.to_string()).collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use trailhead_shell::fixture::{self, at, sid};

    use super::*;

    fn task(id: &str, key: &str, status: &str, priority: i64, parent: Option<&str>) -> Task {
        let mut t = json!({"id": id, "key": key, "status": status, "priority": priority, "grade": 2, "created_at": at(id.len() as u8)});
        if let Some(p) = parent {
            t["parent_id"] = json!(sid(p));
        }
        fixture::task(t)
    }

    fn depends(blocker: &str, blocked: &str) -> Dependency {
        serde_json::from_value(json!({"workspace_id": sid("w"), "blocker_id": sid(blocker), "blocked_id": sid(blocked),
            "created_at": at(1)}))
        .unwrap()
    }

    #[test]
    fn the_queue_is_the_factorys_order_by_project_and_only_what_it_would_take() {
        let mut tasks = vec![
            task("q", "T-100", "open", 3, None),
            task("a", "T-1", "open", 3, Some("q")),
            task("bb", "T-2", "open", 2, Some("q")),
            task("ccc", "T-3", "open", 3, Some("q")),
            task("d", "T-4", "open", 1, None),
            task("e", "T-5", "in_progress", 1, Some("q")),
            task("f", "T-6", "open", 1, Some("q")),
            task("g", "T-7", "open", 1, Some("q")),
            task("hh", "O-1", "open", 4, Some("q")),
        ];
        // T-3 blocks T-4, a P1 outside the queue, and T-1 blocks T-6, a P1 in it: both go as P1s, the older first.
        // T-6 waits on T-1, still open. T-7 is ungraded. O-1 is another project's line.
        tasks[7].grade = None;
        let deps = [depends("ccc", "d"), depends("a", "f")];
        let refs: Vec<&Task> = tasks.iter().collect();
        let dep_refs: Vec<&Dependency> = deps.iter().collect();
        let got = queue(&refs, &dep_refs, &["T-100".into()], &[]);
        assert_eq!(got, [("T-1".into(), 0), ("T-3".into(), 1), ("T-2".into(), 2), ("O-1".into(), 0)]);
        let busy = queue(&refs, &dep_refs, &["T-100".into()], &["T-1"]);
        assert_eq!(busy[0], ("T-3".into(), 0), "one already taken leaves the line");
    }

    #[test]
    fn a_rework_goes_before_a_fresh_task_of_its_priority_and_a_line_stops_at_four() {
        let mut tasks: Vec<Task> =
            (0..7).map(|i| task(&"x".repeat(i + 1), &format!("T-{i}"), "open", 2, Some("q"))).collect();
        tasks.push(task("q", "T-100", "open", 2, None));
        tasks[5].metadata = json!({"factory": {"pr": {"repo": {"owner": "o", "name": "r"}, "number": 3, "url": "u"}}});
        let refs: Vec<&Task> = tasks.iter().collect();
        let got = queue(&refs, &[], &["T-100".into()], &[]);
        assert_eq!(got.len(), QUEUE_SHOWN);
        assert_eq!(got[0], ("T-5".into(), 0));
    }

    #[test]
    fn the_resort_holds_the_last_merges_newest_first() {
        let pr = json!({"repo": {"owner": "o", "name": "r"}, "number": 1, "url": "u"});
        let merged = json!({"factory": {"pr": pr, "merged": {"by": "merger", "pr": pr}}});
        let mut tasks: Vec<Task> = (0..8)
            .map(|i| {
                let mut t = task(&format!("m{i}"), &format!("T-{i}"), "done", 2, None);
                t.metadata = merged.clone();
                t.updated_at = fixture::task(json!({"updated_at": at(i as u8)})).updated_at;
                t
            })
            .collect();
        tasks.push(task("n", "T-9", "done", 2, None));
        let refs: Vec<&Task> = tasks.iter().collect();
        assert_eq!(resort(&refs), ["T-7", "T-6", "T-5", "T-4", "T-3"]);
    }
}
