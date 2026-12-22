use jiff::{SignedDuration, Timestamp};
use libsql::Row;
use uuid::Uuid;

use crate::db::{collect, fmt_ts, get_enum, get_opt_json, get_opt_uuid, get_ts, get_uuid};
use crate::error::Result;
use crate::projects::find_project;
use crate::store::{Ctx, Store};
use crate::tasks::find_task;
use trailhead_model::{Event, TaskKey};

/// Undo and revert reach back this far. Older events move to `events_archive`.
pub const UNDO_WINDOW: SignedDuration = SignedDuration::from_hours(90 * 24);

/// Events moved per transaction by [`Store::archive_events`].
const ARCHIVE_BATCH: i64 = 500;
/// Transactions per [`Store::archive_events`] call, so one call's work stays bounded.
const ARCHIVE_MAX_BATCHES: usize = 20;

const RAW_COLS: &str =
    "id, workspace_id, batch_id, actor_id, on_behalf_of, task_id, entity, entity_id, kind, before, after, undoes, at";

pub(crate) const EVENT_COLS: &str =
    "id, workspace_id, batch_id, actor_id, on_behalf_of, task_id, entity, entity_id, kind, before, after, undoes, at,
     (SELECT key FROM tasks WHERE tasks.id = events.task_id)";

pub(crate) fn event_from_row(row: &Row) -> Result<Event> {
    Ok(Event {
        id: row.get(0)?,
        workspace_id: get_uuid(row, 1)?,
        batch_id: get_uuid(row, 2)?,
        actor_id: get_uuid(row, 3)?,
        on_behalf_of: get_uuid(row, 4)?,
        task_id: get_opt_uuid(row, 5)?,
        entity: get_enum(row, 6)?,
        entity_id: row.get(7)?,
        kind: row.get(8)?,
        before: get_opt_json(row, 9)?,
        after: get_opt_json(row, 10)?,
        undoes: row.get(11)?,
        at: get_ts(row, 12)?,
        task_key: row.get(13)?,
    })
}

/// Events a scoped context may see: those on its projects' tasks, and on the
/// projects themselves.
pub(crate) fn scope_sql(ctx: &Ctx) -> String {
    if !ctx.is_scoped() {
        return "1".into();
    }
    format!(
        "(task_id IN (SELECT id FROM tasks WHERE {}) OR (entity = 'project' AND {}))",
        ctx.scope_sql("project_id"),
        ctx.scope_sql("entity_id")
    )
}

/// SQL for [`EventFilter::changes_only`]. A lapsed lease writes `claim.expired` and, right after it, the task leaving
/// in progress, both as the holder.
fn changes_sql() -> String {
    format!(
        "{} AND entity != 'agent' AND kind != 'claim.expired'
         AND NOT (kind = 'task.updated' AND json_extract(before, '$.status') = 'in_progress' AND EXISTS (
             SELECT 1 FROM events lapse WHERE lapse.id = events.id - 1 AND lapse.kind = 'claim.expired'
             AND lapse.task_id = events.task_id AND lapse.batch_id = events.batch_id))",
        crate::reminders::NOT_NOTIFICATION_SQL
    )
}

#[derive(Debug, Clone, Default)]
pub struct EventFilter {
    /// Cursor: only events with a greater id. This is how SSE and webhook
    /// delivery resume after a restart.
    pub after_id: Option<i64>,
    /// Only events with a smaller id, to page back through history with `newest_first`.
    pub before_id: Option<i64>,
    pub task: Option<TaskKey>,
    /// Events on this project's tasks and on the project itself.
    pub project: Option<String>,
    pub actor_id: Option<Uuid>,
    pub batch_id: Option<Uuid>,
    pub since: Option<Timestamp>,
    pub limit: Option<i64>,
    pub newest_first: bool,
    /// Also read `events_archive`. Ids are kept on archiving, so order is unchanged.
    pub include_archived: bool,
    /// Only what the actor changed: not notifications such as `task.due_soon`, not `agent.created`, which undo can't
    /// revert, and not a lease running out, which is recorded as the holder's.
    pub changes_only: bool,
    /// Kind prefixes, e.g. `claim.` or `comment.created`; empty means every kind.
    pub kinds: Vec<String>,
}

impl Store {
    /// The id of the newest event, so a stream can start from "now".
    pub async fn latest_event_id(&self, ctx: &Ctx) -> Result<i64> {
        let conn = self.reader()?;
        let mut rows = conn
            .query("SELECT coalesce(max(id), 0) FROM events WHERE workspace_id = ?1", [ctx.workspace_id.to_string()])
            .await?;
        Ok(rows.next().await?.map(|r| r.get(0)).transpose()?.unwrap_or(0))
    }

    /// Events in id order, oldest first unless `newest_first`.
    pub async fn list_events(&self, ctx: &Ctx, filter: EventFilter) -> Result<Vec<Event>> {
        let conn = self.reader()?;
        let task_id = match &filter.task {
            Some(t) => Some(find_task(&conn, ctx, t, true).await?.id.to_string()),
            None => None,
        };
        let project_id = match &filter.project {
            Some(p) => Some(find_project(&conn, ctx, p).await?.id.to_string()),
            None => None,
        };
        // Only the filters that are set, so SQLite seeks to the cursor: `?2 IS NULL OR id > ?2` made it read the whole
        // log for every stream on every commit (TRAIL-1759).
        let from = if filter.include_archived {
            "(SELECT * FROM events UNION ALL SELECT * FROM events_archive) AS events"
        } else {
            "events"
        };
        let mut sql = format!("SELECT {EVENT_COLS} FROM {from} WHERE workspace_id = ?1 AND {}", scope_sql(ctx));
        if filter.changes_only {
            sql.push_str(&format!(" AND {}", changes_sql()));
        }
        let mut params: Vec<libsql::Value> = vec![ctx.workspace_id.to_string().into()];
        let mut push = |clause: &str, v: libsql::Value| {
            params.push(v);
            sql.push_str(&clause.replace('?', &format!("?{}", params.len())));
        };
        if let Some(id) = filter.after_id {
            push(" AND id > ?", id.into());
        }
        if let Some(id) = filter.before_id {
            push(" AND id < ?", id.into());
        }
        if let Some(id) = task_id {
            push(" AND task_id = ?", id.into());
        }
        if let Some(id) = project_id {
            push(
                " AND (task_id IN (SELECT id FROM tasks WHERE project_id = ?) OR (entity = 'project' AND entity_id = ?))",
                id.into(),
            );
        }
        if let Some(id) = filter.actor_id {
            push(" AND actor_id = ?", id.to_string().into());
        }
        if let Some(id) = filter.batch_id {
            push(" AND batch_id = ?", id.to_string().into());
        }
        if let Some(at) = filter.since {
            push(" AND at >= ?", fmt_ts(at).into());
        }
        if !filter.kinds.is_empty() {
            push(
                " AND EXISTS (SELECT 1 FROM json_each(?) k WHERE substr(events.kind, 1, length(k.value)) = k.value)",
                serde_json::to_string(&filter.kinds)?.into(),
            );
        }
        push(
            if filter.newest_first { " ORDER BY id DESC LIMIT ?" } else { " ORDER BY id LIMIT ?" },
            filter.limit.unwrap_or(100).into(),
        );
        let rows = conn.query(&sql, params).await?;
        collect(rows, event_from_row).await
    }

    /// Moves events older than [`UNDO_WINDOW`] to `events_archive`, in every
    /// workspace, keeping their ids. Only a prefix of the log by id moves, so an
    /// event still in `events` never has a later event in the archive, which keeps
    /// undo's conflict check reading `events` alone. Each batch is its own
    /// transaction and a call does a bounded amount of work; it returns how many
    /// events moved, so call again while that equals the bound.
    pub async fn archive_events(&self) -> Result<usize> {
        let mut moved = 0;
        for _ in 0..ARCHIVE_MAX_BATCHES {
            let cutoff = fmt_ts(self.now() - UNDO_WINDOW);
            let n = self
                .maintain(async |conn| {
                    let mut rows = conn
                        .query("SELECT id, at FROM events ORDER BY id LIMIT ?1", libsql::params![ARCHIVE_BATCH])
                        .await?;
                    let mut last = None;
                    while let Some(row) = rows.next().await? {
                        let at: String = row.get(1)?;
                        if at >= cutoff {
                            break;
                        }
                        last = Some(row.get::<i64>(0)?);
                    }
                    drop(rows);
                    let Some(last) = last else { return Ok(0) };
                    let n = conn
                        .execute(
                            &format!(
                                "INSERT INTO events_archive ({RAW_COLS}) SELECT {RAW_COLS} FROM events WHERE id <= ?1"
                            ),
                            [last],
                        )
                        .await?;
                    conn.execute("DELETE FROM events WHERE id <= ?1", [last]).await?;
                    Ok(n as usize)
                })
                .await?;
            moved += n;
            if n < ARCHIVE_BATCH as usize {
                break;
            }
        }
        Ok(moved)
    }
}
