use jiff::SignedDuration;
use libsql::Row;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::db::{collect, first, fmt_ts, get_opt_json, get_opt_ts, get_ts, get_uuid};
use crate::error::{Error, Result};
use crate::identity::{is_descendant, lineage_revoked};
use crate::projects::load_project;
use crate::store::{Ctx, Store, Tx};
use trailhead_model::{Principal, Token};

const TOKEN_PREFIX: &str = "th_";

/// Changes to an existing token's limits. `None` leaves a field alone; `Some(None)`
/// lifts the limit (every project, or no rate limit).
#[derive(Debug, Clone, Default)]
pub struct TokenPatch {
    /// Project keys or ids; empty means every project, like `Some(None)`.
    pub projects: Option<Option<Vec<String>>>,
    pub rate_limit_per_minute: Option<Option<i64>>,
    /// App ids; `Some(None)` or empty is the default for the token's principal (see [`TokenOptions::apps`]).
    pub apps: Option<Option<Vec<String>>>,
}

/// Optional limits on a new token.
#[derive(Debug, Clone, Default)]
pub struct TokenOptions {
    /// Project keys or ids. `None` or empty means every project.
    pub projects: Option<Vec<String>>,
    pub rate_limit_per_minute: Option<i64>,
    /// How long until it stops working. `None` means never, unless the caller's own token expires.
    pub expires_in: Option<SignedDuration>,
    /// App ids whose data it reaches. `None` or empty: a person's own token reaches what the caller does (every app,
    /// for a person), an agent's none.
    pub apps: Option<Vec<String>>,
}

fn token_from_row(row: &Row) -> Result<Token> {
    let kind: String = row.get(2)?;
    let pid = get_uuid(row, 3)?;
    Ok(Token {
        id: get_uuid(row, 0)?,
        workspace_id: get_uuid(row, 1)?,
        principal: if kind == "agent" { Principal::Agent(pid) } else { Principal::User(pid) },
        name: row.get(4)?,
        created_at: get_ts(row, 5)?,
        revoked_at: get_opt_ts(row, 6)?,
        projects: get_opt_json(row, 7)?.map(serde_json::from_value).transpose()?,
        rate_limit_per_minute: row.get(8)?,
        expires_at: get_opt_ts(row, 9)?,
        apps: get_opt_json(row, 10)?.map(serde_json::from_value).transpose()?,
    })
}

const TOKEN_COLS: &str = "id, workspace_id, principal_kind, principal_id, name, created_at, revoked_at, projects, \
     rate_limit_per_minute, expires_at, apps";

fn hash(secret: &str) -> String {
    hex::encode(Sha256::digest(secret.as_bytes()))
}

/// Resolves project keys or ids to the JSON stored in `tokens.projects`; `None`
/// or empty means every project. Never wider than the caller's own scope.
async fn project_scope(tx: &Tx, ctx: &Ctx, refs: Option<&[String]>) -> Result<Option<String>> {
    let Some(refs) = refs.filter(|r| !r.is_empty()) else { return Ok(None) };
    let mut ids = Vec::new();
    for r in refs {
        ids.push(load_project(&tx.conn, ctx.workspace_id, r, false).await?.id);
    }
    ids.sort();
    ids.dedup();
    if let Some(scope) = &ctx.projects
        && !ids.iter().all(|i| scope.contains(i))
    {
        return Err(Error::Forbidden("a token can't reach projects you can't".into()));
    }
    Ok(Some(serde_json::to_string(&ids)?))
}

/// Checks a token's rate limit; `None` is the caller's own, if there is one. Never above it.
fn rate_limit(ctx: &Ctx, wanted: Option<i64>) -> Result<Option<i64>> {
    match (wanted, ctx.rate_limit) {
        (Some(n), _) if n < 1 => Err(Error::Invalid("rate limit must be at least 1 request per minute".into())),
        (Some(n), Some(cap)) if n > cap => {
            Err(Error::Forbidden(format!("rate limit can't exceed your own ({cap}/min)")))
        }
        (wanted, cap) => Ok(wanted.or(cap)),
    }
}

/// Checks app ids for `tokens.apps`; `None` or empty stores `NULL`. Never wider than the caller's own reach.
fn app_scope(ctx: &Ctx, apps: Option<&[String]>) -> Result<Option<String>> {
    let Some(apps) = apps.filter(|a| !a.is_empty()) else { return Ok(None) };
    let mut ids = apps.iter().map(|a| a.trim().to_string()).collect::<Vec<_>>();
    for id in &ids {
        trailhead_model::app_data::check_app_id(id)?;
    }
    ids.sort();
    ids.dedup();
    if let Some(app) = ids.iter().find(|a| !ctx.reaches_app(a)) {
        return Err(Error::Forbidden(format!("a token can't reach app {app}, which you can't")));
    }
    Ok(Some(serde_json::to_string(&ids)?))
}

/// What a token's context reaches of app data: what it names, else every app for a person's token not limited to
/// projects, else none.
fn token_apps(token: &Token) -> Option<Vec<String>> {
    match (&token.apps, token.principal, &token.projects) {
        (Some(apps), ..) => Some(apps.clone()),
        (None, Principal::User(_), None) => None,
        _ => Some(Vec::new()),
    }
}

/// Checks and stores a token for [`Store::create_token_with`], returning it with its secret.
pub(crate) async fn issue_token(
    tx: &Tx,
    principal: Principal,
    name: &str,
    mut opts: TokenOptions,
) -> Result<(Token, String)> {
    let ctx = &tx.ctx;
    if ctx.is_human() && ctx.is_scoped() {
        return Err(Error::Forbidden("a token scoped to projects can't issue tokens".into()));
    }
    // A token never gets more than the caller has: an agent's sub-agent
    // inherits its rate limit and projects unless it asks for less.
    opts.rate_limit_per_minute = rate_limit(ctx, opts.rate_limit_per_minute)?;
    if opts.expires_in.is_some_and(|d| !d.is_positive()) {
        return Err(Error::Invalid("a token must expire in the future".into()));
    }
    let too_far = |_| Error::Invalid("a token can't expire that far ahead".into());
    let mut expires_at = opts.expires_in.map(|d| tx.now.checked_add(d)).transpose().map_err(too_far)?;
    if let Some(cap) = ctx.expires_at {
        match expires_at {
            Some(e) if e > cap => return Err(Error::Forbidden("a token can't outlive your own".into())),
            None => expires_at = Some(cap),
            _ => {}
        }
    }
    if let Some(scope) = &ctx.projects
        && opts.projects.as_ref().is_none_or(|p| p.is_empty())
    {
        opts.projects = Some(scope.iter().map(Uuid::to_string).collect());
    }
    if let (Some(mine), Principal::User(_)) = (&ctx.apps, principal)
        && opts.apps.as_ref().is_none_or(|a| a.is_empty())
    {
        opts.apps = Some(mine.clone());
    }
    let apps = app_scope(ctx, opts.apps.as_deref())?;
    let (kind, pid) = token_principal(tx, principal).await?;
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| Error::Corrupt(format!("no randomness: {e}")))?;
    let secret = format!("{TOKEN_PREFIX}{}", hex::encode(bytes));
    let projects = project_scope(tx, ctx, opts.projects.as_deref()).await?;
    let mut rows = tx
        .conn
        .query(
            &format!(
                "INSERT INTO tokens (id, workspace_id, principal_kind, principal_id, name, secret_hash, created_at,
                 projects, rate_limit_per_minute, expires_at, apps)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11) RETURNING {TOKEN_COLS}"
            ),
            libsql::params![
                Uuid::now_v7().to_string(),
                tx.ws(),
                kind,
                pid.to_string(),
                name,
                hash(&secret),
                tx.now_str(),
                projects,
                opts.rate_limit_per_minute,
                expires_at.map(fmt_ts),
                apps
            ],
        )
        .await?;
    let token = token_from_row(&rows.next().await?.expect("RETURNING yields a row"))?;
    Ok((token, secret))
}

/// Who a new token may be for: the caller, if a person, or one of their agents (for an agent, one under it).
async fn token_principal(tx: &Tx, principal: Principal) -> Result<(&'static str, Uuid)> {
    let ctx = &tx.ctx;
    match principal {
        Principal::User(id) if id == ctx.user_id && ctx.is_human() => Ok(("user", id)),
        Principal::User(_) => Err(Error::Forbidden("you can only issue tokens for yourself".into())),
        Principal::Agent(id) => {
            let mut rows = tx
                .conn
                .query(
                    "SELECT 1 FROM agents WHERE id = ?1 AND owner_user_id = ?2 AND workspace_id = ?3",
                    [id.to_string(), ctx.user_id.to_string(), ctx.workspace_id.to_string()],
                )
                .await?;
            if rows.next().await?.is_none() {
                return Err(Error::NotFound(format!("agent {id}")));
            }
            if let Some(me) = ctx.agent_id
                && !is_descendant(&tx.conn, me, id).await?
            {
                return Err(Error::Forbidden("an agent can only issue tokens for its own sub-agents".into()));
            }
            if lineage_revoked(&tx.conn, id).await? {
                return Err(Error::Forbidden("that agent has been revoked".into()));
            }
            Ok(("agent", id))
        }
    }
}

impl Store {
    /// Issues a bearer token. Humans can issue tokens for themselves and for their own
    /// agents; agents can't issue tokens at all. The secret is only ever returned here.
    pub async fn create_token(&self, ctx: &Ctx, principal: Principal, name: &str) -> Result<(Token, String)> {
        self.create_token_with(ctx, principal, name, TokenOptions::default()).await
    }

    /// [`Store::create_token`] with a project scope and rate limit.
    pub async fn create_token_with(
        &self,
        ctx: &Ctx,
        principal: Principal,
        name: &str,
        opts: TokenOptions,
    ) -> Result<(Token, String)> {
        self.write(ctx, async |tx| issue_token(tx, principal, name, opts).await).await
    }

    /// Resolves a bearer secret to a context with a fresh batch.
    pub async fn authenticate(&self, secret: &str) -> Result<Ctx> {
        Ok(self.authenticate_token(secret).await?.0)
    }

    /// [`Store::authenticate`], also returning the token so a server can apply its
    /// rate limit. The context carries the token's project scope.
    pub async fn authenticate_token(&self, secret: &str) -> Result<(Ctx, Token)> {
        if !secret.starts_with(TOKEN_PREFIX) {
            return Err(Error::Unauthorized);
        }
        let conn = self.reader()?;
        let mut rows = conn
            .query(
                &format!("SELECT {TOKEN_COLS} FROM tokens WHERE secret_hash = ?1 AND revoked_at IS NULL"),
                [hash(secret)],
            )
            .await?;
        let Some(row) = rows.next().await? else {
            return Err(Error::Unauthorized);
        };
        let token = token_from_row(&row)?;
        if token.expires_at.is_some_and(|e| e <= self.now()) {
            return Err(Error::Unauthorized);
        }
        let ctx = match token.principal {
            Principal::User(u) => Ctx::user(token.workspace_id, u),
            Principal::Agent(a) => self.agent_ctx(token.workspace_id, a).await?,
        };
        let mut ctx = match &token.projects {
            Some(p) => ctx.scoped_to(p.clone()),
            None => ctx,
        };
        ctx.rate_limit = token.rate_limit_per_minute;
        ctx.expires_at = token.expires_at;
        ctx.apps = token_apps(&token);
        Ok((ctx, token))
    }

    /// Tokens the caller can see: their own and their agents'.
    pub async fn list_tokens(&self, ctx: &Ctx) -> Result<Vec<Token>> {
        let conn = self.reader()?;
        // Humans see their own and all their agents' tokens; an agent sees its own
        // and its sub-agents'.
        let rows = match ctx.agent_id {
            None => {
                conn.query(
                    &format!(
                        "SELECT {TOKEN_COLS} FROM tokens WHERE workspace_id = ?1 AND (principal_id = ?2
                         OR principal_id IN (SELECT id FROM agents WHERE owner_user_id = ?2)) ORDER BY created_at"
                    ),
                    [ctx.workspace_id.to_string(), ctx.user_id.to_string()],
                )
                .await?
            }
            Some(me) => {
                conn.query(
                    &format!(
                        "WITH RECURSIVE down(id) AS (
                             SELECT ?2 UNION SELECT a.id FROM agents a JOIN down d ON a.parent_agent_id = d.id)
                         SELECT {TOKEN_COLS} FROM tokens WHERE workspace_id = ?1
                         AND principal_id IN (SELECT id FROM down) ORDER BY created_at"
                    ),
                    [ctx.workspace_id.to_string(), me.to_string()],
                )
                .await?
            }
        };
        collect(rows, token_from_row).await
    }

    /// Takes effect on the next request.
    pub async fn revoke_token(&self, ctx: &Ctx, id: Uuid) -> Result<Token> {
        if !ctx.is_human() {
            return Err(Error::Forbidden("agents can't revoke tokens".into()));
        }
        if ctx.is_scoped() {
            return Err(Error::Forbidden("a token scoped to projects can't revoke tokens".into()));
        }
        self.write(ctx, async |tx| {
            let rows = tx
                .conn
                .query(
                    &format!(
                        "UPDATE tokens SET revoked_at = coalesce(revoked_at, ?1) WHERE id = ?2 AND workspace_id = ?3
                         AND (principal_id = ?4 OR principal_id IN (SELECT id FROM agents WHERE owner_user_id = ?4))
                         RETURNING {TOKEN_COLS}"
                    ),
                    [tx.now_str(), id.to_string(), tx.ws(), ctx.user_id.to_string()],
                )
                .await?;
            first(rows, token_from_row).await?.ok_or_else(|| Error::NotFound(format!("token {id}")))
        })
        .await
    }

    /// Changes a token's project scope or rate limit in place, so a limit can be
    /// tightened or lifted without reissuing the secret. Like revoking, only for
    /// a person's own tokens and their agents', and never wider than the caller's own.
    /// Takes effect on the next request.
    pub async fn update_token(&self, ctx: &Ctx, id: Uuid, patch: TokenPatch) -> Result<Token> {
        if !ctx.is_human() {
            return Err(Error::Forbidden("agents can't change tokens".into()));
        }
        if ctx.is_scoped() {
            return Err(Error::Forbidden("a token scoped to projects can't change tokens".into()));
        }
        self.write(ctx, async |tx| {
            let mut rows = tx
                .conn
                .query(
                    &format!(
                        "SELECT {TOKEN_COLS} FROM tokens WHERE id = ?1 AND workspace_id = ?2 AND revoked_at IS NULL
                         AND (principal_id = ?3 OR principal_id IN (SELECT id FROM agents WHERE owner_user_id = ?3))"
                    ),
                    [id.to_string(), tx.ws(), ctx.user_id.to_string()],
                )
                .await?;
            let Some(row) = rows.next().await? else { return Err(Error::NotFound(format!("token {id}"))) };
            let before = token_from_row(&row)?;
            let projects = match &patch.projects {
                None => before.projects.as_ref().map(serde_json::to_string).transpose()?,
                Some(refs) => project_scope(tx, ctx, refs.as_deref()).await?,
            };
            let rate_limit = match patch.rate_limit_per_minute {
                None => before.rate_limit_per_minute,
                Some(wanted) => rate_limit(ctx, wanted)?,
            };
            let mut apps = match &patch.apps {
                None => before.apps.as_ref().map(serde_json::to_string).transpose()?,
                Some(apps) => app_scope(ctx, apps.as_deref())?,
            };
            // A person's token with no limit left on it reaches every app, which the caller may not.
            if let (None, None, Some(mine), Principal::User(_)) = (&apps, &projects, &ctx.apps, before.principal) {
                apps = Some(serde_json::to_string(mine)?);
            }
            let mut rows = tx
                .conn
                .query(
                    &format!(
                        "UPDATE tokens SET projects = ?1, rate_limit_per_minute = ?2, apps = ?3 WHERE id = ?4
                         RETURNING {TOKEN_COLS}"
                    ),
                    libsql::params![projects, rate_limit, apps, id.to_string()],
                )
                .await?;
            token_from_row(&rows.next().await?.expect("RETURNING yields a row"))
        })
        .await
    }
}
