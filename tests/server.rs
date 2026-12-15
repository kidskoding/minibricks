use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, Response, StatusCode, header};
use http_body_util::BodyExt;
use minibricks::engine::Engine;
use minibricks::jobs::Jobs;
use minibricks::server::{MAX_ROWS, listen, router, sign_in_link};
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
    let jobs = Arc::new(Jobs::open(dir.path()).unwrap());
    let token = tokens.create("test").unwrap();
    App {
        router: router(engine, tokens.clone(), jobs),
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

/// Sends a signed request and returns the status and the JSON body, or null
/// when there's no body.
async fn call(app: &App, method: &str, path: &str, body: Option<Value>) -> (StatusCode, Value) {
    let request = Request::builder()
        .method(method)
        .uri(path)
        .header(header::AUTHORIZATION, format!("Bearer {}", app.token))
        .header(header::CONTENT_TYPE, "application/json")
        .body(body.map_or_else(Body::empty, |body| Body::from(body.to_string())))
        .unwrap();
    let response = app.router.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let body = response.into_body().collect().await.unwrap().to_bytes();
    if body.is_empty() {
        return (status, Value::Null);
    }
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
async fn the_sign_in_link_token_works_too() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(&dir);
    let token = app.tokens.start_session().unwrap();

    let (status, _) = post_sql_as(&app, Some(&token), "SELECT 1").await;

    assert_eq!(status, StatusCode::OK);
}

#[test]
fn the_sign_in_link_carries_the_token_in_the_fragment() {
    let link = |addr: &str| sign_in_link(addr.parse().unwrap(), "mbk_1");

    assert_eq!(link("127.0.0.1:8080"), "http://127.0.0.1:8080/#token=mbk_1");
    assert_eq!(link("0.0.0.0:9000"), "http://localhost:9000/#token=mbk_1");
    assert_eq!(link("[::1]:8080"), "http://[::1]:8080/#token=mbk_1");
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
        ("/main.js", "text/javascript"),
        ("/ui.js", "text/javascript"),
        ("/ui_bg.wasm", "application/wasm"),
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

#[tokio::test]
async fn the_browser_checks_the_web_ui_is_current() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(&dir);

    let get = |path: &str, tag: Option<&str>| {
        let mut request = Request::get(path);
        if let Some(tag) = tag {
            request = request.header(header::IF_NONE_MATCH, tag);
        }
        app.router
            .clone()
            .oneshot(request.body(Body::empty()).unwrap())
    };

    let tag_of = |response: &Response<Body>| {
        response.headers()[header::ETAG]
            .to_str()
            .unwrap()
            .to_owned()
    };
    let response = get("/ui_bg.wasm", None).await.unwrap();
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-cache");
    let tag = tag_of(&response);

    let response = get("/ui_bg.wasm", Some(&tag)).await.unwrap();
    assert_eq!(response.status(), StatusCode::NOT_MODIFIED);
    assert!(
        response
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .is_empty()
    );

    let css_tag = tag_of(&get("/app.css", None).await.unwrap());
    let response = get("/ui_bg.wasm", Some(&css_tag)).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    let weak = format!("\"from-an-older-build\", W/{tag}");
    for condition in [weak.as_str(), "*"] {
        let response = get("/ui_bg.wasm", Some(condition)).await.unwrap();
        assert_eq!(response.status(), StatusCode::NOT_MODIFIED);
    }

    let request = Request::get("/ui_bg.wasm")
        .header(header::IF_NONE_MATCH, "\"from-an-older-build\"")
        .header(header::IF_NONE_MATCH, &tag)
        .body(Body::empty())
        .unwrap();
    let response = app.router.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::NOT_MODIFIED);

    let response = get("/app.css", Some("\"from-an-older-build\""))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
}

#[tokio::test]
async fn create_list_pause_and_delete_jobs() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(&dir);
    let job = json!({ "name": "nightly", "schedule": "0 2 * * *", "sql": "SELECT 1" });

    let (status, body) = call(&app, "POST", "/api/jobs", Some(job.clone())).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["paused"], false);
    assert!(
        body["next_run_at"]
            .as_str()
            .unwrap()
            .ends_with("T02:00:00Z")
    );
    assert_eq!(body["last_run"], Value::Null);

    let (status, _) = call(&app, "POST", "/api/jobs", Some(job)).await;
    assert_eq!(status, StatusCode::CONFLICT);

    let (status, body) = call(&app, "GET", "/api/jobs", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["jobs"][0]["name"], "nightly");

    let paused = json!({ "paused": true });
    let (status, body) = call(&app, "PATCH", "/api/jobs/nightly", Some(paused)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["paused"], true);
    assert_eq!(body["next_run_at"], Value::Null);

    let (status, _) = call(&app, "DELETE", "/api/jobs/nightly", None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, body) = call(&app, "GET", "/api/jobs/nightly", None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"], "there's no job named 'nightly'");
}

#[tokio::test]
async fn a_bad_job_is_a_bad_request() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(&dir);

    let job = json!({ "name": "daily", "schedule": "daily", "sql": "SELECT 1" });
    let (status, body) = call(&app, "POST", "/api/jobs", Some(job)).await;

    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(
        body["error"],
        "'daily' isn't a cron schedule. Use five fields: minute, hour, day of month, month and day of week."
    );
}

#[tokio::test]
async fn run_a_job_now() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(&dir);
    post_sql(&app, "CREATE TABLE counts AS SELECT 1 AS n").await;
    let job = json!({
        "name": "count",
        "schedule": "0 * * * *",
        "sql": "INSERT INTO counts VALUES (2)"
    });
    call(&app, "POST", "/api/jobs", Some(job)).await;

    let (status, body) = call(&app, "POST", "/api/jobs/count/runs", None).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{body}");
    let id = body["id"].clone();

    let run = loop {
        let (_, body) = call(&app, "GET", "/api/jobs/count/runs", None).await;
        let run = body["runs"][0].clone();
        if run["status"] != "running" {
            break run;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    };
    assert_eq!(run["id"], id);
    assert_eq!(run["status"], "succeeded", "{run}");
    assert!(run["finished_at"].as_str().unwrap().ends_with('Z'));
    let (_, body) = post_sql(&app, "SELECT count(*) AS n FROM counts").await;
    assert_eq!(body["results"][0]["rows"], json!([[2]]));
}

#[tokio::test]
async fn jobs_need_a_token() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(&dir);

    let request = Request::get("/api/jobs").body(Body::empty()).unwrap();
    let response = app.router.oneshot(request).await.unwrap();

    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn without_an_address_it_moves_past_a_taken_port() {
    let first = listen(None).await.unwrap();
    let second = listen(None).await.unwrap();

    let ports = [first.local_addr().unwrap(), second.local_addr().unwrap()];
    assert_ne!(ports[0], ports[1]);
    assert!(ports.iter().all(|addr| addr.ip().is_loopback()));
}

#[tokio::test]
async fn adds_the_sample_tables_once() {
    let dir = tempfile::tempdir().unwrap();
    let app = app(&dir);

    for _ in 0..2 {
        let (status, _) = call(&app, "POST", "/api/samples", None).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
    }

    let (_, body) = post_sql(
        &app,
        "SELECT count(*) FROM samples.trips; SELECT count(*) FROM samples.customers; \
         SELECT count(*) FROM samples.orders",
    )
    .await;
    let counts: Vec<_> = (0..3).map(|i| &body["results"][i]["rows"][0][0]).collect();
    assert_eq!(counts, [240, 12, 60]);
}

#[tokio::test]
async fn adding_samples_needs_a_token() {
    let dir = tempfile::tempdir().unwrap();
    let request = Request::post("/api/samples").body(Body::empty()).unwrap();
    let response = app(&dir).router.oneshot(request).await.unwrap();

    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}
