//! The OpenAPI document for `/v1`, served at `GET /v1/openapi.json`.

use std::sync::LazyLock;

use axum::body::Bytes;
use axum::http::header;
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use utoipa::openapi::path::{Operation, ParameterBuilder, ParameterIn};
use utoipa::openapi::security::{HttpAuthScheme, HttpBuilder, SecurityScheme};
use utoipa::openapi::{
    ContentBuilder, HeaderBuilder, KnownFormat, ObjectBuilder, Ref, RefOr, ResponseBuilder, SchemaFormat, Type,
};
use utoipa::{IntoParams, Modify, OpenApi, ToSchema};

use crate::routes;

/// Every stable error code, as returned by `trailhead_core::Error::code()`.
pub const ERROR_CODES: &[&str] = &[
    "not_found",
    "claim_held",
    "not_claim_holder",
    "claim_lost",
    "version_conflict",
    "blocked_by",
    "invalid_transition",
    "review_required",
    "dependency_cycle",
    "undo_conflict",
    "undo_window_expired",
    "already_exists",
    "unauthorized",
    "forbidden",
    "idempotency_key_reused",
    "idempotency_key_in_flight",
    "rate_limited",
    "invalid",
    "internal",
];

/// A task in `GET /v1/tasks`. `claim`, `open_questions`, `last_handoff`, `last_review`, `blocked_by` and `attachments` are present only when named in `include`; `blocked_by_hidden` comes with `blocked_by`.
#[derive(Serialize, ToSchema)]
pub struct ListedTask {
    #[serde(flatten)]
    task: trailhead_core::Task,
    /// With `include=claim`: the live claim, or `null` if the task is unclaimed.
    claim: Option<trailhead_core::NamedClaim>,
    /// With `include=open_questions`: unresolved `question` comments, oldest first.
    #[schema(nullable = false)]
    open_questions: Option<Vec<trailhead_core::Comment>>,
    /// With `include=last_handoff`: the newest `handoff` comment, or `null`.
    last_handoff: Option<trailhead_core::Comment>,
    /// With `include=last_review`: the newest `review` comment with a verdict, or `null`.
    last_review: Option<trailhead_core::Comment>,
    /// With `include=blocked_by`: the ids of every task blocking this one, finished or not (empty if none).
    #[schema(nullable = false)]
    blocked_by: Option<Vec<uuid::Uuid>>,
    /// With `include=blocked_by`: how many unfinished blockers outside the token's scope this task has, which `blocked_by` leaves out.
    #[schema(nullable = false)]
    blocked_by_hidden: Option<u32>,
    /// With `include=attachments`: the task's live pictures, oldest first, without their bytes (empty if none).
    #[schema(nullable = false)]
    attachments: Option<Vec<trailhead_core::Attachment>>,
}

/// Path and header parameters many routes share, declared once for the docs.
#[derive(IntoParams)]
#[into_params(parameter_in = Path)]
#[expect(dead_code, reason = "schema only; handlers take Path<String>")]
pub struct TaskParam {
    /// Task key, e.g. `AUTH-42`, or id
    task: String,
}

#[derive(IntoParams)]
#[into_params(parameter_in = Path)]
#[expect(dead_code, reason = "schema only; handlers take Path<String>")]
pub struct ProjectParam {
    /// Project key, e.g. `AUTH`, or id
    project: String,
}

#[derive(IntoParams)]
#[into_params(parameter_in = Header, names("If-Match"))]
#[expect(dead_code, reason = "schema only; handlers read the header with if_match")]
pub struct IfMatch(
    /// Expected version, e.g. `"3"`. A stale version gets 412 `version_conflict`.
    Option<String>,
);

/// The error envelope every failed request returns.
#[derive(Serialize, ToSchema)]
pub struct ErrorBody {
    pub error: ErrorDetail,
}

/// `code` is stable; `message` is for people. Some codes carry extra fields, which are absent on the others.
#[derive(Serialize, ToSchema, Default)]
pub struct ErrorDetail {
    #[schema(schema_with = error_code)]
    pub code: String,
    pub message: String,
    /// `blocked_by`: keys of the unfinished blockers; for a stacked claim, of those not `in_review` or `approved`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blocked_by: Option<Vec<String>>,
    /// `version_conflict`: the task's current version.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current_version: Option<i64>,
    /// `claim_held`: who holds the claim.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub holder: Option<String>,
    /// `claim_held`: the holder's user or agent id.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub holder_id: Option<String>,
    /// `claim_held`: when the claim expires, or `null` for one that doesn't.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(value_type = Option<String>)]
    pub expires_at: Option<Option<String>>,
    /// `rate_limited`: seconds until a request will be accepted (also in `Retry-After`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retry_after: Option<u64>,
    /// `undo_conflict`: the later event that would be overwritten.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub later_event: Option<i64>,
    /// `invalid_transition`: the current status.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<trailhead_core::Status>,
    /// `invalid_transition`: the requested status.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to: Option<trailhead_core::Status>,
}

fn error_code() -> utoipa::openapi::Object {
    ObjectBuilder::new().schema_type(Type::String).enum_values(Some(ERROR_CODES.iter().copied())).build()
}

/// `GET /v1/health`, built by the handler itself so the schema can't drift from what is sent.
#[derive(Serialize, ToSchema)]
pub struct Health {
    /// False when the server is up but its store can't serve requests (see `store_error`).
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub store_error: Option<String>,
    pub version: String,
    /// Identifies the server's data directory, so a client can tell its own
    /// machine's server from one reached through a tunnel.
    pub instance: Option<String>,
    /// This and the paths below are only sent to callers with a token.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pid: Option<u32>,
    /// The binary this server was started from.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exe: Option<String>,
    /// That binary's modification time when the server started, in Unix milliseconds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exe_modified_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub db: Option<String>,
    pub started_at: jiff::Timestamp,
    /// Started at a terminal rather than by the CLI in the background.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub foreground: bool,
    /// The factory's runs in flight, from a server that runs its control plane.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub runs_in_flight: Option<usize>,
    /// Set while a stop signal has the server draining the factory before it exits.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub draining: bool,
    /// Whether the server restarts into a new binary once its runs finish. Always sent: a CLI only asks for the
    /// upgrade restart when it sees this field, since a server from before it would die of the signal.
    pub upgrade_pending: bool,
}

/// Bearer auth, the `trailhead-batch` header on every response, and the
/// error responses every authenticated route can return.
struct Common;

const PUBLIC: &[&str] = &["/v1/health", "/v1/openapi.json"];

impl Modify for Common {
    fn modify(&self, api: &mut utoipa::openapi::OpenApi) {
        let components = api.components.get_or_insert_with(Default::default);
        components.add_security_scheme(
            "bearer",
            SecurityScheme::Http(
                HttpBuilder::new()
                    .scheme(HttpAuthScheme::Bearer)
                    .description(Some("A user or agent token, `Authorization: Bearer th_...`."))
                    .build(),
            ),
        );
        let batch = HeaderBuilder::new()
            .schema(Some(
                ObjectBuilder::new()
                    .schema_type(Type::String)
                    .format(Some(SchemaFormat::KnownFormat(KnownFormat::Uuid))),
            ))
            .description(Some(
                "The undo batch for this request. `POST /v1/undo {\"batch_id\": ...}` reverts everything it did.",
            ))
            .build();
        let error = |description: &str| {
            ResponseBuilder::new()
                .description(description)
                .content(
                    "application/json",
                    ContentBuilder::new().schema(Some(RefOr::Ref(Ref::from_schema_name("ErrorBody")))).build(),
                )
                .build()
        };
        let idempotency_key = ParameterBuilder::new()
            .name("Idempotency-Key")
            .parameter_in(ParameterIn::Header)
            .description(Some(
                "Optional, 1-255 characters. A retry with the same key and request replays the stored 2xx \
                 response (with `idempotent-replayed: true`) instead of running again. Keys belong to the token \
                 and last 24 hours.",
            ))
            .schema(Some(ObjectBuilder::new().schema_type(Type::String)))
            .build();
        for (path, item) in api.paths.paths.iter_mut() {
            let public = PUBLIC.contains(&path.as_str());
            if !public && path.starts_with("/v1/") {
                for op in [&mut item.post, &mut item.put, &mut item.patch, &mut item.delete].into_iter().flatten() {
                    op.parameters.get_or_insert_with(Vec::new).push(idempotency_key.clone().into());
                    let r = &mut op.responses.responses;
                    r.entry("409".into())
                        .or_insert_with(|| error("`idempotency_key_in_flight`: the same key is still running").into());
                    r.entry("422".into()).or_insert_with(|| {
                        error("`idempotency_key_reused`: the key was used for a different request").into()
                    });
                }
            }
            let ops: [&mut Option<Operation>; 5] =
                [&mut item.get, &mut item.post, &mut item.put, &mut item.patch, &mut item.delete];
            for op in ops.into_iter().flatten() {
                if !public {
                    let r = &mut op.responses.responses;
                    r.entry("400".into()).or_insert_with(|| error("`invalid`: bad input").into());
                    r.entry("401".into()).or_insert_with(|| error("`unauthorized`: missing or invalid token").into());
                    r.entry("429".into())
                        .or_insert_with(|| error("`rate_limited`: over the token's limit; see `Retry-After`").into());
                    r.entry("500".into()).or_insert_with(|| error("`internal`").into());
                }
                for r in op.responses.responses.values_mut() {
                    if let RefOr::T(r) = r {
                        r.headers.insert("trailhead-batch".into(), batch.clone().into());
                    }
                }
            }
        }
    }
}

#[derive(OpenApi)]
#[openapi(
    info(
        title = "Trailhead",
        description = "Headless task engine for humans and agents. Errors are `{\"error\": {\"code\", \"message\", ...}}` with a stable `code`. Task, project and app record reads return an `ETag` of the version; send it back as `If-Match` on writes, and a stale version gets `412 version_conflict`.",
    ),
    modifiers(&Common),
    security(("bearer" = [])),
    paths(
        routes::health,
        crate::openapi::serve,
        routes::me,
        routes::config::show,
        routes::config::change,
        routes::shell_build,
        routes::shell_source,
        routes::shell::ask_targets,
        routes::shell::ask,
        routes::projects::list_projects,
        routes::projects::create_project,
        routes::projects::get_project,
        routes::projects::update_project,
        routes::tasks::list_tasks,
        routes::tasks::create_task,
        routes::tasks::get_task,
        routes::tasks::update_task,
        routes::tasks::delete_task,
        routes::claims::claim,
        routes::claims::renew,
        routes::claims::release,
        routes::tasks::set_aside,
        routes::tasks::approve_plan,
        routes::comments::list_comments,
        routes::comments::add_comment,
        routes::attachments::list_attachments,
        routes::attachments::add_attachment,
        routes::attachments::read_attachment,
        routes::attachments::remove_attachment,
        routes::notifications::list,
        routes::notifications::raise,
        routes::notifications::settings,
        routes::notifications::set_settings,
        routes::notifications::read_all,
        routes::notifications::resolve_about,
        routes::notifications::read,
        routes::notifications::unread,
        routes::notifications::resolve,
        routes::dependencies::list_blockers,
        routes::dependencies::add_blocker,
        routes::dependencies::remove_blocker,
        routes::events::task_history,
        routes::comments::resolve_comment,
        routes::tasks::ready,
        routes::tasks::search,
        routes::events::list_events,
        crate::stream::events,
        routes::events::undo,
        routes::events::revert,
        routes::access::list_users,
        routes::access::list_agents,
        routes::access::create_agent,
        routes::access::list_tokens,
        routes::claims::my_claims,
        routes::access::create_token,
        routes::access::revoke_agent,
        routes::webhooks::create_webhook,
        routes::webhooks::list_webhooks,
        routes::webhooks::delete_webhook,
        routes::webhooks::webhook_deliveries,
        routes::access::revoke_token,
        routes::access::update_token,
        routes::apps::list_apps,
        routes::apps::get_app,
        routes::apps::put_declaration,
        routes::apps::list_records,
        routes::apps::create_record,
        routes::apps::get_record,
        routes::apps::patch_record,
        routes::apps::replace_record,
        routes::apps::delete_record,
        routes::apps::get_by_key,
        routes::apps::put_by_key,
        routes::apps::batch,
        routes::apps::list_events,
        crate::stream::app_events,
        routes::apps::undo,
        routes::connectors::list,
        routes::connectors::show,
        routes::connectors::change,
        routes::connectors::run,
        routes::connectors::hand_over,
    ),
    components(schemas(ErrorBody, ErrorDetail))
)]
pub struct ApiDoc;

static DOC: LazyLock<Bytes> =
    LazyLock::new(|| ApiDoc::openapi().to_json().expect("the OpenAPI document serializes").into());

/// This document.
#[utoipa::path(
    get,
    path = "/v1/openapi.json",
    tag = "meta",
    security(()),
    responses((status = 200, description = "The OpenAPI document", body = Object))
)]
pub async fn serve() -> Response {
    ([(header::CONTENT_TYPE, "application/json")], DOC.clone()).into_response()
}

#[cfg(test)]
pub(crate) mod tests {
    use trailhead_core::{Error, Status};

    use super::ERROR_CODES;

    /// Adding an `Error` variant breaks this match until the list below and
    /// `ERROR_CODES` are updated too.
    #[expect(dead_code)]
    fn every_variant_is_listed(e: &Error) {
        match e {
            Error::NotFound(_)
            | Error::ClaimHeld { .. }
            | Error::NotClaimHolder
            | Error::ClaimLost(_)
            | Error::VersionConflict { .. }
            | Error::BlockedBy(_)
            | Error::InvalidTransition { .. }
            | Error::ReviewRequired
            | Error::DependencyCycle
            | Error::UndoConflict { .. }
            | Error::UndoWindowExpired(_)
            | Error::AlreadyExists(_)
            | Error::Unauthorized
            | Error::Forbidden(_)
            | Error::IdempotencyKeyReused
            | Error::IdempotencyKeyInFlight
            | Error::Invalid(_)
            | Error::RateLimited { .. }
            | Error::Db(_)
            | Error::Json(_)
            | Error::Corrupt(_) => {}
        }
    }

    /// One of each error, in `ERROR_CODES` order.
    pub(crate) fn sample_errors() -> Vec<Error> {
        vec![
            Error::NotFound(String::new()),
            Error::ClaimHeld { holder: String::new(), holder_id: String::new(), expires_at: None },
            Error::NotClaimHolder,
            Error::ClaimLost(String::new()),
            Error::VersionConflict { expected: 0, current: 0 },
            Error::BlockedBy(vec![]),
            Error::InvalidTransition { from: Status::Open, to: Status::Done },
            Error::ReviewRequired,
            Error::DependencyCycle,
            Error::UndoConflict { entity: String::new(), later_event: 0 },
            Error::UndoWindowExpired(String::new()),
            Error::AlreadyExists(String::new()),
            Error::Unauthorized,
            Error::Forbidden(String::new()),
            Error::IdempotencyKeyReused,
            Error::IdempotencyKeyInFlight,
            Error::RateLimited { retry_after: 0 },
            Error::Invalid(String::new()),
            Error::Corrupt(String::new()),
        ]
    }

    #[test]
    fn error_codes_match_core() {
        let codes: Vec<_> = sample_errors().iter().map(Error::code).collect();
        assert_eq!(codes, ERROR_CODES);
    }
}

#[cfg(test)]
mod client_routes {
    use super::ApiDoc;
    use trailhead_client::http::routes;
    use utoipa::OpenApi;

    /// Every endpoint the typed client calls is in the document, with the method it uses, so the two can't drift.
    #[test]
    fn the_clients_routes_are_in_the_document() {
        let doc = serde_json::to_value(ApiDoc::openapi()).unwrap();
        for route in routes::all() {
            let item = &doc["paths"][route.path];
            let method = route.method.as_str().to_ascii_lowercase();
            assert!(item.get(&method).is_some(), "{} {} isn't in the OpenAPI document", route.method, route.path);
        }
    }
}
