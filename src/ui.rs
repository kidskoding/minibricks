//! The web UI. It's a Leptos app in `ui/` that build.rs compiles to
//! WebAssembly, and every file it needs is compiled into the binary.

use axum::Router;
use axum::http::header::{CONTENT_SECURITY_POLICY, CONTENT_TYPE, X_CONTENT_TYPE_OPTIONS};
use axum::response::IntoResponse;
use axum::routing::get;

const CSP: &str = "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; \
                   base-uri 'none'; form-action 'self'; frame-ancestors 'none'";

macro_rules! built {
    ($file:literal) => {
        include_bytes!(concat!(env!("OUT_DIR"), "/ui/", $file))
    };
}

pub fn routes<S: Clone + Send + Sync + 'static>() -> Router<S> {
    Router::new()
        .route(
            "/",
            get(|| asset("text/html", include_bytes!("../ui/index.html"))),
        )
        .route(
            "/app.css",
            get(|| asset("text/css", include_bytes!("../ui/app.css"))),
        )
        .route(
            "/favicon.svg",
            get(|| asset("image/svg+xml", include_bytes!("../ui/favicon.svg"))),
        )
        .route(
            "/main.js",
            get(|| asset("text/javascript", include_bytes!("../ui/main.js"))),
        )
        .route("/ui.js", get(|| asset("text/javascript", built!("ui.js"))))
        .route(
            "/ui_bg.wasm",
            get(|| asset("application/wasm", built!("ui_bg.wasm"))),
        )
}

async fn asset(content_type: &'static str, body: &'static [u8]) -> impl IntoResponse {
    (
        [
            (CONTENT_TYPE, content_type),
            (CONTENT_SECURITY_POLICY, CSP),
            (X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        body,
    )
}
