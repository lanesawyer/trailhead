use trailhead_model::key_number;

use super::*;
use crate::claims::live_claims;

/// What the board shows. `None` means all. `project` and `parent` are keys (`TRAIL`, `TRAIL-102`); `holder` is
/// the id of whoever holds the claim.
#[derive(Resource, Default, Debug, Clone, PartialEq, Eq)]
pub struct Filter {
    pub project: Option<String>,
    pub parent: Option<String>,
    pub holder: Option<String>,
    /// Show the closed columns (done, cancelled) too. They are left off unless this is set.
    pub closed: bool,
    /// Show only the factory's tasks: those under one of its queue tasks and those with `factory` metadata from a run.
    pub factory: bool,
    /// What the header's search box says. Narrows the board to tasks whose key or title match, and adds the ones the
    /// server found deeper down.
    pub query: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FilterKey {
    #[default]
    Project,
    Parent,
    Holder,
}

impl FilterKey {
    pub(super) const ALL: [FilterKey; 3] = [FilterKey::Project, FilterKey::Parent, FilterKey::Holder];

    pub(super) fn name(self) -> &'static str {
        match self {
            FilterKey::Project => "project",
            FilterKey::Parent => "parent",
            FilterKey::Holder => "holder",
        }
    }
}

impl Filter {
    pub fn get(&self, key: FilterKey) -> &Option<String> {
        match key {
            FilterKey::Project => &self.project,
            FilterKey::Parent => &self.parent,
            FilterKey::Holder => &self.holder,
        }
    }

    pub(super) fn get_mut(&mut self, key: FilterKey) -> &mut Option<String> {
        match key {
            FilterKey::Project => &mut self.project,
            FilterKey::Parent => &mut self.parent,
            FilterKey::Holder => &mut self.holder,
        }
    }
}

/// A choice for a filter: the value to match and what to show for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub value: String,
    pub label: String,
}

/// The values each filter can take now, for its dropdown to list after "all".
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Options {
    pub projects: Vec<Choice>,
    pub parents: Vec<Choice>,
    pub holders: Vec<Choice>,
}

impl Options {
    pub fn of(&self, key: FilterKey) -> &[Choice] {
        match key {
            FilterKey::Project => &self.projects,
            FilterKey::Parent => &self.parents,
            FilterKey::Holder => &self.holders,
        }
    }
}

/// What a badge on a card says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BadgeKind {
    Priority,
    Grade,
    /// A task under a factory queue with no grade: the factory skips it until a person grades it.
    NeedsGrade,
    Holder,
    /// A task the factory has: queued, or carrying a run's metadata.
    Factory,
    /// Open questions, with their count.
    Questions,
    /// An in-review task whose newest review asks for changes, with no handoff since: the rework is the factory's
    /// move (or a person's), not the reviewer's.
    ChangesRequested,
    /// An open task with unfinished blockers, with their count; the hint names them.
    Blocked,
    /// Pictures attached to the task (screenshots before and after a change), with their count.
    Pictures,
    /// The task's status, on a card that doesn't sit in its status's column (a node of the graph).
    Status,
    /// A task outside the graph's parent that this one waits on, by key.
    Needs,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Badge {
    pub kind: BadgeKind,
    pub label: String,
    /// The theme token that tints the badge; none leaves it dim.
    pub tone: Option<Token>,
    /// What a hover says, for a badge whose label is short for something longer.
    pub hint: Option<String>,
}

impl Badge {
    /// A badge with no hover of its own.
    pub fn new(kind: BadgeKind, label: impl Into<String>, tone: Option<Token>) -> Badge {
        Badge { kind, label: label.into(), tone, hint: None }
    }
}

/// A tool button on a card. What each does is [`CardAction::act`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CardAction {
    Edit,
    Comment,
    /// Answers the oldest open question; the inspector lists the rest.
    Answer {
        comment_id: String,
        question: String,
    },
}

impl CardAction {
    pub(super) fn act(&self, key: &str) -> Act {
        let key = key.to_string();
        match self {
            CardAction::Edit => Act::Edit(key),
            CardAction::Comment => Act::Comment(key),
            CardAction::Answer { comment_id, question } => {
                Act::Answer { key, comment_id: comment_id.clone(), question: question.clone() }
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Card {
    pub id: String,
    pub key: String,
    pub title: String,
    /// `TRAIL-102` when this task is a subtask whose parent isn't in the same column (a nested card says it by
    /// sitting under its parent).
    pub parent: Option<String>,
    /// 0 for a top-level card, one more than its parent's for a subtask shown under it in the same column.
    pub depth: usize,
    /// Priority, factory, grade, holder, changes requested, blockers, open questions and pictures, in that order,
    /// leaving out what the task doesn't have.
    pub badges: Vec<Badge>,
    /// Edit and comment, and answer when a question is open.
    pub actions: Vec<CardAction>,
    /// Where a search matched this task when its key and title did not: "in description: …".
    pub found: Option<String>,
    /// Its pull request, which a tool button opens in the browser.
    pub pr: Option<PrLink>,
    /// The agent holding it, whom a tool button opens in the inspector. A person holding it has no such view.
    pub holder: Option<HolderLink>,
    /// Whether it has subtasks or is a spec task, so a tool button opens the graph of them.
    pub graph: bool,
}

/// An agent holding a task: its id (what `Subject::Agent` carries) and its name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HolderLink {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Column {
    pub status: Status,
    pub cards: Vec<Card>,
}

#[derive(Resource, Default, Debug, Clone, PartialEq, Eq)]
pub struct BoardView {
    pub columns: Vec<Column>,
    pub options: Options,
}

/// Everything [`build`] reads, as the mirror holds it.
#[derive(Default, Clone, Copy)]
pub struct Input<'a> {
    pub projects: &'a [Project],
    pub tasks: &'a [Task],
    pub claims: &'a [Claim],
    /// The blocker edges.
    pub dependencies: &'a [Dependency],
    pub comments: &'a [Comment],
    /// The tasks' pictures (their metadata).
    pub attachments: &'a [Attachment],
    pub agents: &'a [Agent],
    pub users: &'a [User],
    /// The keys of the factory's queue tasks, whose subtasks the factory works.
    pub queues: &'a [String],
    /// What the server found for the filter's query, if it has answered it.
    pub deep: &'a [DeepHit],
    /// The time claims are judged against: core expires them lazily, so one past its `expires_at` may still be
    /// in the mirror.
    pub now: Timestamp,
}

/// Whether `task` is a spec task (`docs/app-platform.md`, "Planning an ask"), whose plan the graph shows even before
/// it has subtasks.
pub fn is_spec(task: &Task) -> bool {
    trailhead_model::TaskPlan::of(&task.metadata).is_some_and(|p| p.spec.is_some())
}

/// Groups the tasks passing `filter` into one column per status (empty ones included; done and cancelled
/// only when `closed`), with subtasks under their parent, and works out
/// what each filter can offer.
pub fn build(input: Input, filter: &Filter) -> BoardView {
    build_with(input, filter, true)
}

/// Every task in the project keyed `project`, closed ones included, as cards in the board's order (by status, then
/// urgency) without nesting: a subtask is a card of its own that names its parent.
pub fn grid(input: Input, project: &str) -> Vec<Card> {
    let filter = Filter { project: Some(project.to_string()), closed: true, ..default() };
    build_with(input, &filter, false).columns.into_iter().flat_map(|c| c.cards).collect()
}

/// [`build`], with subtasks under their parent in a column when `nest`, else each a top-level card naming its parent.
pub(crate) fn build_with(input: Input, filter: &Filter, nest: bool) -> BoardView {
    let project_key: HashMap<Uuid, &str> = input.projects.iter().map(|p| (p.id, p.key.as_str())).collect();
    let task_key: HashMap<Uuid, &str> = input.tasks.iter().map(|t| (t.id, t.key.as_str())).collect();
    // Holders are agents or, for a claim a person made, users.
    let holder_name: HashMap<Uuid, &str> = input
        .agents
        .iter()
        .map(|a| (a.id, a.name.as_str()))
        .chain(input.users.iter().map(|u| (u.id, u.name.as_str())))
        .collect();
    // The claim is keyed by its task.
    let holder_of: HashMap<Uuid, Uuid> =
        live_claims(input.claims, input.now).into_iter().map(|(task, c)| (task, c.holder_id)).collect();
    let holder_label = |id: Uuid| holder_name.get(&id).map_or_else(|| short(id), |n| n.to_string());
    // The blockers of each task that haven't finished, by the statuses mirrored now (the rule of core's `ready`), so
    // one finishing clears the badge with no fetch. A blocker the mirror lacks (deleted) doesn't count, but the nil id
    // stands for one outside the token's scope, unfinished as far as anyone can tell.
    let status_of: HashMap<Uuid, Status> = input.tasks.iter().map(|t| (t.id, t.status)).collect();
    let mut unfinished: HashMap<Uuid, Vec<&str>> = HashMap::new();
    let mut hidden: HashMap<Uuid, usize> = HashMap::new();
    for d in input.dependencies {
        if d.blocker_id.is_nil() {
            *hidden.entry(d.blocked_id).or_default() += 1;
            continue;
        }
        if let (Some(status), Some(key)) = (status_of.get(&d.blocker_id), task_key.get(&d.blocker_id))
            && !status.is_closed()
        {
            unfinished.entry(d.blocked_id).or_default().push(key);
        }
    }
    let parent_key = |t: &Task| t.parent_id.and_then(|p| task_key.get(&p).copied());

    let mut questions: HashMap<Uuid, Vec<&Comment>> = HashMap::new();
    for c in input.comments {
        if c.kind == CommentKind::Question && c.resolved_at.is_none() {
            questions.entry(c.task_id).or_default().push(c);
        }
    }

    // The comments of each in-review task, which decide whether it is waiting on a rework.
    let in_review: HashSet<Uuid> = input.tasks.iter().filter(|t| t.status == Status::InReview).map(|t| t.id).collect();
    let mut reviews: HashMap<Uuid, Vec<&Comment>> = HashMap::new();
    for c in input.comments.iter().filter(|c| in_review.contains(&c.task_id)) {
        reviews.entry(c.task_id).or_default().push(c);
    }

    let in_queue = |t: &Task| parent_key(t).is_some_and(|k| input.queues.iter().any(|q| q == k));
    let is_factory = |t: &Task| in_queue(t) || crate::factory::factory_ran(t);

    let in_project = |t: &Task| filter.project.as_deref().is_none_or(|k| project_key.get(&t.project_id) == Some(&k));
    let passes = |t: &Task| {
        in_project(t)
            && filter.parent.as_deref().is_none_or(|k| parent_key(t) == Some(k))
            && filter.holder.as_deref().is_none_or(|h| holder_of.get(&t.id).is_some_and(|id| id.to_string() == h))
            && (!filter.factory || is_factory(t))
    };
    let query = filter.query.trim();
    let deep_hit = |t: &Task| input.deep.iter().find(|h| h.id == t.id.to_string());
    let local = |t: &Task| matches_key_or_title(query, t.key.as_str(), &t.title);
    // A task only the server found is shown with where it matched.
    let found = |t: &Task| if query.is_empty() || local(t) { None } else { deep_hit(t).map(found_hint) };
    let searched = |t: &Task| query.is_empty() || local(t) || deep_hit(t).is_some();

    let parents: HashSet<Uuid> = input.tasks.iter().filter_map(|t| t.parent_id).collect();
    let mut pictures: HashMap<Uuid, usize> = HashMap::new();
    for a in input.attachments.iter().filter(|a| a.deleted_at.is_none()) {
        *pictures.entry(a.task_id).or_default() += 1;
    }
    let card = |t: &Task, depth: usize, with_parent: bool| {
        let mut open: Vec<&Comment> = questions.get(&t.id).cloned().unwrap_or_default();
        open.sort_by_key(|c| c.created_at);
        let p = t.priority;
        let mut badges = vec![Badge::new(BadgeKind::Priority, format!("P{p}"), Some(priority_tone(p)))];
        if is_factory(t) {
            badges.push(Badge::new(BadgeKind::Factory, "factory", Some(token::FACTORY)));
        }
        if let Some(grade) = t.grade {
            badges.push(Badge::new(BadgeKind::Grade, format!("G{grade}"), Some(grade_tone(grade))));
        } else if !t.status.is_closed() && in_queue(t) {
            badges.push(Badge::new(BadgeKind::NeedsGrade, "needs grade", Some(token::STATUS_WARN)));
        }
        if let Some(holder) = holder_of.get(&t.id) {
            badges.push(Badge::new(BadgeKind::Holder, holder_badge(&holder_label(*holder)), None));
        }
        if trailhead_model::changes_requested(t.status, reviews.get(&t.id).into_iter().flatten().copied()).is_some() {
            badges.push(Badge::new(BadgeKind::ChangesRequested, "changes requested", Some(token::STATUS_WARN)));
        }
        let out_of_view = hidden.get(&t.id).copied().unwrap_or(0);
        let keys = unfinished.get(&t.id).cloned().unwrap_or_default();
        if !t.status.is_closed() && (!keys.is_empty() || out_of_view > 0) {
            badges.push(blocked_badge(keys, out_of_view));
        }
        if !open.is_empty() {
            badges.push(Badge::new(BadgeKind::Questions, format!("? {}", open.len()), Some(token::STATUS_WARN)));
        }
        if let Some(&n) = pictures.get(&t.id) {
            badges.push(Badge::new(BadgeKind::Pictures, format!("pictures · {n}"), None));
        }
        let mut actions = vec![CardAction::Edit, CardAction::Comment];
        if let Some(q) = open.first() {
            actions.push(CardAction::Answer { comment_id: q.id.to_string(), question: q.body.clone() });
        }
        Card {
            id: t.id.to_string(),
            key: t.key.0.clone(),
            title: t.title.clone(),
            parent: parent_key(t).filter(|_| with_parent).map(str::to_string),
            depth,
            badges,
            actions,
            found: found(t),
            pr: pr_link(t),
            holder: holder_of.get(&t.id).and_then(|id| {
                input
                    .agents
                    .iter()
                    .find(|a| a.id == *id)
                    .map(|a| HolderLink { id: id.to_string(), name: a.name.clone() })
            }),
            graph: parents.contains(&t.id) || is_spec(t),
        }
    };

    let shown: Vec<&Task> = input.tasks.iter().filter(|t| passes(t) && searched(t)).collect();
    let mut columns = Vec::new();
    for status in Status::ALL {
        if !filter.closed && status.is_closed() {
            continue;
        }
        let mut here: Vec<&Task> = shown.iter().copied().filter(|t| t.status == status).collect();
        // Urgent first, then by key number, so the order doesn't shuffle with every update.
        here.sort_by_key(|t| (t.priority, key_number(t.key.as_str()), t.key.clone()));
        let cards = if nest {
            nested(&here).into_iter().map(|(t, depth)| card(t, depth, depth == 0)).collect()
        } else {
            here.iter().map(|t| card(t, 0, true)).collect()
        };
        columns.push(Column { status, cards });
    }

    let choice = |value: &str, label: String| Choice { value: value.to_string(), label };
    let projects = {
        let mut keys: Vec<&str> = project_key.values().copied().collect();
        keys.sort();
        keys.into_iter().map(|k| choice(k, k.to_string())).collect()
    };
    // With a project picked, only the parents of its tasks.
    let parents = {
        let ids: BTreeSet<Uuid> = input.tasks.iter().filter(|t| in_project(t)).filter_map(|t| t.parent_id).collect();
        let title: HashMap<Uuid, &str> = input.tasks.iter().map(|t| (t.id, t.title.as_str())).collect();
        let mut keys: Vec<(&str, &str)> = ids
            .iter()
            .filter_map(|id| Some((*task_key.get(id)?, title.get(id).copied().unwrap_or_default())))
            .collect();
        keys.sort_by_key(|(k, _)| (key_number(k), k.to_string()));
        keys.into_iter().map(|(k, t)| choice(k, parent_label(k, t))).collect()
    };
    // Likewise only the holders of its tasks.
    let holders = {
        let ids: BTreeSet<Uuid> =
            input.tasks.iter().filter(|t| in_project(t)).filter_map(|t| holder_of.get(&t.id).copied()).collect();
        let mut v: Vec<Choice> = ids.into_iter().map(|id| choice(&id.to_string(), holder_label(id))).collect();
        v.sort_by(|a, b| a.label.cmp(&b.label));
        v
    };
    BoardView { columns, options: Options { projects, parents, holders } }
}

/// A column's tasks with each one's subtasks right after it, however deep, and how deep each is. Every task comes out
/// exactly once: a loop of parents, which core doesn't allow, would still start at one of its own.
fn nested<'a>(here: &[&'a Task]) -> Vec<(&'a Task, usize)> {
    let ids: HashSet<Uuid> = here.iter().map(|t| t.id).collect();
    let mut children: HashMap<Uuid, Vec<&Task>> = HashMap::new();
    for &t in here {
        if let Some(parent) = t.parent_id {
            children.entry(parent).or_default().push(t);
        }
    }
    let tops = here.iter().filter(|t| t.parent_id.is_none_or(|p| !ids.contains(&p)));
    let (mut out, mut seen) = (Vec::new(), HashSet::new());
    for &start in tops.chain(here) {
        let mut todo = vec![(start, 0)];
        while let Some((t, depth)) = todo.pop() {
            if seen.insert(t.id) {
                out.push((t, depth));
                todo.extend(children.get(&t.id).into_iter().flatten().rev().map(|c| (*c, depth + 1)));
            }
        }
    }
    out
}

/// The badge of a task with unfinished blockers: how many, and on a hover which, `out_of_view` of them being
/// outside the token's scope and so nameless.
fn blocked_badge(mut keys: Vec<&str>, out_of_view: usize) -> Badge {
    keys.sort_unstable_by(|a, b| trailhead_model::cmp_keys(a, b));
    let mut named = keys.join(", ");
    if out_of_view > 0 {
        let more = format!("{out_of_view} outside this token's view");
        named = if named.is_empty() { more } else { format!("{named} and {more}") };
    }
    Badge {
        kind: BadgeKind::Blocked,
        label: format!("blocked · {}", keys.len() + out_of_view),
        tone: Some(token::STATUS_WARN),
        hint: Some(format!("Blocked by {named}")),
    }
}

/// Whether every word of `query` matches the task's key or title, ignoring case. A word matches the key when it starts
/// it (`trail-80`) or its number (`801`), so `801` finds TRAIL-801 and not TRAIL-1801; it matches the title anywhere.
pub(super) fn matches_key_or_title(query: &str, key: &str, title: &str) -> bool {
    let (key, title) = (key.to_lowercase(), title.to_lowercase());
    let number = key.rsplit('-').next().unwrap_or_default();
    query.split_whitespace().map(str::to_lowercase).all(|w| {
        key.starts_with(&w) || (w.chars().all(|c| c.is_ascii_digit()) && number.starts_with(&w)) || title.contains(&w)
    })
}

/// The card's line for a task the server found by its description or a comment.
pub(super) fn found_hint(hit: &DeepHit) -> String {
    let place = match hit.field.as_str() {
        "comment" => "comment",
        "title" => "title",
        _ => "description",
    };
    format!("in {place}: {}", hit.snippet.split_whitespace().collect::<Vec<_>>().join(" "))
}

pub(super) fn short(id: Uuid) -> String {
    id.to_string().chars().take(8).collect()
}

/// How many characters of a holder's name a badge shows.
pub(super) const HOLDER_BADGE_CHARS: usize = 12;

/// An agent's name for a badge: without its parent (`factory/trail-103-a1` is `trail-103-a1`), cut with an ellipsis
/// when still long.
pub(super) fn holder_badge(name: &str) -> String {
    let own = name.rsplit('/').next().unwrap_or(name);
    if own.chars().count() <= HOLDER_BADGE_CHARS {
        return own.to_string();
    }
    own.chars().take(HOLDER_BADGE_CHARS - 1).chain(['…']).collect()
}

/// How many characters of a parent's title its filter option shows.
pub(super) const PARENT_TITLE_CHARS: usize = 40;

/// A parent's filter option: its key, then its title cut with an ellipsis when long, since a key alone says nothing.
pub(super) fn parent_label(key: &str, title: &str) -> String {
    if title.is_empty() {
        return key.to_string();
    }
    let title = if title.chars().count() <= PARENT_TITLE_CHARS {
        title.to_string()
    } else {
        title.chars().take(PARENT_TITLE_CHARS - 1).chain(['…']).collect()
    };
    format!("{key} {title}")
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use trailhead_model::Priority;
    use trailhead_shell::fixture::{at, project_json, sid, task_json};

    use super::super::testing::*;
    use super::*;

    #[test]
    fn groups_by_status_with_subtasks_under_their_parent() {
        let view = run(&Filter { closed: true, ..Default::default() });
        assert_eq!(view.columns.len(), Status::ALL.len());
        // TRAIL-105 is a subtask of TRAIL-102 in the same column, so it nests under it.
        assert_eq!(keys(&view, Status::Open), [("TRAIL-102".into(), 0), ("TRAIL-105".into(), 1)]);
        // TRAIL-104 nests under TRAIL-103; TRAIL-103's parent is in another column, so it names it instead.
        assert_eq!(
            keys(&view, Status::InProgress),
            [("OPS-1".into(), 0), ("TRAIL-103".into(), 0), ("TRAIL-104".into(), 1)]
        );
        let col = view.columns.iter().find(|c| c.status == Status::InProgress).unwrap();
        let parents: Vec<_> = col.cards.iter().map(|c| c.parent.as_deref()).collect();
        assert_eq!(parents, [None, Some("TRAIL-102"), None]);
    }

    #[test]
    fn subtasks_nest_as_deep_as_they_go_and_every_task_shows_once() {
        let order = |tasks: &[(&str, Option<&str>)]| {
            let tasks = tasks.iter().map(|(id, parent)| task_json(json!({"id": id, "key": id, "parent_id": parent})));
            let tasks = typed::<Task>(tasks.collect());
            let here: Vec<&Task> = tasks.iter().collect();
            nested(&here).into_iter().map(|(t, depth)| (t.key.to_string(), depth)).collect::<Vec<_>>()
        };
        let at = |key: &str, depth| (key.to_string(), depth);
        assert_eq!(
            order(&[("T-1", None), ("T-2", Some("T-1")), ("T-3", Some("T-2")), ("T-4", Some("T-1"))]),
            [at("T-1", 0), at("T-2", 1), at("T-3", 2), at("T-4", 1)]
        );
        assert_eq!(order(&[("T-1", Some("T-2")), ("T-2", Some("T-1"))]), [at("T-1", 0), at("T-2", 1)], "a loop");
    }

    #[test]
    fn a_task_with_unfinished_blockers_says_how_many_and_names_them() {
        let (projects, mut tasks, claims, comments, agents) = input_json();
        // OPS-1 is finished, so it blocks nothing any more, and being done it shows no badge of its own.
        tasks[4]["status"] = json!("done");
        let dep = |blocker: &str, blocked: &str| json!({"workspace_id": sid("w1"), "blocker_id": sid(blocker), "blocked_id": sid(blocked), "created_at": at(1)});
        let dep_nil = |blocked: &str| json!({"workspace_id": sid("w1"), "blocker_id": "00000000-0000-0000-0000-000000000000", "blocked_id": sid(blocked), "created_at": at(1)});
        let dependencies = typed::<Dependency>(vec![
            dep("t104", "t105"),
            dep("t103", "t105"),
            dep("t200", "t105"),
            dep("t104", "t200"),
            dep("t999", "t102"),
            dep_nil("t103"),
            dep_nil("t105"),
        ]);
        let (projects, tasks, claims, comments, agents) = (
            typed::<Project>(projects),
            typed::<Task>(tasks),
            typed::<Claim>(claims),
            typed::<Comment>(comments),
            typed::<Agent>(agents),
        );
        let view = build(
            Input {
                projects: &projects,
                tasks: &tasks,
                claims: &claims,
                dependencies: &dependencies,
                comments: &comments,
                agents: &agents,
                now: at_now(),
                ..Default::default()
            },
            &Filter { closed: true, ..Default::default() },
        );
        let blocked = |key: &str| card(&view, key).badges.iter().find(|b| b.kind == BadgeKind::Blocked).cloned();
        let badge = blocked("TRAIL-105").unwrap();
        assert_eq!(badge.label, "blocked · 3");
        assert_eq!(badge.hint.as_deref(), Some("Blocked by TRAIL-103, TRAIL-104 and 1 outside this token's view"));
        // A blocker outside the token's view is all the card can say about TRAIL-103.
        let only_hidden = blocked("TRAIL-103").unwrap();
        assert_eq!(only_hidden.label, "blocked · 1");
        assert_eq!(only_hidden.hint.as_deref(), Some("Blocked by 1 outside this token's view"));
        assert_eq!(badge.tone, Some(token::STATUS_WARN));
        // Done, or blocked only by a task the mirror doesn't have: nothing to say.
        assert_eq!(blocked("OPS-1"), None);
        assert_eq!(blocked("TRAIL-102"), None);
    }

    #[test]
    fn an_in_review_task_with_changes_requested_says_so_and_stays_in_review() {
        use trailhead_shell::fixture::{comment, task};
        let first = "01900000-0000-7000-8000-000000000001";
        let second = "01900000-0000-7000-8000-000000000002";
        let tasks = [
            task(json!({"id": "t1", "key": "TRAIL-1", "status": "in_review"})),
            task(json!({"id": "t2", "key": "TRAIL-2", "status": "in_review"})),
            task(json!({"id": "t3", "key": "TRAIL-3", "status": "open"})),
        ];
        let comments = [
            comment(json!({"id": first, "task_id": "t1", "kind": "review", "verdict": "request_changes"})),
            // TRAIL-2's request was answered by a handoff after it.
            comment(json!({"id": first, "task_id": "t2", "kind": "review", "verdict": "request_changes"})),
            comment(json!({"id": second, "task_id": "t2", "kind": "handoff"})),
            // Not in review, so nothing to wait on.
            comment(json!({"id": first, "task_id": "t3", "kind": "review", "verdict": "request_changes"})),
        ];
        let projects = [trailhead_shell::fixture::project(json!({"id": "p1", "key": "TRAIL"}))];
        let view = build(
            Input { projects: &projects, tasks: &tasks, comments: &comments, now: at_now(), ..Default::default() },
            &Filter::default(),
        );
        let flagged = |key: &str| card(&view, key).badges.iter().any(|b| b.kind == BadgeKind::ChangesRequested);
        assert_eq!(keys(&view, Status::InReview), [("TRAIL-1".into(), 0), ("TRAIL-2".into(), 0)]);
        assert!(flagged("TRAIL-1") && !flagged("TRAIL-2") && !flagged("TRAIL-3"));
    }

    #[test]
    fn a_card_counts_its_live_pictures() {
        let tasks = [
            trailhead_shell::fixture::task(json!({"id": "t1", "key": "TRAIL-1"})),
            trailhead_shell::fixture::task(json!({"id": "t2", "key": "TRAIL-2"})),
        ];
        let picture = |id: &str, deleted: bool| {
            let at = if deleted { json!("2026-10-02T00:00:00Z") } else { json!(null) };
            trailhead_shell::fixture::attachment(json!({"id": id, "task_id": "t1", "deleted_at": at}))
        };
        let attachments = [picture("f1", false), picture("f2", false), picture("f3", true)];
        let projects = [trailhead_shell::fixture::project(json!({"id": "p1", "key": "TRAIL"}))];
        let view = build(
            Input {
                projects: &projects,
                tasks: &tasks,
                attachments: &attachments,
                now: at_now(),
                ..Default::default()
            },
            &Filter::default(),
        );
        let pictures = |key: &str| card(&view, key).badges.iter().find(|b| b.kind == BadgeKind::Pictures).cloned();
        assert_eq!(pictures("TRAIL-1").map(|b| b.label), Some("pictures · 2".into()));
        assert_eq!(pictures("TRAIL-2"), None);
    }
    #[test]
    fn badges_show_priority_grade_holder_and_the_open_question_count() {
        let view = run(&Filter::default());
        assert_eq!(
            badges(card(&view, "TRAIL-103")),
            [
                (BadgeKind::Priority, "P2"),
                (BadgeKind::Factory, "factory"),
                (BadgeKind::Grade, "G3"),
                (BadgeKind::Holder, "trail-103-a1"),
                (BadgeKind::Questions, "? 1"),
            ]
        );
        // No grade, no holder, no question: only the priority. A holder that isn't an agent shows as a short id.
        assert_eq!(badges(card(&view, "TRAIL-102")), [(BadgeKind::Priority, "P2")]);
        let short = &sid("u1")[..8];
        assert_eq!(badges(card(&view, "OPS-1")), [(BadgeKind::Priority, "P2"), (BadgeKind::Holder, short)]);
    }

    #[test]
    fn a_card_held_by_an_agent_links_to_it_and_one_held_by_a_person_does_not() {
        let view = run(&Filter::default());
        let link = card(&view, "TRAIL-103").holder.clone().expect("an agent holds it");
        assert_eq!((link.id, link.name), (sid("a1"), "factory/trail-103-a1".to_string()));
        assert_eq!(card(&view, "OPS-1").holder, None);
        assert_eq!(card(&view, "TRAIL-102").holder, None);
    }

    #[test]
    fn an_ungraded_task_under_a_factory_queue_is_flagged_and_a_graded_one_is_not() {
        let view = run(&Filter::default());
        // TRAIL-105 is open under the queue TRAIL-102 with no grade.
        let flagged = badges(card(&view, "TRAIL-105"));
        assert_eq!(flagged.last(), Some(&(BadgeKind::NeedsGrade, "needs grade")));
        let tone = card(&view, "TRAIL-105").badges.last().unwrap().tone.clone();
        assert_eq!(tone, Some(token::STATUS_WARN));
        // TRAIL-103 is under it too but graded; TRAIL-104 and OPS-1 are not under a queue; the queue itself isn't.
        for key in ["TRAIL-103", "TRAIL-104", "OPS-1", "TRAIL-102"] {
            assert!(card(&view, key).badges.iter().all(|b| b.kind != BadgeKind::NeedsGrade), "{key}");
        }
    }
    #[test]
    fn the_priority_badge_carries_its_priority_token_and_others_do_not() {
        let view = run(&Filter::default());
        let badge =
            |key: &str, kind: BadgeKind| card(&view, key).badges.iter().find(|b| b.kind == kind).unwrap().tone.clone();
        assert_eq!(badge("TRAIL-103", BadgeKind::Priority), Some(token::PRIORITY_2));
        assert_eq!(badge("TRAIL-103", BadgeKind::Grade), Some(token::GRADE_3));
        assert_eq!(badge("TRAIL-103", BadgeKind::Questions), Some(token::STATUS_WARN));
        let tones = Priority::ALL.map(priority_tone);
        assert_eq!(tones, [token::PRIORITY_1, token::PRIORITY_2, token::PRIORITY_3, token::PRIORITY_4]);
    }

    #[test]
    fn a_long_holder_name_is_cut_short() {
        assert_eq!(holder_badge("factory/trail-103-a1"), "trail-103-a1");
        assert_eq!(holder_badge("a-very-long-agent-name"), "a-very-long…");
        assert_eq!(holder_badge("claude"), "claude");
    }

    #[test]
    fn a_card_with_a_pr_links_to_it() {
        let view = run(&Filter::default());
        let pr = card(&view, "TRAIL-104").pr.clone().unwrap();
        assert_eq!((pr.label.as_str(), pr.url.as_str()), ("o/r#9", "https://host/o/r/pull/9"));
        assert!(card(&view, "TRAIL-102").pr.is_none());
    }

    #[test]
    fn every_card_can_be_edited_and_commented_and_only_one_with_a_question_can_be_answered() {
        let view = run(&Filter::default());
        assert_eq!(card(&view, "TRAIL-102").actions, [CardAction::Edit, CardAction::Comment]);
        let asked = card(&view, "TRAIL-103");
        let answer = CardAction::Answer { comment_id: sid("c1"), question: "which db?".into() };
        assert_eq!(asked.actions, [CardAction::Edit, CardAction::Comment, answer.clone()]);
        // The buttons send the commands the forms already handle.
        assert_eq!(asked.actions[0].act(&asked.key), Act::Edit("TRAIL-103".into()));
        assert_eq!(asked.actions[1].act(&asked.key), Act::Comment("TRAIL-103".into()));
        assert_eq!(
            answer.act(&asked.key),
            Act::Answer { key: "TRAIL-103".into(), comment_id: sid("c1"), question: "which db?".into() }
        );
    }

    #[test]
    fn a_card_carries_no_handoff_or_question_body_but_names_its_parent() {
        let view = run(&Filter::default());
        let card = card(&view, "TRAIL-103");
        assert_eq!(card.parent.as_deref(), Some("TRAIL-102"));
        assert!(card.badges.iter().all(|b| !b.label.contains("which db?") && !b.label.contains("second")));
    }

    #[test]
    fn the_factory_filter_keeps_queued_tasks_and_tasks_with_run_metadata() {
        let keys = |view: &BoardView| {
            view.columns.iter().flat_map(|c| c.cards.iter().map(|c| c.key.clone())).collect::<Vec<_>>()
        };
        let all = run(&Filter::default());
        let only = run(&Filter { factory: true, ..Default::default() });
        // 103 and 105 are under the queue task, 104 has a run's metadata; 102 and OPS-1 (only skipped as ungraded) are
        // neither.
        assert_eq!(keys(&only), ["TRAIL-105", "TRAIL-103", "TRAIL-104"].map(String::from));
        assert!(keys(&all).len() > keys(&only).len());
        // They stay in their usual columns.
        for (status, key) in [(Status::InProgress, "TRAIL-103"), (Status::Open, "TRAIL-105")] {
            assert!(only.columns.iter().find(|c| c.status == status).unwrap().cards.iter().any(|c| c.key == key));
        }
        // Off, nothing is left out; the badge marks the factory's tasks either way.
        let flagged = |view: &BoardView| {
            let mut v: Vec<_> = view
                .columns
                .iter()
                .flat_map(|c| &c.cards)
                .filter(|c| c.badges.iter().any(|b| b.kind == BadgeKind::Factory))
                .map(|c| c.key.clone())
                .collect();
            v.sort();
            v
        };
        assert_eq!(flagged(&all), ["TRAIL-103", "TRAIL-104", "TRAIL-105"]);
        // It combines with the other filters.
        let both = run(&Filter { factory: true, parent: Some("TRAIL-102".into()), ..Default::default() });
        assert_eq!(keys(&both), ["TRAIL-105", "TRAIL-103"].map(String::from));
    }

    #[test]
    fn done_and_cancelled_are_hidden_until_asked_for() {
        let names = |f: Filter| run(&f).columns.into_iter().map(|c| c.status).collect::<Vec<_>>();
        use Status::*;
        assert_eq!(names(Filter::default()), [Open, InProgress, NeedsInput, InReview, Approved]);
        assert_eq!(names(Filter { closed: true, ..Default::default() }), Status::ALL);
    }

    /// The keys on the board for a search over TRAIL-801, TRAIL-1801 and OPS-9, with the server's `deep` hits.
    fn searched(query: &str, filter: Filter, deep: &[DeepHit]) -> Vec<String> {
        let task = |id: &str, key: &str, title: &str, project: &str| {
            task_json(json!({"id": id, "key": key, "title": title, "project_id": project}))
        };
        let tasks = typed::<Task>(vec![
            task("t801", "TRAIL-801", "Search the board", "p1"),
            task("t1801", "TRAIL-1801", "Fix the Migration", "p1"),
            task("t9", "OPS-9", "Rotate the search keys", "p2"),
        ]);
        let projects = typed::<Project>(vec![
            project_json(json!({"id": "p1", "key": "TRAIL"})),
            project_json(json!({"id": "p2", "key": "OPS"})),
        ]);
        let view = build(
            Input { projects: &projects, tasks: &tasks, deep, ..Default::default() },
            &Filter { query: query.into(), ..filter },
        );
        let mut keys: Vec<String> = view.columns.iter().flat_map(|c| c.cards.iter().map(|c| c.key.clone())).collect();
        keys.sort();
        keys
    }

    #[test]
    fn a_number_finds_that_task_and_not_one_that_merely_ends_in_it() {
        for q in ["801", "trail-801", "TRAIL-801", " 801 "] {
            assert_eq!(searched(q, Filter::default(), &[]), ["TRAIL-801"], "{q}");
        }
        assert_eq!(searched("1801", Filter::default(), &[]), ["TRAIL-1801"]);
    }

    #[test]
    fn a_title_word_matches_in_any_case_and_every_word_must() {
        assert_eq!(searched("SEARCH", Filter::default(), &[]), ["OPS-9", "TRAIL-801"]);
        assert_eq!(searched("search keys", Filter::default(), &[]), ["OPS-9"]);
        assert!(searched("nothing", Filter::default(), &[]).is_empty());
        assert_eq!(searched("", Filter::default(), &[]).len(), 3);
    }

    #[test]
    fn the_query_combines_with_a_filter() {
        let ops = Filter { project: Some("OPS".into()), ..Default::default() };
        assert_eq!(searched("search", ops, &[]), ["OPS-9"]);
    }

    #[test]
    fn a_task_only_the_server_found_is_added_with_where_it_matched() {
        let hit = DeepHit { id: sid("t1801"), field: "description".into(), snippet: "uses the\n  zarr  store".into() };
        assert_eq!(searched("zarr", Filter::default(), std::slice::from_ref(&hit)), ["TRAIL-1801"]);
        // The filter still applies to it.
        let ops = Filter { project: Some("OPS".into()), ..Default::default() };
        assert!(searched("zarr", ops, std::slice::from_ref(&hit)).is_empty());
        assert_eq!(found_hint(&hit), "in description: uses the zarr store");
        let comment = DeepHit { field: "comment".into(), ..hit };
        assert_eq!(found_hint(&comment), "in comment: uses the zarr store");
        let title = DeepHit { field: "title".into(), ..comment };
        assert_eq!(found_hint(&title), "in title: uses the zarr store");
    }

    #[test]
    fn a_task_the_local_match_already_has_carries_no_hint() {
        let tasks = typed::<Task>(vec![task_json(json!({"id": "t1", "key": "TRAIL-1", "title": "zarr"}))]);
        let deep = [DeepHit { id: sid("t1"), field: "title".into(), snippet: "zarr".into() }];
        let view = build(
            Input { tasks: &tasks, deep: &deep, ..Default::default() },
            &Filter { query: "zarr".into(), ..Default::default() },
        );
        let card = view.columns.iter().flat_map(|c| &c.cards).next().unwrap();
        assert_eq!(card.found, None);
    }

    fn many(n: usize) -> Vec<Card> {
        (0..n)
            .map(|i| Card {
                id: format!("t{i}"),
                key: format!("TRAIL-{i}"),
                title: String::new(),
                parent: None,
                depth: 0,
                badges: vec![],
                actions: vec![],
                found: None,
                pr: None,
                holder: None,
                graph: false,
            })
            .collect()
    }

    #[test]
    fn a_long_column_builds_one_page_and_counts_the_rest() {
        let cards = many(366);
        let (shown, hidden) = visible(&cards, PAGE);
        assert_eq!((shown.len(), hidden), (PAGE, 366 - PAGE));
        assert_eq!(shown[0].key, "TRAIL-0");
        // Show more adds a page, in the same order.
        let mut asked = Shown::default();
        assert_eq!(asked.limit(Status::Open), PAGE);
        asked.more(Status::Open);
        let (shown, hidden) = visible(&cards, asked.limit(Status::Open));
        assert_eq!((shown.len(), hidden), (2 * PAGE, 366 - 2 * PAGE));
        assert_eq!(shown[PAGE].key, format!("TRAIL-{PAGE}"));
        // Other columns are untouched, and a short one has nothing hidden.
        assert_eq!(asked.limit(Status::Done), PAGE);
        assert_eq!(visible(&many(3), PAGE).1, 0);
        assert!(visible(&[], PAGE).0.is_empty());
    }

    #[test]
    fn a_page_does_not_split_a_parent_from_its_subtasks() {
        let mut cards = many(PAGE + 5);
        // The parent is the page's last card; three subtasks follow it.
        for card in &mut cards[PAGE..PAGE + 3] {
            card.depth = 1;
        }
        let (shown, hidden) = visible(&cards, PAGE);
        assert_eq!((shown.len(), hidden), (PAGE + 3, 2));
        assert_eq!(shown[PAGE + 2].depth, 1);
        // A page that ends on a top-level boundary is cut where it was.
        let (shown, hidden) = visible(&cards, PAGE - 1);
        assert_eq!((shown.len(), hidden), (PAGE - 1, 6));
    }

    #[test]
    fn a_very_long_run_of_subtasks_is_cut_at_a_page() {
        let mut cards = many(4 * PAGE);
        for card in &mut cards[PAGE..] {
            card.depth = 1;
        }
        let (shown, hidden) = visible(&cards, PAGE);
        assert_eq!((shown.len(), hidden), (2 * PAGE, 2 * PAGE));
        // Asking for more carries on through the run.
        let (shown, hidden) = visible(&cards, 2 * PAGE);
        assert_eq!((shown.len(), hidden), (3 * PAGE, PAGE));
    }

    #[test]
    fn show_more_counts_what_the_next_page_adds() {
        let mut cards = many(3 * PAGE);
        // A parent ends the first page, so it already shows its 3 subtasks.
        for card in &mut cards[PAGE..PAGE + 3] {
            card.depth = 1;
        }
        // The second page would cut inside a run of 4 subtasks, so it runs on to the last.
        for card in &mut cards[2 * PAGE..2 * PAGE + 4] {
            card.depth = 1;
        }
        assert_eq!(visible(&cards, PAGE).0.len(), PAGE + 3);
        assert_eq!(next_page(&cards, PAGE), PAGE + 1);
        assert_eq!(visible(&cards, 2 * PAGE).0.len(), 2 * PAGE + 4);
        // Nothing past the end is promised.
        assert_eq!(next_page(&many(PAGE + 5), PAGE), 5);
    }

    #[test]
    fn filters_narrow_the_board() {
        let by = |f: Filter| -> Vec<String> {
            run(&f).columns.iter().flat_map(|c| c.cards.iter().map(|c| c.key.clone())).collect()
        };
        assert_eq!(by(Filter { project: Some("OPS".into()), ..Default::default() }), ["OPS-1"]);
        assert_eq!(by(Filter { parent: Some("TRAIL-102".into()), ..Default::default() }), ["TRAIL-105", "TRAIL-103"]);
        assert_eq!(by(Filter { holder: Some(sid("a1")), ..Default::default() }), ["TRAIL-103"]);
        let none = Filter { project: Some("OPS".into()), holder: Some(sid("a1")), ..Default::default() };
        assert!(by(none).is_empty());
    }

    #[test]
    fn options_list_what_the_data_has() {
        let view = run(&Filter::default());
        let labels = |c: &[Choice]| c.iter().map(|c| c.label.clone()).collect::<Vec<_>>();
        assert_eq!(labels(&view.options.projects), ["OPS", "TRAIL"]);
        assert_eq!(labels(&view.options.parents), ["TRAIL-102 title TRAIL-102", "TRAIL-103 title TRAIL-103"]);
        assert_eq!(view.options.parents[0].value, "TRAIL-102", "the filter still takes the key");
        // A holder that isn't an agent is its short id, which sorts first here.
        assert_eq!(labels(&view.options.holders), [&sid("u1")[..8], "factory/trail-103-a1"]);
    }

    #[test]
    fn a_picked_project_offers_only_its_own_parents() {
        let ops = run(&Filter { project: Some("OPS".into()), ..Default::default() });
        assert!(ops.options.parents.is_empty());
        let trail = run(&Filter { project: Some("TRAIL".into()), ..Default::default() });
        assert_eq!(trail.options.parents, run(&Filter::default()).options.parents);
    }

    #[test]
    fn a_picked_project_offers_only_the_holders_of_its_tasks() {
        let labels = |project: &str| {
            let view = run(&Filter { project: Some(project.into()), ..Default::default() });
            view.options.holders.into_iter().map(|c| c.label).collect::<Vec<_>>()
        };
        assert_eq!(labels("TRAIL"), ["factory/trail-103-a1"]);
        assert_eq!(labels("OPS"), [&sid("u1")[..8]]);
    }

    #[test]
    fn a_person_holding_a_claim_is_named_by_the_users_list() {
        let (projects, tasks, claims, comments, agents) = input_json();
        let (projects, tasks, claims, comments, agents) = (
            typed::<Project>(projects),
            typed::<Task>(tasks),
            typed::<Claim>(claims),
            typed::<Comment>(comments),
            typed::<Agent>(agents),
        );
        let users = typed::<User>(vec![json!({
            "id": sid("u1"), "workspace_id": sid("w1"), "name": "Lane", "email": null,
            "created_at": "2026-10-01T00:00:00Z"
        })]);
        let view = build(
            Input {
                projects: &projects,
                tasks: &tasks,
                claims: &claims,
                comments: &comments,
                agents: &agents,
                users: &users,
                now: at_now(),
                ..Default::default()
            },
            &Filter::default(),
        );
        assert_eq!(badges(card(&view, "OPS-1")), [(BadgeKind::Priority, "P2"), (BadgeKind::Holder, "Lane")]);
        let labels: Vec<_> = view.options.holders.iter().map(|c| c.label.clone()).collect();
        assert_eq!(labels, ["Lane", "factory/trail-103-a1"]);
    }

    #[test]
    fn a_long_parent_title_is_cut_with_an_ellipsis() {
        let label = parent_label("TRAIL-685", &"x".repeat(60));
        assert_eq!(label.chars().count(), "TRAIL-685 ".len() + PARENT_TITLE_CHARS);
        assert!(label.ends_with('…'));
        assert_eq!(parent_label("TRAIL-9", ""), "TRAIL-9");
    }
}
