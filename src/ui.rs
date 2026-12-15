//! The web UI. It's plain HTML, CSS and JavaScript compiled into the binary,
//! so there's no build step and nothing to install next to it.

use axum::Router;
use axum::http::header::{CONTENT_SECURITY_POLICY, CONTENT_TYPE, X_CONTENT_TYPE_OPTIONS};
use axum::response::IntoResponse;
use axum::routing::get;

const CSP: &str = "default-src 'self'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'";

pub fn routes<S: Clone + Send + Sync + 'static>() -> Router<S> {
    Router::new()
        .route(
            "/",
            get(|| asset("text/html", include_str!("../ui/index.html"))),
        )
        .route(
            "/app.css",
            get(|| asset("text/css", include_str!("../ui/app.css"))),
        )
        .route(
            "/app.js",
            get(|| asset("text/javascript", include_str!("../ui/app.js"))),
        )
        .route(
            "/favicon.svg",
            get(|| asset("image/svg+xml", include_str!("../ui/favicon.svg"))),
        )
}

async fn asset(content_type: &'static str, body: &'static str) -> impl IntoResponse {
    (
        [
            (CONTENT_TYPE, content_type),
            (CONTENT_SECURITY_POLICY, CSP),
            (X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        body,
    )
}
