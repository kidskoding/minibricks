//! `/api/jobs`: list, create, change and run scheduled jobs.

use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Json, Router};
use chrono::Utc;
use datafusion::error::DataFusionError;
use serde::{Deserialize, Serialize};

use super::{ApiError, AppState};
use crate::engine::Engine;
use crate::jobs::{Job, Jobs, Run};

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/jobs", get(list).post(create))
        .route("/api/jobs/{name}", get(show).patch(update).delete(delete))
        .route("/api/jobs/{name}/runs", get(runs).post(start))
}

#[derive(Serialize)]
struct JobBody {
    name: String,
    schedule: String,
    sql: String,
    paused: bool,
    created_at: String,
    /// Null while the job is paused.
    next_run_at: Option<String>,
    last_run: Option<RunBody>,
}

#[derive(Serialize)]
struct RunBody {
    id: i64,
    status: &'static str,
    error: Option<String>,
    started_at: String,
    finished_at: Option<String>,
}

impl From<Run> for RunBody {
    fn from(run: Run) -> Self {
        Self {
            id: run.id,
            status: run.status.as_str(),
            error: run.error,
            started_at: utc(&run.started_at),
            finished_at: run.finished_at.as_deref().map(utc),
        }
    }
}

/// SQLite keeps times as `2026-01-01 02:00:00` in UTC. The API sends them as
/// RFC 3339 so a browser reads them as UTC, not local time.
fn utc(time: &str) -> String {
    format!("{}Z", time.replacen(' ', "T", 1))
}

fn job_body(jobs: &Jobs, job: Job) -> Result<JobBody, ApiError> {
    let last_run = jobs.runs(&job.name, 1)?.pop().map(RunBody::from);
    Ok(JobBody {
        next_run_at: job
            .next_run(Utc::now())
            .map(|at| at.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)),
        created_at: utc(&job.created_at),
        name: job.name,
        schedule: job.schedule,
        sql: job.sql,
        paused: job.paused,
        last_run,
    })
}

fn find(jobs: &Jobs, name: &str) -> Result<Job, ApiError> {
    jobs.get(name)?
        .ok_or_else(|| ApiError::not_found(format!("there's no job named '{name}'")))
}

#[derive(Serialize)]
struct JobList {
    jobs: Vec<JobBody>,
}

async fn list(State(jobs): State<Arc<Jobs>>) -> Result<Json<JobList>, ApiError> {
    let jobs = jobs
        .list()?
        .into_iter()
        .map(|job| job_body(&jobs, job))
        .collect::<Result<_, _>>()?;
    Ok(Json(JobList { jobs }))
}

#[derive(Deserialize)]
struct NewJob {
    name: String,
    schedule: String,
    sql: String,
}

async fn create(
    State(jobs): State<Arc<Jobs>>,
    Json(new): Json<NewJob>,
) -> Result<(StatusCode, Json<JobBody>), ApiError> {
    if let Err(e) = jobs.create(&new.name, &new.schedule, &new.sql) {
        // Checking for the name after the insert fails, not before, means two
        // requests racing to create the same job still get a conflict.
        return Err(match e {
            DataFusionError::Plan(_) if jobs.get(&new.name)?.is_some() => {
                ApiError::conflict(format!("a job named '{}' already exists", new.name))
            }
            // Our own messages about the name or schedule read better without
            // DataFusion's "Error during planning" in front.
            DataFusionError::Plan(message) => ApiError::bad_request(message),
            e => e.into(),
        });
    }
    let job = find(&jobs, &new.name)?;
    Ok((StatusCode::CREATED, Json(job_body(&jobs, job)?)))
}

async fn show(
    State(jobs): State<Arc<Jobs>>,
    Path(name): Path<String>,
) -> Result<Json<JobBody>, ApiError> {
    let job = find(&jobs, &name)?;
    Ok(Json(job_body(&jobs, job)?))
}

#[derive(Deserialize)]
struct JobChange {
    paused: bool,
}

async fn update(
    State(jobs): State<Arc<Jobs>>,
    Path(name): Path<String>,
    Json(change): Json<JobChange>,
) -> Result<Json<JobBody>, ApiError> {
    if !jobs.set_paused(&name, change.paused)? {
        return Err(ApiError::not_found(format!(
            "there's no job named '{name}'"
        )));
    }
    let job = find(&jobs, &name)?;
    Ok(Json(job_body(&jobs, job)?))
}

async fn delete(
    State(jobs): State<Arc<Jobs>>,
    Path(name): Path<String>,
) -> Result<StatusCode, ApiError> {
    if !jobs.delete(&name)? {
        return Err(ApiError::not_found(format!(
            "there's no job named '{name}'"
        )));
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct RunsQuery {
    limit: Option<usize>,
}

#[derive(Serialize)]
struct RunList {
    runs: Vec<RunBody>,
}

async fn runs(
    State(jobs): State<Arc<Jobs>>,
    Path(name): Path<String>,
    Query(query): Query<RunsQuery>,
) -> Result<Json<RunList>, ApiError> {
    find(&jobs, &name)?;
    let limit = query.limit.unwrap_or(20).min(100);
    let runs = jobs.runs(&name, limit)?.into_iter().map(RunBody::from);
    Ok(Json(RunList {
        runs: runs.collect(),
    }))
}

/// Starts a run now and answers right away with the run, which is still
/// `running`. Poll the job or its runs to see how it ends.
async fn start(
    State(jobs): State<Arc<Jobs>>,
    State(engine): State<Arc<Engine>>,
    Path(name): Path<String>,
) -> Result<(StatusCode, Json<RunBody>), ApiError> {
    let job = find(&jobs, &name)?;
    let Some(claim) = jobs.claim(job) else {
        return Err(ApiError::conflict(format!(
            "job '{name}' is already running"
        )));
    };
    let id = claim.spawn(engine)?;
    // Only a delete of the job removes the run this quickly.
    let run = jobs
        .get_run(id)?
        .ok_or_else(|| ApiError::not_found(format!("job '{name}' was deleted")))?;
    Ok((StatusCode::ACCEPTED, Json(run.into())))
}
