use gloo_net::http::{Method, RequestBuilder};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::storage;

pub enum Error {
    /// The token is missing, revoked or wrong.
    Unauthorized,
    Failed(String),
}

#[derive(Clone, Deserialize)]
pub struct Column {
    pub name: String,
    #[serde(rename = "type")]
    pub data_type: String,
}

#[derive(Clone, Deserialize)]
pub struct ResultSet {
    pub columns: Vec<Column>,
    pub rows: Vec<Vec<Value>>,
    pub truncated: bool,
}

#[derive(Clone, Deserialize)]
pub struct Job {
    pub name: String,
    pub schedule: String,
    pub sql: String,
    pub paused: bool,
    pub created_at: String,
    pub next_run_at: Option<String>,
    pub last_run: Option<Run>,
}

#[derive(Clone, Deserialize)]
pub struct Run {
    pub status: String,
    pub error: Option<String>,
    pub started_at: String,
    pub finished_at: Option<String>,
}

impl Run {
    pub fn is_running(&self) -> bool {
        self.status == "running"
    }
}

/// Sends a request to the API with the saved token, and returns the JSON it
/// answers with, or `Null` when there's no body.
async fn call(method: Method, path: &str, body: Option<Value>) -> Result<Value, Error> {
    let token = storage::get(storage::TOKEN).unwrap_or_default();
    let request = RequestBuilder::new(path)
        .method(method)
        .header("authorization", &format!("Bearer {token}"));
    let request = match body {
        Some(body) => request.json(&body),
        None => request.build(),
    }
    .map_err(|e| Error::Failed(e.to_string()))?;
    let response = request
        .send()
        .await
        .map_err(|_| Error::Failed("Couldn't reach the minibricks server.".into()))?;
    if response.status() == 401 {
        return Err(Error::Unauthorized);
    }
    let body: Value = response.json().await.unwrap_or(Value::Null);
    if !response.ok() {
        return Err(Error::Failed(match body["error"].as_str() {
            Some(message) => message.to_owned(),
            None => format!("The server answered {}.", response.status()),
        }));
    }
    Ok(body)
}

fn parse<T: DeserializeOwned>(body: Value) -> Result<T, Error> {
    serde_json::from_value(body)
        .map_err(|_| Error::Failed("The server's answer didn't make sense.".into()))
}

fn job_path(name: &str) -> String {
    format!("/api/jobs/{}", js_sys::encode_uri_component(name))
}

/// Runs every statement in `query`. Statements that return no rows, like
/// `CREATE TABLE`, come back as `None`.
pub async fn sql(query: &str) -> Result<Vec<Option<ResultSet>>, Error> {
    #[derive(Deserialize)]
    struct Body {
        results: Vec<Option<ResultSet>>,
    }
    let body = call(Method::POST, "/api/sql", Some(json!({ "query": query }))).await?;
    parse::<Body>(body).map(|body| body.results)
}

/// Creates the `samples` tables, leaving any that already exist alone.
pub async fn add_samples() -> Result<(), Error> {
    call(Method::POST, "/api/samples", None).await.map(drop)
}

pub async fn jobs() -> Result<Vec<Job>, Error> {
    #[derive(Deserialize)]
    struct Body {
        jobs: Vec<Job>,
    }
    parse::<Body>(call(Method::GET, "/api/jobs", None).await?).map(|body| body.jobs)
}

pub async fn create_job(name: &str, schedule: &str, sql: &str) -> Result<Job, Error> {
    let body = json!({ "name": name, "schedule": schedule, "sql": sql });
    parse(call(Method::POST, "/api/jobs", Some(body)).await?)
}

pub async fn pause_job(name: &str, paused: bool) -> Result<Job, Error> {
    let body = json!({ "paused": paused });
    parse(call(Method::PATCH, &job_path(name), Some(body)).await?)
}

pub async fn delete_job(name: &str) -> Result<(), Error> {
    call(Method::DELETE, &job_path(name), None).await.map(drop)
}

pub async fn runs(name: &str) -> Result<Vec<Run>, Error> {
    #[derive(Deserialize)]
    struct Body {
        runs: Vec<Run>,
    }
    let path = format!("{}/runs?limit=10", job_path(name));
    parse::<Body>(call(Method::GET, &path, None).await?).map(|body| body.runs)
}

pub async fn start_run(name: &str) -> Result<Run, Error> {
    parse(call(Method::POST, &format!("{}/runs", job_path(name)), None).await?)
}
