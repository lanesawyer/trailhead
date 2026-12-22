use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::extract::{FromRequestParts, Request};
use axum::http::header::{AUTHORIZATION, CONTENT_TYPE};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderName, HeaderValue};
use axum::middleware::Next;
use axum::response::Response;
use futures_util::StreamExt;
use trailhead_core::{Ctx, Error, Token};
use uuid::Uuid;

use crate::AppState;
use crate::error::ApiError;

pub const BATCH_HEADER: HeaderName = HeaderName::from_static("trailhead-batch");

#[derive(Clone, Copy)]
struct Batch(Uuid);

/// One batch per request, so everything a request did can be undone together.
/// The id is echoed back in the `trailhead-batch` response header.
pub async fn batch(mut req: Request, next: Next) -> Response {
    let id = Uuid::now_v7();
    req.extensions_mut().insert(Batch(id));
    let mut res = next.run(req).await;
    res.headers_mut().insert(BATCH_HEADER, HeaderValue::from_str(&id.to_string()).expect("uuid is ascii"));
    res
}

fn bearer(headers: &HeaderMap) -> Option<&str> {
    Some(headers.get(AUTHORIZATION)?.to_str().ok()?.strip_prefix("Bearer ")?.trim())
}

/// Checks the bearer token and its rate limit. REST and MCP share this.
pub async fn authenticate(state: &AppState, headers: &HeaderMap) -> Result<(Ctx, Token), Error> {
    let secret = bearer(headers).ok_or(Error::Unauthorized)?;
    let (ctx, token) = state.store.authenticate_token(secret).await?;
    state.limits.check(&token)?;
    Ok((ctx, token))
}

/// A connector's agent (`connector/<id>`) hands its own feeds over and does nothing else: its token reaches no other
/// route, REST or MCP. `feed_of` is the connector whose feed route this request is, if it is one.
pub async fn refuse_connectors(state: &AppState, ctx: &Ctx, feed_of: Option<&str>) -> Result<(), Error> {
    if ctx.agent_id.is_none() {
        return Ok(());
    }
    match state.store.connector_of(ctx).await? {
        Some(id) if feed_of != Some(id.as_str()) => {
            Err(Error::Forbidden(format!("connector/{id} may only hand over its own feeds")))
        }
        _ => Ok(()),
    }
}

/// The connector of a `/v1/connectors/{id}/feeds/{feed}` path.
fn feed_route(path: &str) -> Option<&str> {
    let rest = path.strip_prefix("/v1/connectors/")?;
    let (id, rest) = rest.split_once('/')?;
    let feed = rest.strip_prefix("feeds/")?;
    (!feed.is_empty() && !feed.contains('/')).then_some(id)
}

/// The authenticated caller.
pub struct Auth(pub Ctx);

impl FromRequestParts<Arc<AppState>> for Auth {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &Arc<AppState>) -> Result<Self, ApiError> {
        let (mut ctx, _) = authenticate(state, &parts.headers).await?;
        let path = parts.extensions.get::<axum::extract::OriginalUri>().map_or(&parts.uri, |o| &o.0).path();
        let feed_of = (parts.method == axum::http::Method::PUT).then(|| feed_route(path)).flatten();
        refuse_connectors(state, &ctx, feed_of).await?;
        if let Some(Batch(id)) = parts.extensions.get::<Batch>() {
            ctx.batch_id = *id;
        }
        Ok(Auth(ctx))
    }
}

/// How often an open event stream checks that its token still stands.
const RECHECK: Duration = Duration::from_secs(15);

/// Ends an event stream once its token is revoked, expires, or is given another scope: a stream is authenticated when it
/// opens, and would otherwise go on for as long as its reader stayed. The reader reconnects, as after any drop, and is
/// then refused or answered under the new scope.
pub async fn end_revoked_streams(
    axum::extract::State(state): axum::extract::State<Arc<AppState>>,
    req: Request,
    next: Next,
) -> Response {
    let secret = bearer(req.headers()).map(str::to_string);
    let res = next.run(req).await;
    let streams = res.headers().get(CONTENT_TYPE).is_some_and(|t| t.as_bytes().starts_with(b"text/event-stream"));
    let Some(secret) = secret.filter(|_| streams) else { return res };
    let ended = async move {
        let scope = |c: Ctx| (c.projects, c.apps);
        let mut opened = None;
        loop {
            match state.store.authenticate(&secret).await.map(scope) {
                Ok(now) => {
                    if *opened.get_or_insert_with(|| now.clone()) != now {
                        return;
                    }
                }
                Err(Error::Unauthorized) => return,
                Err(e) => tracing::warn!(error = %e, "couldn't check an event stream's token"),
            }
            tokio::time::sleep(RECHECK).await;
        }
    };
    let (parts, body) = res.into_parts();
    Response::from_parts(parts, Body::from_stream(body.into_data_stream().take_until(Box::pin(ended))))
}

/// Lets only a person's token through, and not one limited to projects: the factory's status routes, whose event stream names commands and paths from
/// every run. Agent tokens, a sandbox's sub-agents included (they reach the server through the API tunnel), get 403.
#[cfg(feature = "factory")]
pub async fn human_only(
    axum::extract::State(state): axum::extract::State<Arc<AppState>>,
    req: Request,
    next: Next,
) -> Response {
    use axum::response::IntoResponse;
    match authenticate(&state, req.headers()).await {
        Ok((ctx, _)) if ctx.is_whole_person() => next.run(req).await,
        Ok(_) => ApiError(Error::Forbidden("only the user can read the factory's status".into())).into_response(),
        Err(e) => ApiError(e).into_response(),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_a_feed_route_names_a_connector() {
        assert_eq!(super::feed_route("/v1/connectors/github/feeds/pull_requests"), Some("github"));
        for other in ["/v1/connectors/github", "/v1/connectors/github/run", "/v1/connectors/github/feeds/", "/v1/tasks"]
        {
            assert_eq!(super::feed_route(other), None, "{other}");
        }
    }
}
