use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use minibricks::engine::Engine;
use minibricks::server::{MAX_ROWS, router};
use minibricks::tokens::Tokens;
use serde_json::{Value, json};
use tower::ServiceExt;

struct App {
    router: Router,
    tokens: Arc<Tokens>,
    token: String,
}

fn app(dir: &tempfile::TempDir) -> App {
    let engine = Arc::new(Engine::open(dir.path()).unwrap());
    let tokens = Arc::new(Tokens::open(dir.path()).unwrap());
    let token = tokens.create("test").unwrap();
    App {
        router: router(engine, tokens.clone()),
        tokens,
        token,
    }
}

async fn post_sql(app: &App, query: &str) -> (StatusCode, Value) {
    post_sql_as(app, Some(&app.token), query).await
}

async fn post_sql_as(app: &App, token: Option<&str>, query: &str) -> (StatusCode, Value) {
    let mut request = Request::post("/api/sql").header(header::CONTENT_TYPE, "application/json");
    if let Some(token) = token {
        request = request.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    let request = request
        .body(Body::from(json!({ "query": query }).to_string()))
        .unwrap();
    let response = app.router.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let body = response.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&body).unwrap())
}

#[tokio::test]
async fn health_says_ok_without_a_token() {
    let dir = tempfile::tempdir().unwrap();
    let request = Request::get("/api/health").body(Body::empty()).unwrap();
    let response = app(&dir).router.oneshot(request).await.unwrap();

    assert_eq!(response.status(), StatusCode::OK);
}

#[tokio::test]
async fn runs_statements_and_returns_rows_as_json() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(&dir);

    let (status, body) = post_sql(
        &app,
        "CREATE TABLE trips (city VARCHAR, miles BIGINT);
         INSERT INTO trips VALUES ('chicago', 4), (NULL, 2);
         SELECT a.city, a.miles, b.miles FROM trips a JOIN trips b ON a.city IS NOT DISTINCT FROM b.city ORDER BY a.miles",
    )
    .await;

    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        body,
        json!({
            "results": [
                null,
                {
                    "columns": [{ "name": "count", "type": "UInt64" }],
                    "rows": [[2]],
                    "truncated": false
                },
                {
                    "columns": [
                        { "name": "city", "type": "Utf8View" },
                        { "name": "miles", "type": "Int64" },
                        { "name": "miles", "type": "Int64" }
                    ],
                    "rows": [[null, 2, 2], ["chicago", 4, 4]],
                    "truncated": false
                }
            ]
        })
    );
}

#[tokio::test]
async fn cuts_off_large_results() {
    let dir = tempfile::tempdir().unwrap();

    let query = format!("SELECT * FROM range({})", MAX_ROWS + 1);
    let (status, body) = post_sql(&app(&dir), &query).await;

    assert_eq!(status, StatusCode::OK);
    let result = &body["results"][0];
    assert_eq!(result["rows"].as_array().unwrap().len(), MAX_ROWS);
    assert_eq!(result["truncated"], true);
}

#[tokio::test]
async fn bad_sql_is_a_bad_request() {
    let dir = tempfile::tempdir().unwrap();

    let (status, body) = post_sql(&app(&dir), "SELEC 1").await;

    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body["error"].as_str().unwrap().contains("SELEC"));
}

#[tokio::test]
async fn sql_needs_a_valid_token() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(&dir);

    let (status, body) = post_sql_as(&app, None, "SELECT 1").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert!(body["error"].as_str().unwrap().contains("Bearer"));

    let (status, _) = post_sql_as(&app, Some("mbk_nope"), "SELECT 1").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    app.tokens.revoke("test").unwrap();
    let (status, _) = post_sql(&app, "SELECT 1").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn decimals_keep_their_digits() {
    let dir = tempfile::tempdir().unwrap();

    let (status, body) = post_sql(
        &app(&dir),
        "SELECT CAST(12.5 AS DECIMAL(6, 2)) AS fare, CAST(NULL AS DECIMAL(38, 0)) AS big",
    )
    .await;

    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["results"][0]["rows"], json!([["12.50", null]]));
}

#[tokio::test]
async fn the_web_ui_loads_without_a_token() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(&dir);

    for (path, content_type) in [
        ("/", "text/html"),
        ("/app.js", "text/javascript"),
        ("/app.css", "text/css"),
        ("/favicon.svg", "image/svg+xml"),
    ] {
        let request = Request::get(path).body(Body::empty()).unwrap();
        let response = app.router.clone().oneshot(request).await.unwrap();

        assert_eq!(response.status(), StatusCode::OK, "{path}");
        assert_eq!(response.headers()[header::CONTENT_TYPE], content_type);
        assert!(
            response.headers()[header::CONTENT_SECURITY_POLICY]
                .to_str()
                .unwrap()
                .starts_with("default-src 'self'")
        );
    }
}
