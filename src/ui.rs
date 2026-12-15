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

/// Each file's tag is a hash of its bytes, so after an upgrade the browser
/// fetches again exactly the files that changed.
static TAGS: LazyLock<[String; 6]> = LazyLock::new(|| {
    ASSETS.map(|(_, _, body)| format!("\"{}\"", hex::encode(&Sha256::digest(body)[..8])))
});

pub fn routes<S: Clone + Send + Sync + 'static>() -> Router<S> {
    ASSETS.into_iter().zip(TAGS.iter()).fold(
        Router::new(),
        |router, ((path, content_type, body), tag)| {
            router.route(
                path,
                get(move |request: HeaderMap| asset(request, content_type, body, tag)),
            )
        },
    )
}

async fn asset(
    request: HeaderMap,
    content_type: &'static str,
    body: &'static [u8],
    tag: &'static str,
) -> Response {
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
