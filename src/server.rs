use std::env;
use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::process::{Command, Stdio};
use std::sync::Arc;

use axum::extract::{FromRef, Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use datafusion::arrow::array::ArrayRef;
use datafusion::arrow::compute::cast;
use datafusion::arrow::datatypes::{DataType, Field, Schema};
use datafusion::arrow::json::writer::{JsonArray, WriterBuilder};
use datafusion::arrow::record_batch::RecordBatch;
use datafusion::error::DataFusionError;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use tokio::net::TcpListener;

use crate::engine::{Engine, Output};
use crate::jobs::Jobs;
use crate::tokens::Tokens;

mod job_routes;

/// The most rows one query sends back. The UI shows a sample, not a whole
/// table, and this keeps a stray `SELECT *` from filling the server's memory.
pub const MAX_ROWS: usize = 10_000;

/// Serves the API and web UI, and runs scheduled jobs, until Ctrl-C.
pub async fn serve(
    engine: Engine,
    tokens: Tokens,
    jobs: Jobs,
    addr: Option<SocketAddr>,
    open_browser: bool,
) -> io::Result<()> {
    let listener = listen(addr).await?;
    let token = tokens.start_session().map_err(io::Error::other)?;
    let link = sign_in_link(listener.local_addr()?, &token);
    eprintln!("minibricks is running. Open this link to sign in:\n\n    {link}\n");
    if open_browser {
        open(&link);
    }
    let engine = Arc::new(engine);
    let jobs = Arc::new(jobs);
    tokio::spawn(crate::jobs::schedule(engine.clone(), jobs.clone()));
    axum::serve(listener, router(engine, Arc::new(tokens), jobs))
        .with_graceful_shutdown(async {
            tokio::signal::ctrl_c().await.ok();
        })
        .await
}

/// Listens on `addr`, or without one, on the first free port on localhost
/// from 8080 up, so a second server or another app on 8080 isn't an error.
pub async fn listen(addr: Option<SocketAddr>) -> io::Result<TcpListener> {
    if let Some(addr) = addr {
        return TcpListener::bind(addr).await;
    }
    for port in 8080..8100 {
        match TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await {
            Err(e) if e.kind() == io::ErrorKind::AddrInUse => continue,
            result => return result,
        }
    }
    TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await
}

/// Opens `link` in the default browser. It's only a convenience, since the
/// link is printed too, so a failure is ignored.
fn open(link: &str) {
    // Without a display, xdg-open would fall back to a browser in the terminal.
    let display = env::var_os("DISPLAY").is_some() || env::var_os("WAYLAND_DISPLAY").is_some();
    let opener = if cfg!(target_os = "macos") {
        "open"
    } else if display {
        "xdg-open"
    } else {
        return;
    };
    let opened = Command::new(opener)
        .arg(link)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    if let Ok(mut child) = opened {
        std::thread::spawn(move || child.wait());
    }
}

/// A link to the web UI that signs in with `token`. The token goes in the
/// fragment, which browsers never send to the server or put in a Referer.
pub fn sign_in_link(addr: SocketAddr, token: &str) -> String {
    let host = if addr.ip().is_unspecified() {
        format!("localhost:{}", addr.port())
    } else {
        addr.to_string()
    };
    format!("http://{host}/#token={token}")
}

/// The API routes but `/api/health` need a token in an
/// `Authorization: Bearer` header. The web UI's files don't, since the UI asks
/// for the token itself.
pub fn router(engine: Arc<Engine>, tokens: Arc<Tokens>, jobs: Arc<Jobs>) -> Router {
    Router::new()
        .route("/api/sql", post(sql))
        .route("/api/samples", post(add_samples))
        .merge(job_routes::routes())
        .route_layer(middleware::from_fn_with_state(tokens, require_token))
        .route("/api/health", get(|| async { "ok" }))
        .merge(crate::ui::routes())
        .with_state(AppState { engine, jobs })
}

#[derive(Clone)]
struct AppState {
    engine: Arc<Engine>,
    jobs: Arc<Jobs>,
}

impl FromRef<AppState> for Arc<Engine> {
    fn from_ref(state: &AppState) -> Self {
        state.engine.clone()
    }
}

impl FromRef<AppState> for Arc<Jobs> {
    fn from_ref(state: &AppState) -> Self {
        state.jobs.clone()
    }
}

async fn require_token(
    State(tokens): State<Arc<Tokens>>,
    request: Request,
    next: Next,
) -> Result<Response, ApiError> {
    let Some(token) = bearer_token(request.headers()) else {
        return Err(ApiError::unauthorized(
            "send a token in an `Authorization: Bearer` header",
        ));
    };
    if !tokens.verify(token)? {
        return Err(ApiError::unauthorized("that token isn't valid"));
    }
    Ok(next.run(request).await)
}

fn bearer_token(headers: &HeaderMap) -> Option<&str> {
    let value = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let (scheme, token) = value.split_once(' ')?;
    scheme.eq_ignore_ascii_case("bearer").then(|| token.trim())
}

#[derive(Deserialize)]
struct SqlRequest {
    query: String,
}

#[derive(Serialize)]
struct SqlResponse {
    /// One entry per statement. Statements that return no rows, like
    /// `CREATE TABLE`, are null.
    results: Vec<Option<ResultSet>>,
}

#[derive(Serialize)]
struct ResultSet {
    columns: Vec<Column>,
    rows: Vec<Vec<Value>>,
    truncated: bool,
}

#[derive(Serialize)]
struct Column {
    name: String,
    #[serde(rename = "type")]
    data_type: String,
}

async fn sql(
    State(engine): State<Arc<Engine>>,
    Json(request): Json<SqlRequest>,
) -> Result<Json<SqlResponse>, ApiError> {
    let results = engine
        .run(&request.query, Some(MAX_ROWS))
        .await?
        .into_iter()
        .map(|output| output.map(result_set).transpose())
        .collect::<Result<_, _>>()?;
    Ok(Json(SqlResponse { results }))
}

async fn add_samples(State(engine): State<Arc<Engine>>) -> Result<StatusCode, ApiError> {
    crate::samples::add(&engine).await?;
    Ok(StatusCode::NO_CONTENT)
}

fn result_set(output: Output) -> Result<ResultSet, ApiError> {
    let columns = output
        .schema
        .fields()
        .iter()
        .map(|field| Column {
            name: field.name().clone(),
            data_type: field.data_type().to_string(),
        })
        .collect();

    let mut rows = Vec::new();
    for batch in &output.batches {
        let mut batch_rows = vec![Vec::with_capacity(batch.num_columns()); batch.num_rows()];
        for column in batch.columns() {
            for (row, value) in batch_rows.iter_mut().zip(column_values(column)?) {
                row.push(value);
            }
        }
        rows.extend(batch_rows);
    }

    Ok(ResultSet {
        columns,
        rows,
        truncated: output.truncated,
    })
}

/// Encodes one column as JSON values. Each column goes through the JSON
/// writer on its own because the writer makes objects keyed by column name,
/// and a query can return two columns with the same name.
fn column_values(column: &ArrayRef) -> Result<Vec<Value>, ApiError> {
    if column.is_empty() {
        return Ok(Vec::new());
    }
    // A decimal as a JSON number would be read back as a float, turning 12.50
    // into 12.5 and rounding big values, so decimals are sent as strings.
    let column = match column.data_type() {
        DataType::Decimal32(..)
        | DataType::Decimal64(..)
        | DataType::Decimal128(..)
        | DataType::Decimal256(..) => &cast(column, &DataType::Utf8)?,
        _ => column,
    };
    let field = Field::new("v", column.data_type().clone(), true);
    let batch = RecordBatch::try_new(Arc::new(Schema::new(vec![field])), vec![column.clone()])?;
    let mut writer = WriterBuilder::new()
        .with_explicit_nulls(true)
        .build::<_, JsonArray>(Vec::new());
    writer.write(&batch)?;
    writer.finish()?;
    let objects: Vec<Map<String, Value>> = serde_json::from_slice(&writer.into_inner())?;
    Ok(objects
        .into_iter()
        .map(|mut object| object.remove("v").unwrap_or(Value::Null))
        .collect())
}

struct ApiError {
    status: StatusCode,
    message: String,
}

impl ApiError {
    fn unauthorized(message: &str) -> Self {
        Self {
            status: StatusCode::UNAUTHORIZED,
            message: message.to_owned(),
        }
    }

    fn bad_request(message: String) -> Self {
        Self {
            status: StatusCode::BAD_REQUEST,
            message,
        }
    }

    fn not_found(message: String) -> Self {
        Self {
            status: StatusCode::NOT_FOUND,
            message,
        }
    }

    fn conflict(message: String) -> Self {
        Self {
            status: StatusCode::CONFLICT,
            message,
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let body = Json(serde_json::json!({ "error": self.message }));
        let mut response = (self.status, body).into_response();
        if self.status == StatusCode::UNAUTHORIZED {
            response
                .headers_mut()
                .insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
        }
        response
    }
}

impl From<DataFusionError> for ApiError {
    fn from(e: DataFusionError) -> Self {
        let status = match e.find_root() {
            DataFusionError::SQL(..)
            | DataFusionError::Plan(_)
            | DataFusionError::SchemaError(..)
            | DataFusionError::NotImplemented(_) => StatusCode::BAD_REQUEST,
            _ => StatusCode::INTERNAL_SERVER_ERROR,
        };
        Self {
            status,
            message: e.to_string(),
        }
    }
}

impl From<datafusion::arrow::error::ArrowError> for ApiError {
    fn from(e: datafusion::arrow::error::ArrowError) -> Self {
        DataFusionError::from(e).into()
    }
}

impl From<serde_json::Error> for ApiError {
    fn from(e: serde_json::Error) -> Self {
        DataFusionError::External(Box::new(e)).into()
    }
}
