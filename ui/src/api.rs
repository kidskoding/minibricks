use gloo_net::http::Request;
use serde::Deserialize;
use serde_json::Value;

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

#[derive(Deserialize)]
struct SqlResponse {
    results: Vec<Option<ResultSet>>,
}

/// Runs every statement in `query`. Statements that return no rows, like
/// `CREATE TABLE`, come back as `None`.
pub async fn sql(query: &str) -> Result<Vec<Option<ResultSet>>, Error> {
    let token = storage::get(storage::TOKEN).unwrap_or_default();
    let response = Request::post("/api/sql")
        .header("authorization", &format!("Bearer {token}"))
        .json(&serde_json::json!({ "query": query }))
        .map_err(|e| Error::Failed(e.to_string()))?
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
    serde_json::from_value::<SqlResponse>(body)
        .map(|body| body.results)
        .map_err(|_| Error::Failed("The server's answer didn't make sense.".into()))
}
