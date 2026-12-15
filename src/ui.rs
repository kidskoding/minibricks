//! The web UI. It's a Leptos app in `ui/` that build.rs compiles to
//! WebAssembly, and every file it needs is compiled into the binary.

use std::sync::LazyLock;

use axum::Router;
use axum::http::header::{
    CACHE_CONTROL, CONTENT_SECURITY_POLICY, CONTENT_TYPE, ETAG, IF_NONE_MATCH,
    X_CONTENT_TYPE_OPTIONS,
};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use sha2::{Digest, Sha256};

const CSP: &str = "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; \
                   base-uri 'none'; form-action 'self'; frame-ancestors 'none'";

macro_rules! built {
    ($file:literal) => {
        include_bytes!(concat!(env!("OUT_DIR"), "/ui/", $file))
    };
}

const ASSETS: [(&str, &str, &[u8]); 6] = [
    ("/", "text/html", include_bytes!("../ui/index.html")),
    ("/app.css", "text/css", include_bytes!("../ui/app.css")),
    (
        "/favicon.svg",
        "image/svg+xml",
        include_bytes!("../ui/favicon.svg"),
    ),
    (
        "/main.js",
        "text/javascript",
        include_bytes!("../ui/main.js"),
    ),
    ("/ui.js", "text/javascript", built!("ui.js")),
    ("/ui_bg.wasm", "application/wasm", built!("ui_bg.wasm")),
];

/// One tag for the whole UI. After an upgrade the browser fetches every file
/// again, so a new page never runs with an old stylesheet or module.
static UI_TAG: LazyLock<String> = LazyLock::new(|| {
    let mut hash = Sha256::new();
    for (_, _, body) in ASSETS {
        hash.update(body);
    }
    format!("\"{}\"", hex::encode(&hash.finalize()[..8]))
});

pub fn routes<S: Clone + Send + Sync + 'static>() -> Router<S> {
    ASSETS
        .into_iter()
        .fold(Router::new(), |router, (path, content_type, body)| {
            router.route(
                path,
                get(move |request: HeaderMap| asset(request, content_type, body)),
            )
        })
}

async fn asset(request: HeaderMap, content_type: &'static str, body: &'static [u8]) -> Response {
    let tag = UI_TAG.as_str();
    // no-cache still stores the file, but the browser checks the tag first.
    let headers = [
        (CONTENT_TYPE, content_type),
        (CACHE_CONTROL, "no-cache"),
        (ETAG, tag),
        (CONTENT_SECURITY_POLICY, CSP),
        (X_CONTENT_TYPE_OPTIONS, "nosniff"),
    ];
    let unchanged = request
        .get(IF_NONE_MATCH)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| {
            value.split(',').map(str::trim).any(|t| {
                // GET compares tags weakly, so a W/ prefix still matches.
                t == "*" || t.strip_prefix("W/").unwrap_or(t) == tag
            })
        });
    if unchanged {
        return (StatusCode::NOT_MODIFIED, headers).into_response();
    }
    (headers, body).into_response()
}
