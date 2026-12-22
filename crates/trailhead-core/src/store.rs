use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use jiff::Timestamp;
use libsql::{Connection, Database, TransactionBehavior};
use serde::Serialize;
use serde_json::Value;
use tokio::sync::Mutex;
use uuid::Uuid;

use crate::apps::AppFiles;
use crate::db::{self, fmt_ts, opt_uuid_value};
use crate::error::Result;
use trailhead_model::Entity;

pub type Clock = Arc<dyn Fn() -> Timestamp + Send + Sync>;

/// Who is acting, for whom, and which batch their writes belong to.
#[derive(Debug, Clone)]
pub struct Ctx {
    pub workspace_id: Uuid,
    pub user_id: Uuid,
    pub agent_id: Option<Uuid>,
    /// Every write made with this context shares one batch, so it can be undone together.
    pub batch_id: Uuid,
    /// Projects this context may see and change, from its token. `None` means all.
    pub projects: Option<Vec<Uuid>>,
    /// The authenticating token's requests per minute, so tokens it issues to
    /// sub-agents can't exceed it. `None` means unlimited.
    pub rate_limit: Option<i64>,
    /// When the authenticating token expires, so tokens it issues can't outlive it.
    pub expires_at: Option<Timestamp>,
    /// Apps whose data this context may reach, by id. `None` means every app: a person's. An agent's reaches only
    /// what its token names.
    pub apps: Option<Vec<String>>,
}

impl Ctx {
    pub fn user(workspace_id: Uuid, user_id: Uuid) -> Self {
        Ctx {
            workspace_id,
            user_id,
            agent_id: None,
            batch_id: Uuid::now_v7(),
            projects: None,
            rate_limit: None,
            expires_at: None,
            apps: None,
        }
    }

    pub fn agent(workspace_id: Uuid, user_id: Uuid, agent_id: Uuid) -> Self {
        Ctx {
            workspace_id,
            user_id,
            agent_id: Some(agent_id),
            batch_id: Uuid::now_v7(),
            projects: None,
            rate_limit: None,
            expires_at: None,
            apps: Some(Vec::new()),
        }
    }

    /// Same actor, fresh batch.
    pub fn next_batch(&self) -> Self {
        Ctx { batch_id: Uuid::now_v7(), ..self.clone() }
    }

    pub fn actor_id(&self) -> Uuid {
        self.agent_id.unwrap_or(self.user_id)
    }

    pub fn is_human(&self) -> bool {
        self.agent_id.is_none()
    }

    /// Whether this is a person whose token reaches everything, which is what the server's own settings, connectors and
    /// builds, and the factory's status, ask for: none of them belongs to a project.
    pub fn is_whole_person(&self) -> bool {
        self.is_human() && !self.is_scoped()
    }

    /// Limits the context to these projects.
    pub fn scoped_to(self, projects: Vec<Uuid>) -> Self {
        Ctx { projects: Some(projects), ..self }
    }

    /// Limits the context to these apps' data.
    pub fn with_apps(self, apps: Vec<String>) -> Self {
        Ctx { apps: Some(apps), ..self }
    }

    pub fn reaches_app(&self, app: &str) -> bool {
        self.apps.as_ref().is_none_or(|a| a.iter().any(|x| x == app))
    }

    pub fn is_scoped(&self) -> bool {
        self.projects.is_some()
    }

    pub fn in_scope(&self, project_id: Uuid) -> bool {
        self.projects.as_ref().is_none_or(|p| p.contains(&project_id))
    }

    /// An SQL condition limiting `col` (a project id column) to the scope.
    /// Ids are UUIDs we formatted ourselves, so inlining them is safe.
    pub(crate) fn scope_sql(&self, col: &str) -> String {
        match &self.projects {
            None => "1".into(),
            Some(p) if p.is_empty() => "0".into(),
            Some(p) => format!("{col} IN ({})", p.iter().map(|id| format!("'{id}'")).collect::<Vec<_>>().join(", ")),
        }
    }
}

pub struct Store {
    db: Database,
    writer: Mutex<Connection>,
    /// Idle read connections. A connection must never be shared by concurrent
    /// reads, or one read's snapshot leaks into another.
    readers: std::sync::Mutex<Vec<Connection>>,
    /// `:memory:` databases exist per connection, so everything uses the writer.
    in_memory: Option<Connection>,
    clock: Clock,
    /// Bumped after every committed write. Only a wake-up hint for event
    /// streams; the events table stays the source of truth.
    changes: tokio::sync::watch::Sender<u64>,
    /// Each app's own data file.
    pub(crate) apps: AppFiles,
}

/// How long [`Store::ping`] waits on a lock another process holds.
const PING_BUSY: Duration = Duration::from_millis(300);

pub(crate) struct ReadConn<'a> {
    conn: Option<Connection>,
    pool: Option<&'a std::sync::Mutex<Vec<Connection>>>,
}

impl<'a> ReadConn<'a> {
    /// A connection that goes back to `pool` when dropped.
    pub(crate) fn pooled(conn: Connection, pool: &'a std::sync::Mutex<Vec<Connection>>) -> Self {
        ReadConn { conn: Some(conn), pool: Some(pool) }
    }
}

impl std::ops::Deref for ReadConn<'_> {
    type Target = Connection;
    fn deref(&self) -> &Connection {
        self.conn.as_ref().expect("present until drop")
    }
}

impl Drop for ReadConn<'_> {
    fn drop(&mut self) {
        if let (Some(pool), Some(conn)) = (self.pool, self.conn.take()) {
            pool.lock().expect("reader pool poisoned").push(conn);
        }
    }
}

impl Store {
    /// Opens (or creates) a local SQLite file in WAL mode. `:memory:` works for tests. Apps' data files go in `apps/`
    /// beside it (see [`Store::with_app_dir`]).
    pub async fn open_local(path: impl AsRef<Path>) -> Result<Store> {
        let path = path.as_ref();
        let db = libsql::Builder::new_local(path).build().await?;
        let writer = db.connect()?;
        writer.busy_timeout(Duration::from_secs(5))?;
        writer.query("PRAGMA journal_mode = WAL", ()).await?;
        writer.execute("PRAGMA foreign_keys = ON", ()).await?;
        let in_memory = (path.as_os_str() == ":memory:").then(|| writer.clone());
        let app_dir = match &in_memory {
            Some(_) => None,
            None => Some(path.parent().unwrap_or(Path::new(".")).join("apps")),
        };
        Ok(Self::finish(db, writer, in_memory).await?.with_app_dir_opt(app_dir))
    }

    /// Opens a remote libSQL database such as Turso Cloud.
    pub async fn open_remote(url: String, auth_token: String) -> Result<Store> {
        let db = libsql::Builder::new_remote(url, auth_token).build().await?;
        let conn = db.connect()?;
        Self::finish(db, conn, None).await
    }

    async fn finish(db: Database, writer: Connection, in_memory: Option<Connection>) -> Result<Store> {
        db::migrate(&writer).await?;
        Ok(Store {
            db,
            writer: Mutex::new(writer),
            readers: Default::default(),
            in_memory,
            clock: Arc::new(Timestamp::now),
            changes: tokio::sync::watch::Sender::new(0),
            apps: AppFiles::new(None),
        })
    }

    /// Keeps apps' data files in `dir`, as `<app id>.db`. A store opened over `:memory:` or a remote database keeps
    /// none until given one.
    pub fn with_app_dir(self, dir: impl Into<std::path::PathBuf>) -> Self {
        self.with_app_dir_opt(Some(dir.into()))
    }

    fn with_app_dir_opt(mut self, dir: Option<std::path::PathBuf>) -> Self {
        self.apps = AppFiles::new(dir);
        self
    }

    pub(crate) fn reader(&self) -> Result<ReadConn<'_>> {
        if let Some(c) = &self.in_memory {
            return Ok(ReadConn { conn: Some(c.clone()), pool: None });
        }
        let idle = self.readers.lock().expect("reader pool poisoned").pop();
        let conn = match idle {
            Some(c) => c,
            None => {
                let c = self.db.connect()?;
                c.busy_timeout(Duration::from_secs(5))?;
                c
            }
        };
        Ok(ReadConn { conn: Some(conn), pool: Some(&self.readers) })
    }

    pub fn with_clock(mut self, clock: Clock) -> Self {
        self.clock = clock;
        self
    }

    /// Changes whenever a write commits in this process.
    pub fn changes(&self) -> tokio::sync::watch::Receiver<u64> {
        self.changes.subscribe()
    }

    pub(crate) fn now(&self) -> Timestamp {
        (self.clock)()
    }

    /// Runs `f` in one immediate transaction. Writes are serialized in-process so
    /// SQLite never has to arbitrate between our own connections.
    pub(crate) async fn write<T>(&self, ctx: &Ctx, f: impl AsyncFnOnce(&Tx) -> Result<T>) -> Result<T> {
        self.transact(ctx, true, f).await
    }

    /// Like [`Store::write`], but doesn't wake event streams. For bookkeeping
    /// that never emits events.
    pub(crate) async fn write_quiet<T>(&self, ctx: &Ctx, f: impl AsyncFnOnce(&Tx) -> Result<T>) -> Result<T> {
        self.transact(ctx, false, f).await
    }

    /// Takes the write lock and an immediate transaction and reads one row, so it fails or stalls when the store
    /// can't serve a claim. It queues behind real writes, so callers bound the wait with a timeout. Another
    /// process's lock is waited on for at most [`PING_BUSY`] rather than the usual five seconds: SQLite waits
    /// inline, where a timeout around this future can't interrupt it.
    pub async fn ping(&self) -> Result<()> {
        let conn = self.writer.lock().await;
        conn.busy_timeout(PING_BUSY)?;
        let out = match conn.transaction_with_behavior(TransactionBehavior::Immediate).await {
            Ok(tx) => {
                let read = tx.query("SELECT 1", ()).await;
                let read = match read {
                    Ok(mut rows) => rows.next().await.map(|_| ()),
                    Err(e) => Err(e),
                };
                tx.rollback().await.ok();
                read.map_err(Into::into)
            }
            Err(e) => Err(e.into()),
        };
        conn.busy_timeout(Duration::from_secs(5))?;
        out
    }

    /// One immediate transaction outside any workspace, for maintenance that
    /// emits no events.
    pub(crate) async fn maintain<T>(&self, f: impl AsyncFnOnce(&Connection) -> Result<T>) -> Result<T> {
        let conn = self.writer.lock().await;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate).await?;
        match f(&tx).await {
            Ok(v) => {
                tx.commit().await?;
                Ok(v)
            }
            Err(e) => {
                tx.rollback().await.ok();
                Err(e)
            }
        }
    }

    async fn transact<T>(&self, ctx: &Ctx, notify: bool, f: impl AsyncFnOnce(&Tx) -> Result<T>) -> Result<T> {
        let conn = self.writer.lock().await;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate).await?;
        let w = Tx { conn: (*tx).clone(), ctx: ctx.clone(), now: self.now() };
        match f(&w).await {
            Ok(v) => {
                tx.commit().await?;
                if notify {
                    self.changes.send_modify(|n| *n += 1);
                }
                Ok(v)
            }
            Err(e) => {
                tx.rollback().await.ok();
                Err(e)
            }
        }
    }
}

pub(crate) struct Tx {
    pub conn: Connection,
    pub ctx: Ctx,
    pub now: Timestamp,
}

pub(crate) struct EventIn<'a> {
    pub entity: Entity,
    pub entity_id: String,
    pub task_id: Option<Uuid>,
    pub kind: &'a str,
    pub before: Option<Value>,
    pub after: Option<Value>,
    pub undoes: Option<i64>,
    /// Overrides the context's actor, e.g. when expiring someone else's claim.
    pub actor: Option<(Uuid, Uuid)>,
}

impl Tx {
    pub fn ws(&self) -> String {
        self.ctx.workspace_id.to_string()
    }

    pub fn now_str(&self) -> String {
        fmt_ts(self.now)
    }

    pub async fn emit(&self, e: EventIn<'_>) -> Result<i64> {
        let (actor, behalf) = e.actor.unwrap_or((self.ctx.actor_id(), self.ctx.user_id));
        let mut rows = self
            .conn
            .query(
                "INSERT INTO events (workspace_id, batch_id, actor_id, on_behalf_of, task_id, entity, entity_id, kind, before, after, undoes, at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12) RETURNING id",
                libsql::params![
                    self.ws(),
                    self.ctx.batch_id.to_string(),
                    actor.to_string(),
                    behalf.to_string(),
                    opt_uuid_value(e.task_id),
                    e.entity.as_str(),
                    e.entity_id,
                    e.kind,
                    e.before.map(|v| v.to_string()),
                    e.after.map(|v| v.to_string()),
                    e.undoes,
                    self.now_str(),
                ],
            )
            .await?;
        let row = rows.next().await?.expect("RETURNING yields a row");
        Ok(row.get(0)?)
    }

    pub async fn emit_change<T: Serialize>(
        &self,
        entity: Entity,
        entity_id: String,
        task_id: Option<Uuid>,
        kind: &str,
        before: Option<&T>,
        after: Option<&T>,
    ) -> Result<i64> {
        self.emit(EventIn {
            entity,
            entity_id,
            task_id,
            kind,
            before: before.map(serde_json::to_value).transpose()?,
            after: after.map(serde_json::to_value).transpose()?,
            undoes: None,
            actor: None,
        })
        .await
    }
}
