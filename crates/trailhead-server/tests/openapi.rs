mod common;

use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;
use trailhead_server::{AppState, open_local, router};

/// Every (method, path) registered in `routes::v1()`. Add new routes here.
const ROUTES: &[(&str, &str)] = &[
    ("get", "/v1/health"),
    ("get", "/v1/openapi.json"),
    ("get", "/v1/me"),
    ("get", "/v1/config"),
    ("patch", "/v1/config"),
    ("get", "/v1/shell/build"),
    ("get", "/v1/shell/source/{rev}"),
    ("get", "/v1/shell/ask"),
    ("post", "/v1/shell/ask"),
    ("get", "/v1/projects"),
    ("post", "/v1/projects"),
    ("get", "/v1/projects/{project}"),
    ("patch", "/v1/projects/{project}"),
    ("get", "/v1/tasks"),
    ("post", "/v1/tasks"),
    ("get", "/v1/tasks/{task}"),
    ("patch", "/v1/tasks/{task}"),
    ("delete", "/v1/tasks/{task}"),
    ("post", "/v1/tasks/{task}/claim"),
    ("post", "/v1/tasks/{task}/renew"),
    ("post", "/v1/tasks/{task}/release"),
    ("post", "/v1/tasks/{task}/set-aside"),
    ("post", "/v1/tasks/{task}/plan/approve"),
    ("get", "/v1/tasks/{task}/comments"),
    ("post", "/v1/tasks/{task}/comments"),
    ("get", "/v1/tasks/{task}/attachments"),
    ("post", "/v1/tasks/{task}/attachments"),
    ("get", "/v1/attachments/{id}"),
    ("delete", "/v1/attachments/{id}"),
    ("get", "/v1/notifications"),
    ("post", "/v1/notifications"),
    ("get", "/v1/notifications/settings"),
    ("put", "/v1/notifications/settings"),
    ("post", "/v1/notifications/read-all"),
    ("post", "/v1/notifications/resolve"),
    ("post", "/v1/notifications/{id}/read"),
    ("post", "/v1/notifications/{id}/unread"),
    ("post", "/v1/notifications/{id}/resolve"),
    ("get", "/v1/tasks/{task}/blockers"),
    ("post", "/v1/tasks/{task}/blockers"),
    ("delete", "/v1/tasks/{task}/blockers/{blocker}"),
    ("get", "/v1/tasks/{task}/history"),
    ("post", "/v1/comments/{id}/resolve"),
    ("get", "/v1/ready"),
    ("get", "/v1/search"),
    ("get", "/v1/events"),
    ("get", "/v1/events/stream"),
    ("post", "/v1/undo"),
    ("post", "/v1/revert"),
    ("get", "/v1/users"),
    ("get", "/v1/agents"),
    ("post", "/v1/agents"),
    ("get", "/v1/claims"),
    ("post", "/v1/agents/{agent}/revoke"),
    ("get", "/v1/tokens"),
    ("post", "/v1/tokens"),
    ("get", "/v1/webhooks"),
    ("post", "/v1/webhooks"),
    ("delete", "/v1/webhooks/{id}"),
    ("get", "/v1/webhooks/{id}/deliveries"),
    ("delete", "/v1/tokens/{id}"),
    ("patch", "/v1/tokens/{id}"),
    ("get", "/v1/apps"),
    ("get", "/v1/apps/{app}"),
    ("put", "/v1/apps/{app}/declaration"),
    ("get", "/v1/apps/{app}/records/{collection}"),
    ("post", "/v1/apps/{app}/records/{collection}"),
    ("get", "/v1/apps/{app}/records/{collection}/{id}"),
    ("patch", "/v1/apps/{app}/records/{collection}/{id}"),
    ("put", "/v1/apps/{app}/records/{collection}/{id}"),
    ("delete", "/v1/apps/{app}/records/{collection}/{id}"),
    ("get", "/v1/apps/{app}/keys/{collection}/{key}"),
    ("put", "/v1/apps/{app}/keys/{collection}/{key}"),
    ("post", "/v1/apps/{app}/batch"),
    ("get", "/v1/apps/{app}/events"),
    ("get", "/v1/apps/{app}/events/stream"),
    ("post", "/v1/apps/{app}/undo"),
    ("get", "/v1/connectors"),
    ("get", "/v1/connectors/{id}"),
    ("patch", "/v1/connectors/{id}"),
    ("post", "/v1/connectors/{id}/run"),
    ("put", "/v1/connectors/{id}/feeds/{feed}"),
];

async fn fetch_doc() -> Value {
    let dir = tempfile::tempdir().unwrap();
    let cfg = common::local_config(dir.path());
    let (store, _) = open_local(&cfg).await.unwrap();
    let app = router(Arc::new(AppState::new(store)));
    let req = Request::builder().uri("/v1/openapi.json").body(Body::empty()).unwrap();
    let res = app.oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK, "served without a token");
    assert_eq!(res.headers()["content-type"], "application/json");
    serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap()
}

#[tokio::test]
async fn openapi_documents_every_route() {
    let doc = fetch_doc().await;
    assert!(doc["openapi"].as_str().unwrap().starts_with("3."));
    let paths = doc["paths"].as_object().unwrap();
    for (method, path) in ROUTES {
        assert!(paths.get(*path).and_then(|p| p.get(*method)).is_some(), "{method} {path} is not documented");
    }
    let documented: usize = paths.values().map(|p| p.as_object().unwrap().len()).sum();
    assert_eq!(documented, ROUTES.len(), "documented operations not in ROUTES");
}

#[tokio::test]
async fn openapi_describes_auth_errors_and_concurrency() {
    let doc = fetch_doc().await;
    assert_eq!(doc["components"]["securitySchemes"]["bearer"]["scheme"], "bearer");
    assert_eq!(doc["security"][0]["bearer"], serde_json::json!([]));
    assert_eq!(doc["paths"]["/v1/health"]["get"]["security"], serde_json::json!([{}]));

    let codes = &doc["components"]["schemas"]["ErrorDetail"]["properties"]["code"]["enum"];
    for code in ["claim_held", "version_conflict", "blocked_by", "not_found", "unauthorized"] {
        assert!(codes.as_array().unwrap().iter().any(|c| c == code), "{code} missing");
    }

    let patch = &doc["paths"]["/v1/tasks/{task}"]["patch"];
    let params = patch["parameters"].as_array().unwrap();
    assert!(params.iter().any(|p| p["name"] == "If-Match" && p["in"] == "header"));
    assert!(patch["responses"]["412"].is_object());
    assert!(patch["responses"]["200"]["headers"]["ETag"].is_object());
    assert!(patch["responses"]["200"]["headers"]["trailhead-batch"].is_object());
    assert!(patch["responses"]["401"].is_object());

    let claim = &doc["paths"]["/v1/tasks/{task}/claim"]["post"]["responses"]["200"];
    assert_eq!(claim["content"]["application/json"]["schema"]["$ref"], "#/components/schemas/ClaimResult");
    let task = &doc["components"]["schemas"]["Task"]["properties"];
    assert_eq!(task["id"]["format"], "uuid");
    assert!(task["created_at"]["format"] == "date-time", "{}", task["created_at"]);
    assert!(doc["paths"]["/v1/events/stream"]["get"]["responses"]["200"]["content"]["text/event-stream"].is_object());
}

#[tokio::test]
async fn writes_document_idempotency_keys() {
    let doc = fetch_doc().await;
    let post = &doc["paths"]["/v1/tasks"]["post"];
    let params: Vec<&str> = post["parameters"].as_array().unwrap().iter().filter_map(|p| p["name"].as_str()).collect();
    assert!(params.contains(&"Idempotency-Key"), "{params:?}");
    assert!(post["responses"]["422"].is_object());
    assert!(post["responses"]["429"].is_object());
    let get = &doc["paths"]["/v1/ready"]["get"];
    assert!(get["parameters"].as_array().is_none_or(|p| p.iter().all(|p| p["name"] != "Idempotency-Key")));
}

#[tokio::test]
async fn task_list_schema_describes_included_claims() {
    let doc = fetch_doc().await;
    let schemas = &doc["components"]["schemas"];
    let listed = serde_json::to_string(&schemas["ListedTask"]).unwrap();
    assert!(listed.contains("#/components/schemas/Task"), "{listed}");
    assert!(listed.contains("#/components/schemas/NamedClaim"), "{listed}");
    let named = serde_json::to_string(&schemas["NamedClaim"]).unwrap();
    assert!(named.contains("\"holder\"") && named.contains("#/components/schemas/Claim"), "{named}");
}

#[tokio::test]
async fn update_task_documents_a_nullable_grade() {
    let doc = fetch_doc().await;
    let grade = &doc["components"]["schemas"]["UpdateTask"]["properties"]["grade"];
    let text = serde_json::to_string(grade).unwrap();
    assert!(text.contains("#/components/schemas/Grade") && text.contains("null"), "{text}");
    let schema = &doc["components"]["schemas"]["Grade"];
    assert_eq!(
        (&schema["type"], &schema["minimum"], &schema["maximum"]),
        (&json!("integer"), &json!(1), &json!(4)),
        "{schema}"
    );
    let create = &doc["components"]["schemas"]["CreateTask"]["properties"]["grade"];
    assert!(create.is_object(), "{create}");
    let params = doc["paths"]["/v1/ready"]["get"]["parameters"].as_array().unwrap();
    assert!(params.iter().any(|p| p["name"] == "grade"));
}

#[tokio::test]
async fn task_creation_schema_documents_possible_duplicates() {
    let doc = fetch_doc().await;
    let created = &doc["paths"]["/v1/tasks"]["post"]["responses"]["201"]["content"]["application/json"]["schema"];
    assert_eq!(created["$ref"], "#/components/schemas/CreatedTask");
    let schema = serde_json::to_string(&doc["components"]["schemas"]["CreatedTask"]).unwrap();
    assert!(schema.contains("#/components/schemas/Task") && schema.contains("possible_duplicates"), "{schema}");
}

#[tokio::test]
async fn omitted_fields_are_optional_but_not_nullable() {
    let doc = fetch_doc().await;
    let schemas = &doc["components"]["schemas"];
    let created = &schemas["CreatedTask"];
    let listed = &schemas["ListedTask"];
    for (schema, field) in [
        (created, "possible_duplicates"),
        (listed, "open_questions"),
        (listed, "blocked_by"),
        (listed, "blocked_by_hidden"),
    ] {
        let text = serde_json::to_string(&flat_property(schema, field)).unwrap();
        assert!(!text.contains("null"), "{field}: {text}");
        let required = schema["allOf"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|p| p["required"].as_array())
            .flatten()
            .collect::<Vec<_>>();
        assert!(!required.contains(&&json!(field)), "{field} is required");
    }
    // `claim` is `null` when included but the task is unclaimed.
    let claim = serde_json::to_string(&flat_property(listed, "claim")).unwrap();
    assert!(claim.contains("null"), "{claim}");
}

#[tokio::test]
async fn only_a_claim_can_be_stacked() {
    let doc = fetch_doc().await;
    let body = |op: &str| {
        let content = &doc["paths"][format!("/v1/tasks/{{task}}/{op}")]["post"]["requestBody"]["content"];
        content["application/json"]["schema"].to_string()
    };
    assert!(body("claim").contains("ClaimBody"), "{}", body("claim"));
    assert!(body("renew").contains("RenewBody"), "{}", body("renew"));
    let schemas = &doc["components"]["schemas"];
    assert!(schemas["ClaimBody"]["properties"]["stacked"].is_object());
    assert!(schemas["RenewBody"]["properties"]["ttl"].is_object());
    assert!(schemas["RenewBody"]["properties"]["stacked"].is_null());
}

/// A property of a schema with a flattened `Task`, which utoipa emits under `allOf`.
fn flat_property(schema: &Value, field: &str) -> Value {
    schema["allOf"].as_array().unwrap().iter().find_map(|p| p["properties"].get(field)).cloned().unwrap_or(Value::Null)
}
