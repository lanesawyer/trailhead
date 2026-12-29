//! Trailhead's domain types and the rules about them that need no database: what a task, comment or claim is, the
//! statuses and how they may change. `trailhead-core` re-exports all of it; clients that talk to the API
//! (Lookout, the factory, the daemon) use it without the store.

use jiff::Timestamp;
use jiff::civil::Date;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

pub mod app_data;
mod attachment;
pub mod config;
pub mod connector;
mod notification;
pub mod shell;
pub mod wire;

pub use attachment::*;
pub use notification::*;

/// A value that isn't a valid status, kind or other model value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError(pub String);

impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ParseError {}

macro_rules! string_enum {
    ($name:ident $label:literal { $($variant:ident => $s:literal),+ $(,)? }) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
        #[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
        #[serde(rename_all = "snake_case")]
        pub enum $name { $($variant),+ }

        impl $name {
            /// Every variant, in declaration order (lifecycle order for `Status`).
            pub const ALL: [$name; [$(stringify!($variant)),+].len()] = [$($name::$variant),+];

            pub fn as_str(self) -> &'static str {
                match self { $($name::$variant => $s),+ }
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(self.as_str())
            }
        }

        impl std::str::FromStr for $name {
            type Err = ParseError;
            fn from_str(s: &str) -> Result<Self, ParseError> {
                match s {
                    $($s => Ok($name::$variant),)+
                    _ => Err(ParseError(format!(
                        "unknown {}: {s} (expected one of: {})",
                        $label,
                        [$($s),+].join(", ")
                    ))),
                }
            }
        }
    };
}

string_enum!(Status "status" {
    Open => "open",
    InProgress => "in_progress",
    NeedsInput => "needs_input",
    InReview => "in_review",
    Approved => "approved",
    Done => "done",
    Cancelled => "cancelled",
});

impl Status {
    pub fn is_closed(self) -> bool {
        matches!(self, Status::Done | Status::Cancelled)
    }

    /// Whether a task this one blocks can be claimed stacked on it: its work is written and up for review or cleared,
    /// so there is something to build on.
    pub fn can_stack_on(self) -> bool {
        matches!(self, Status::InReview | Status::Approved)
    }

    pub fn can_transition_to(self, to: Status) -> bool {
        use Status::*;
        if self == to {
            return true;
        }
        match self {
            Open => matches!(to, InProgress | NeedsInput | InReview | Done | Cancelled),
            InProgress => matches!(to, Open | NeedsInput | InReview | Done | Cancelled),
            NeedsInput => matches!(to, Open | InProgress | InReview | Cancelled),
            InReview => matches!(to, Open | InProgress | NeedsInput | Approved | Done | Cancelled),
            Approved => matches!(to, Open | InReview | Done | Cancelled),
            Done | Cancelled => matches!(to, Open),
        }
    }
}

string_enum!(CommentKind "comment kind" {
    Handoff => "handoff",
    Progress => "progress",
    Question => "question",
    Decision => "decision",
    Note => "note",
    Review => "review",
});

string_enum!(Verdict "verdict" {
    Approve => "approve",
    RequestChanges => "request_changes",
});

string_enum!(ProjectStatus "project status" {
    Active => "active",
    Archived => "archived",
});

/// A task's key, `TRAIL-42`: its project's key, a dash and its number.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[cfg_attr(feature = "openapi", schema(value_type = String, example = "TRAIL-42"))]
pub struct TaskKey(pub String);

/// The number at the end of a task key (42 for `TRAIL-42`), or 0 if it has none: what keys sort by, so `TRAIL-9`
/// comes before `TRAIL-10`.
pub fn key_number(key: &str) -> u64 {
    key.rsplit('-').next().and_then(|n| n.parse().ok()).unwrap_or(0)
}

impl TaskKey {
    /// The key as a string slice.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The project's key: everything before the last dash, or the whole key if it has none.
    pub fn project(&self) -> &str {
        self.0.rsplit_once('-').map_or(self.0.as_str(), |(p, _)| p)
    }
}

/// Orders task keys by project key, then by number, so TRAIL-999 comes before TRAIL-1000.
/// A key without a number sorts before its project's numbered ones; ties fall back to the whole string.
pub fn cmp_keys(a: &str, b: &str) -> std::cmp::Ordering {
    fn split(key: &str) -> (&str, Option<u64>) {
        match key.rsplit_once('-') {
            Some((project, n)) => (project, n.parse().ok()),
            None => (key, None),
        }
    }
    split(a).cmp(&split(b)).then_with(|| a.cmp(b))
}

#[cfg(test)]
mod cmp_keys_tests {
    use super::cmp_keys;

    #[test]
    fn orders_by_project_then_number() {
        let mut keys = ["TRAIL-1000", "OPS-2", "TRAIL-999", "TRAIL-12", "OPS-10"];
        keys.sort_by(|a, b| cmp_keys(a, b));
        assert_eq!(keys, ["OPS-2", "OPS-10", "TRAIL-12", "TRAIL-999", "TRAIL-1000"]);
    }
}

impl PartialEq<str> for TaskKey {
    fn eq(&self, other: &str) -> bool {
        self.0 == other
    }
}

impl PartialEq<&str> for TaskKey {
    fn eq(&self, other: &&str) -> bool {
        self.0 == *other
    }
}

impl std::ops::Deref for TaskKey {
    type Target = str;

    fn deref(&self) -> &str {
        &self.0
    }
}

impl From<String> for TaskKey {
    fn from(key: String) -> TaskKey {
        TaskKey(key)
    }
}

impl From<&str> for TaskKey {
    fn from(key: &str) -> TaskKey {
        TaskKey(key.into())
    }
}

impl std::fmt::Display for TaskKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.pad(&self.0)
    }
}

/// A 1-to-4 scale serialized as its number, for [`Grade`] and [`Priority`].
macro_rules! scale {
    ($(#[$doc:meta])* $name:ident, $what:literal, $range:literal) => {
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
        #[cfg_attr(feature = "openapi", schema(value_type = u8, minimum = 1, maximum = 4))]
        #[serde(try_from = "i64", into = "u8")]
        pub struct $name(u8);

        impl $name {
            /// Every value, 1 first.
            pub const ALL: [$name; 4] = [$name(1), $name(2), $name(3), $name(4)];

            /// `n` if it is 1 to 4.
            pub const fn new(n: u8) -> Option<$name> {
                if n >= 1 && n <= 4 { Some($name(n)) } else { None }
            }

            pub const fn get(self) -> u8 {
                self.0
            }
        }

        impl TryFrom<i64> for $name {
            type Error = ParseError;
            fn try_from(n: i64) -> Result<Self, ParseError> {
                u8::try_from(n).ok().and_then($name::new).ok_or_else(|| ParseError(concat!($what, " must be ", $range).into()))
            }
        }

        impl From<$name> for u8 {
            fn from(v: $name) -> u8 {
                v.0
            }
        }

        impl From<$name> for i64 {
            fn from(v: $name) -> i64 {
                v.0.into()
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                self.0.fmt(f)
            }
        }

        impl std::str::FromStr for $name {
            type Err = ParseError;
            fn from_str(s: &str) -> Result<Self, ParseError> {
                s.trim()
                    .parse::<i64>()
                    .map_err(|_| ParseError(concat!($what, " must be ", $range).into()))
                    .and_then($name::try_from)
            }
        }
    };
}

scale!(
    /// A task's risk grade (`docs/factory/review.md#grades`), 1 (lowest risk) to 4. A human sets, lowers or clears
    /// it; an agent can only raise it.
    Grade,
    "grade",
    "1 to 4"
);

scale!(
    /// How urgent a task is, 1 (urgent) to 4 (low).
    Priority,
    "priority",
    "1 (urgent) to 4 (low)"
);

impl Default for Priority {
    fn default() -> Self {
        Priority(3)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Workspace {
    pub id: Uuid,
    pub name: String,
    pub default_claim_ttl: i64,
    pub created_at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct User {
    pub id: Uuid,
    pub workspace_id: Uuid,
    pub name: String,
    pub email: Option<String>,
    pub created_at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Agent {
    pub id: Uuid,
    pub workspace_id: Uuid,
    pub owner_user_id: Uuid,
    /// Set for a sub-agent: the agent that created it. A sub-agent's name is
    /// `<parent name>/<own name>`.
    #[serde(default)]
    pub parent_agent_id: Option<Uuid>,
    pub name: String,
    pub created_at: Timestamp,
    /// Revoking an agent also revokes every sub-agent under it.
    #[serde(default)]
    pub revoked_at: Option<Timestamp>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Project {
    pub id: Uuid,
    pub workspace_id: Uuid,
    pub key: String,
    pub name: String,
    pub brief: String,
    pub status: ProjectStatus,
    pub metadata: Value,
    /// Seconds. Falls back to the workspace default when unset.
    pub claim_ttl: Option<i64>,
    pub require_review: bool,
    /// Agents allowed to approve review work here (`in_review` → `approved` or `done`), on top of
    /// any human. Only humans can change this list.
    #[serde(default)]
    pub reviewers: Vec<Uuid>,
    pub version: i64,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    pub deleted_at: Option<Timestamp>,
}

impl Project {
    /// Where the factory builds this project's work, from its metadata.
    pub fn repo(&self) -> Option<ProjectRepo> {
        ProjectRepo::of(&self.metadata)
    }
}

/// The key in a project's metadata that says where the factory builds it ([`ProjectRepo`]). Only a person may set,
/// change or clear it: an agent pointing a project at another repo would choose where its own work runs.
pub const PROJECT_REPO_KEY: &str = "factory";

/// The agent the factory's control plane acts as, which a project names as a reviewer so the factory can approve its
/// work.
pub const FACTORY_AGENT: &str = "factory";

/// The key in a task's metadata that holds the factory's record of its runs.
pub const TASK_FACTORY_KEY: &str = "factory";

/// A person set the task aside (`POST /v1/tasks/{task}/set-aside`, `docs/factory/operating.md`): its grade was cleared
/// and it was reopened, so the factory leaves it until it is graded again. Kept as `set_aside` in the task's factory
/// record, where the factory reads it to stay quiet about the missing grade and, once the task is graded again, to
/// start it afresh and tell the worker why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetAside {
    /// The person's name.
    pub by: String,
    /// Unix seconds.
    pub at: i64,
    /// The newest question that was waiting on the task, if one was.
    #[serde(default)]
    pub question: Option<String>,
    /// What the person wrote, if anything.
    #[serde(default)]
    pub note: Option<String>,
}

/// The note a task gets when `by` sets it aside, with what they wrote, if anything, on its second line.
pub fn set_aside_note(by: &str, note: Option<&str>) -> String {
    let first = format!("Set aside by {by}: the factory leaves it until it is graded again.");
    match note.map(str::trim).filter(|n| !n.is_empty()) {
        Some(note) => format!("{first}\n{note}"),
        None => first,
    }
}

/// The repo a project's work is built in, and the path inside it, read from `metadata.factory`
/// (`{"repo": "owner/name", "path": "apps/ticklist"}`). The factory of that repo works the project's graded tasks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectRepo {
    /// `owner/name`.
    pub repo: String,
    /// The directory the project's changes stay inside, without leading or trailing slashes; `None` is the whole
    /// repo.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

impl ProjectRepo {
    /// The `factory` object in a project's metadata, or `None` when it is absent or doesn't name an `owner/name` repo.
    /// A path that is empty or `/` means the whole repo; one that climbs out (`..`) makes the whole value unreadable.
    pub fn of(metadata: &Value) -> Option<ProjectRepo> {
        let read: ProjectRepo = serde_json::from_value(metadata.get(PROJECT_REPO_KEY)?.clone()).ok()?;
        let repo = read.repo.trim();
        let (owner, name) = repo.split_once('/')?;
        if owner.is_empty() || name.is_empty() || name.contains('/') {
            return None;
        }
        let path = match read.path.as_deref().map(|p| p.trim().trim_matches('/')) {
            None | Some("") => None,
            Some(p) if p.split('/').any(|part| part.is_empty() || part == "." || part == "..") => return None,
            Some(p) => Some(p.to_string()),
        };
        Some(ProjectRepo { repo: repo.to_string(), path })
    }

    /// Whether this names `slug` (`owner/name`), which GitHub matches without regard to case.
    pub fn is(&self, slug: &str) -> bool {
        self.repo.eq_ignore_ascii_case(slug)
    }

    /// Whether `file`, a path from the repo's root, lies inside [`ProjectRepo::path`]. Everything does when it's
    /// unset.
    pub fn contains(&self, file: &str) -> bool {
        within(self.path.as_deref(), file)
    }
}

/// The key in a task's metadata that holds its part in a plan ([`TaskPlan`]).
pub const TASK_PLAN_KEY: &str = "plan";

/// A task's part in a plan a planner draws up with a person (`docs/app-platform.md`, "Planning an ask"), read from
/// `metadata.plan`. A spec task carries [`TaskPlan::spec`]; each subtask the planner made carries
/// [`TaskPlan::proposed`]. Nothing here gives a task a grade: a plan's tasks stay ungraded, so the factory leaves
/// them, until a person approves the plan, which is the person grading them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskPlan {
    /// This is a spec task: the ask a planner works, and the parent of the plan's tasks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spec: Option<Spec>,
    /// The planner made this task, and proposes this grade for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proposed: Option<ProposedGrade>,
}

/// Where a spec task's plan stands.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Spec {
    /// The model the person chose for this plan's planner when asking, as the factory's config names models
    /// (`opus`); the repo's planner profile decides when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// The planner's last turn said the plan is ready to approve.
    #[serde(default)]
    pub ready: bool,
    /// When a person approved the plan, in Unix seconds. The planner is finished with the task from then on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approved: Option<i64>,
    /// The ask as the person wrote it: the task's description before the planner's first spec replaced it. The
    /// factory keeps it here before that write, so every later turn is still told what was asked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ask: Option<String>,
}

/// The grade a planner proposes for a task it made, and why, for the person approving the plan to take or change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProposedGrade {
    pub grade: Grade,
    #[serde(default)]
    pub why: String,
}

impl TaskPlan {
    /// The `plan` object in a task's metadata, or `None` when it is absent or unreadable.
    pub fn of(metadata: &Value) -> Option<TaskPlan> {
        serde_json::from_value(metadata.get(TASK_PLAN_KEY)?.clone()).ok()
    }

    /// Whether a planner still has this task to work: a spec task whose plan no person has approved.
    pub fn awaits_planner(&self) -> bool {
        self.spec.as_ref().is_some_and(|spec| spec.approved.is_none())
    }
}

/// Whether `file` lies inside the directory `path` (`None` is the whole repo).
pub fn within(path: Option<&str>, file: &str) -> bool {
    match path {
        None => true,
        Some(dir) => file.strip_prefix(dir).is_some_and(|rest| rest.starts_with('/')),
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Task {
    pub id: Uuid,
    pub workspace_id: Uuid,
    pub project_id: Uuid,
    pub key: TaskKey,
    pub title: String,
    pub description: String,
    pub status: Status,
    pub priority: Priority,
    #[serde(default)]
    pub grade: Option<Grade>,
    /// Set on a cancelled task that duplicates another: the one to look at instead.
    #[serde(default)]
    pub duplicate_of: Option<Uuid>,
    /// The day the task is due (`YYYY-MM-DD`). Without `due_at`, it's due by the end of
    /// that day in `due_tz`.
    #[serde(default)]
    #[cfg_attr(feature = "openapi", schema(value_type = Option<String>, format = Date))]
    pub due_on: Option<Date>,
    /// An optional time on `due_on` it's due by, e.g. 5pm.
    pub due_at: Option<Timestamp>,
    /// The IANA zone the deadline was set in; it decides the day and when the day ends.
    pub due_tz: Option<String>,
    /// The day the task is planned to be worked (`YYYY-MM-DD`), separate from its due date.
    #[serde(default)]
    #[cfg_attr(feature = "openapi", schema(value_type = Option<String>, format = Date))]
    pub scheduled_on: Option<Date>,
    /// An optional time on `scheduled_on`, e.g. 1pm that day.
    #[serde(default)]
    pub scheduled_at: Option<Timestamp>,
    /// The IANA zone `scheduled_at` was planned in; it decides which day it falls on.
    #[serde(default)]
    pub scheduled_tz: Option<String>,
    pub parent_id: Option<Uuid>,
    pub metadata: Value,
    pub version: i64,
    pub source: Option<String>,
    pub external_id: Option<String>,
    pub created_by: Uuid,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    pub deleted_at: Option<Timestamp>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Claim {
    pub task_id: Uuid,
    pub workspace_id: Uuid,
    pub holder_id: Uuid,
    pub on_behalf_of: Uuid,
    pub claimed_at: Timestamp,
    /// `null` for a claim that never expires: people's claims, unless they asked for a TTL.
    pub expires_at: Option<Timestamp>,
}

impl Claim {
    pub fn is_live(&self, now: Timestamp) -> bool {
        self.expires_at.is_none_or(|e| e > now)
    }
}

/// A claim the caller holds, with enough of the task to act on it, as `GET /v1/claims` lists it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct HeldClaim {
    pub key: String,
    pub title: String,
    pub status: Status,
    pub claim: Claim,
}

/// What `POST /v1/tasks/{task}/claim` returns.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ClaimResult {
    pub task: Task,
    pub claim: Claim,
    /// The last handoff left on this task, so the next worker picks up where it stopped.
    pub handoff: Option<Comment>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Comment {
    pub id: Uuid,
    pub workspace_id: Uuid,
    pub task_id: Uuid,
    pub author_id: Uuid,
    pub on_behalf_of: Uuid,
    pub kind: CommentKind,
    pub addressed_to: Option<Uuid>,
    pub body: String,
    /// Set on `review` comments only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verdict: Option<Verdict>,
    /// The model behind an agent's review, when it says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    pub resolved_at: Option<Timestamp>,
    pub created_at: Timestamp,
    pub deleted_at: Option<Timestamp>,
}

/// The `request_changes` review comment a task is waiting on a rework for, if it is: the task is `in_review`, its
/// newest `review` comment with a verdict (newest by id, which is a UUIDv7 and so follows creation order) asks for
/// changes, and no `handoff` comment has a larger id. Computed from stored columns only, never from text. `in_review`
/// then means the work is in the review loop, and this says whose move it is.
pub fn changes_requested<'a>(status: Status, comments: impl IntoIterator<Item = &'a Comment>) -> Option<Uuid> {
    if status != Status::InReview {
        return None;
    }
    let comments: Vec<&Comment> = comments.into_iter().filter(|c| c.deleted_at.is_none()).collect();
    let live = || comments.iter().copied();
    let review = live().filter(|c| c.kind == CommentKind::Review && c.verdict.is_some()).max_by_key(|c| c.id)?;
    let answered = live().any(|c| c.kind == CommentKind::Handoff && c.id > review.id);
    (review.verdict == Some(Verdict::RequestChanges) && !answered).then_some(review.id)
}

/// A task with its claim, comments and links, as `GET /v1/tasks/{key}` returns it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct TaskDetail {
    pub task: Task,
    pub claim: Option<Claim>,
    /// Keys of unfinished tasks blocking this one.
    pub blocked_by: Vec<TaskKey>,
    /// The id of the `request_changes` review comment that makes this an `in_review` task with changes requested,
    /// computed like `blocked_by` and never stored (see [`changes_requested`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changes_requested: Option<Uuid>,
    /// Keys of tasks this one blocks.
    pub blocks: Vec<TaskKey>,
    pub comments: Vec<Comment>,
    /// Key of the task this one was cancelled as a duplicate of.
    pub duplicate_of: Option<TaskKey>,
    /// Keys of tasks cancelled as duplicates of this one.
    pub duplicates: Vec<TaskKey>,
    /// The task's live pictures, metadata only, oldest first.
    #[serde(default)]
    pub attachments: Vec<Attachment>,
}

/// A search result, as `GET /v1/search` returns it: the task and where the query matched it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SearchHit {
    #[serde(flatten)]
    pub task: Task,
    #[serde(rename = "match")]
    pub matched: SearchMatch,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SearchMatch {
    /// The first of title, description or a comment that matched.
    pub field: MatchField,
    /// A short excerpt around the match, `…` where text was cut.
    pub snippet: String,
    /// The newest matching comment, when `field` is `comment`.
    pub comment_id: Option<Uuid>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum MatchField {
    Title,
    Description,
    Comment,
}

impl MatchField {
    pub fn as_str(self) -> &'static str {
        match self {
            MatchField::Title => "title",
            MatchField::Description => "description",
            MatchField::Comment => "comment",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Dependency {
    pub workspace_id: Uuid,
    pub blocker_id: Uuid,
    pub blocked_id: Uuid,
    pub created_at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Event {
    pub id: i64,
    pub workspace_id: Uuid,
    pub batch_id: Uuid,
    pub actor_id: Uuid,
    pub on_behalf_of: Uuid,
    pub task_id: Option<Uuid>,
    /// Convenience for display; not stored on the event.
    #[serde(default)]
    pub task_key: Option<String>,
    pub entity: Entity,
    pub entity_id: String,
    pub kind: String,
    pub before: Option<Value>,
    pub after: Option<Value>,
    pub undoes: Option<i64>,
    pub at: Timestamp,
}

string_enum!(Entity "entity" {
    Project => "project",
    Task => "task",
    Claim => "claim",
    Comment => "comment",
    Dependency => "dependency",
    Agent => "agent",
    Attachment => "attachment",
    Notification => "notification",
});

/// The task `POST /v1/tasks` returns, with a warning when open tasks have a close title.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct CreatedTask {
    #[serde(flatten)]
    pub task: Task,
    /// Keys of open tasks with a close title; absent when there are none. A warning, not an error.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(nullable = false))]
    pub possible_duplicates: Option<Vec<String>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "kind", content = "id", rename_all = "snake_case")]
pub enum Principal {
    User(Uuid),
    Agent(Uuid),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Token {
    pub id: Uuid,
    pub workspace_id: Uuid,
    pub principal: Principal,
    pub name: String,
    pub created_at: Timestamp,
    pub revoked_at: Option<Timestamp>,
    /// Projects the token is limited to. `None` means every project.
    pub projects: Option<Vec<Uuid>>,
    /// `None` means unlimited.
    pub rate_limit_per_minute: Option<i64>,
    /// When it stops working. `None` means never.
    pub expires_at: Option<Timestamp>,
    /// The apps whose data it reaches, by id. `None`: a person's token not limited to projects reaches every app;
    /// any other token reaches none.
    #[serde(default)]
    pub apps: Option<Vec<String>>,
}

/// `GET /v1/me`: the caller.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Me {
    pub workspace_id: Uuid,
    pub user: User,
    /// Set when the token belongs to an agent, even if the agent can't be looked up.
    pub agent_id: Option<Uuid>,
    /// The agent itself, when `agent_id` resolves.
    pub agent: Option<Agent>,
}

/// `POST /v1/agents`. The secret is shown only here.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct CreatedAgent {
    pub agent: Agent,
    pub token: Token,
    pub secret: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct UndoReport {
    pub batch_id: Uuid,
    pub reverted: Vec<Reverted>,
    pub skipped: Vec<Skipped>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Reverted {
    pub entity: Entity,
    pub entity_id: String,
    /// The event that recorded the revert, if anything actually changed.
    pub event_id: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Skipped {
    pub entity: Entity,
    pub entity_id: String,
    pub task_id: Option<Uuid>,
    /// A later event by someone else that would be overwritten, if that is why it was skipped.
    pub later_event: Option<i64>,
    /// Why it was skipped.
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Webhook {
    pub id: Uuid,
    pub workspace_id: Uuid,
    pub owner_user_id: Uuid,
    pub url: String,
    /// Event kind prefixes to send, e.g. `task.` or `comment.created`. Empty means every event.
    pub event_kinds: Vec<String>,
    /// The last event id delivered (or skipped as not matching).
    pub cursor: i64,
    pub failure_count: i64,
    pub next_attempt_at: Option<Timestamp>,
    pub created_at: Timestamp,
    /// Set after too many consecutive failures, or by hand. Disabled webhooks get nothing.
    pub disabled_at: Option<Timestamp>,
}

impl Webhook {
    pub fn wants(&self, kind: &str) -> bool {
        self.event_kinds.is_empty() || self.event_kinds.iter().any(|k| kind.starts_with(k.as_str()))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct WebhookDelivery {
    pub id: i64,
    pub webhook_id: Uuid,
    pub event_id: Option<i64>,
    /// The receiver's HTTP status, if it answered.
    pub status_code: Option<i64>,
    /// Set when the attempt failed.
    pub error: Option<String>,
    pub at: Timestamp,
}

/// `POST /v1/webhooks`. The signing secret is shown only here.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct CreatedWebhook {
    pub webhook: Webhook,
    pub secret: String,
}

/// `POST /v1/tokens`. The secret is shown only here.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct CreatedToken {
    pub token: Token,
    pub secret: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_work_up_for_review_or_approved_can_be_stacked_on() {
        use Status::*;
        for (status, stackable) in [
            (Open, false),
            (InProgress, false),
            (NeedsInput, false),
            (InReview, true),
            (Approved, true),
            (Done, false),
            (Cancelled, false),
        ] {
            assert_eq!(status.can_stack_on(), stackable, "{status}");
        }
    }

    #[test]
    fn a_tasks_plan_is_read_from_its_metadata() {
        let spec = TaskPlan::of(&serde_json::json!({"plan": {"spec": {"model": "opus"}}})).unwrap();
        assert_eq!(spec.spec.as_ref().and_then(|s| s.model.as_deref()), Some("opus"));
        assert!(spec.awaits_planner());
        let approved = TaskPlan::of(&serde_json::json!({"plan": {"spec": {"ready": true, "approved": 5}}})).unwrap();
        assert!(!approved.awaits_planner());
        let made = TaskPlan::of(&serde_json::json!({"plan": {"proposed": {"grade": 2, "why": "one app"}}})).unwrap();
        assert_eq!(made.proposed.map(|p| p.why), Some("one app".into()));
        assert!(!TaskPlan::default().awaits_planner());
        assert_eq!(TaskPlan::of(&serde_json::json!({"factory": {}})), None);
        assert_eq!(TaskPlan::of(&serde_json::json!({"plan": {"proposed": {"grade": 9}}})), None);
    }

    #[test]
    fn a_project_repo_reads_tolerantly() {
        let of = |v: Value| ProjectRepo::of(&serde_json::json!({ "factory": v }));
        let ticklist = ProjectRepo { repo: "o/apps".into(), path: Some("apps/ticklist".into()) };
        assert_eq!(of(serde_json::json!({"repo": "o/apps", "path": "/apps/ticklist/"})), Some(ticklist.clone()));
        assert_eq!(of(serde_json::json!({"repo": "o/apps"})).unwrap().path, None);
        assert_eq!(of(serde_json::json!({"repo": "o/apps", "path": ""})).unwrap().path, None);
        for bad in [
            serde_json::json!("o/apps"),
            serde_json::json!({"repo": "apps"}),
            serde_json::json!({"repo": "o/a/b"}),
            serde_json::json!({"repo": "/apps"}),
            serde_json::json!({"repo": 3}),
            serde_json::json!({"repo": "o/apps", "path": "apps/../shell"}),
        ] {
            assert_eq!(of(bad.clone()), None, "{bad}");
        }
        assert_eq!(ProjectRepo::of(&serde_json::json!({})), None);
        assert_eq!(ProjectRepo::of(&Value::Null), None);
        assert!(ticklist.is("O/Apps"));
        assert!(ticklist.contains("apps/ticklist/src/lib.rs"));
        assert!(!ticklist.contains("apps/ticklist2/src/lib.rs"));
        assert!(!ticklist.contains("apps/ticklist"));
        assert!(!ticklist.contains("Cargo.lock"));
    }

    #[test]
    fn statuses_round_trip_through_their_api_names() {
        for status in Status::ALL {
            assert_eq!(status.as_str().parse::<Status>().unwrap(), status);
            assert_eq!(serde_json::to_value(status).unwrap(), status.as_str());
        }
        assert_eq!(
            "shipped".parse::<Status>().unwrap_err().to_string(),
            "unknown status: shipped (expected one of: open, in_progress, needs_input, in_review, approved, done, cancelled)"
        );
    }

    #[test]
    fn parse_errors_name_the_type_and_list_the_values() {
        assert_eq!(
            "bogus".parse::<CommentKind>().unwrap_err().to_string(),
            "unknown comment kind: bogus (expected one of: handoff, progress, question, decision, note, review)"
        );
        assert_eq!(
            "x".parse::<ProjectStatus>().unwrap_err().to_string(),
            "unknown project status: x (expected one of: active, archived)"
        );
    }

    #[test]
    fn status_all_is_in_lifecycle_order() {
        assert_eq!(
            Status::ALL.map(Status::as_str),
            ["open", "in_progress", "needs_input", "in_review", "approved", "done", "cancelled"]
        );
    }

    #[test]
    fn closed_tasks_can_only_reopen() {
        for to in Status::ALL {
            assert_eq!(Status::Done.can_transition_to(to), matches!(to, Status::Open | Status::Done));
        }
        assert!(!Status::NeedsInput.can_transition_to(Status::Done));
    }

    #[test]
    fn a_task_keys_project_is_before_its_last_dash() {
        assert_eq!(TaskKey("TRAIL-42".into()).project(), "TRAIL");
        assert_eq!(TaskKey("MY-APP-7".into()).project(), "MY-APP");
        assert_eq!(TaskKey("nodash".into()).project(), "nodash");
        assert_eq!(serde_json::to_value(TaskKey("TRAIL-1".into())).unwrap(), "TRAIL-1");
    }

    #[test]
    fn a_task_key_round_trips_as_a_string_and_pads_like_one() {
        let key: TaskKey = serde_json::from_value("TRAIL-1".into()).unwrap();
        assert_eq!(key, "TRAIL-1");
        assert_eq!(format!("{key:<8}|"), "TRAIL-1 |");
    }

    #[test]
    fn grades_and_priorities_are_1_to_4_and_serialize_as_numbers() {
        assert_eq!(Grade::ALL.map(Grade::get), [1, 2, 3, 4]);
        assert_eq!(serde_json::to_value(Grade::new(3).unwrap()).unwrap(), 3);
        assert_eq!(serde_json::from_value::<Priority>(serde_json::json!(2)).unwrap(), Priority::new(2).unwrap());
        for bad in [0, 5, -1, 300] {
            assert!(serde_json::from_value::<Grade>(serde_json::json!(bad)).is_err(), "{bad}");
        }
        assert_eq!(" 4 ".parse::<Grade>().unwrap(), Grade::ALL[3]);
        assert_eq!("9".parse::<Priority>().unwrap_err().to_string(), "priority must be 1 (urgent) to 4 (low)");
        assert_eq!(Priority::default().get(), 3);
        assert!(Grade::ALL[0] < Grade::ALL[1]);
    }
}
