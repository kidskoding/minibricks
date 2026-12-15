//! SQL that runs on a cron schedule while `minibricks serve` is up, with a
//! history of each run.

use std::collections::HashSet;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use chrono::{DateTime, Utc};
use croner::Cron;
use datafusion::common::{DataFusionError, Result, plan_err};
use datafusion::sql::parser::DFParser;
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::db::{self, check_label, db_err};
use crate::engine::Engine;

const MIGRATION: &str = "
    CREATE TABLE IF NOT EXISTS jobs (
        name TEXT PRIMARY KEY,
        schedule TEXT NOT NULL,
        sql TEXT NOT NULL,
        paused INTEGER NOT NULL DEFAULT 0,
        created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
    );
    CREATE TABLE IF NOT EXISTS job_runs (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        job TEXT NOT NULL REFERENCES jobs (name) ON DELETE CASCADE,
        status TEXT NOT NULL,
        error TEXT,
        started_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
        finished_at TEXT
    );
    CREATE INDEX IF NOT EXISTS job_runs_by_job ON job_runs (job, id);
";

/// Runs kept per job. Older ones are deleted as new ones start.
const KEPT_RUNS: i64 = 100;

/// How long the scheduler sleeps at most, so jobs added from the CLI are
/// picked up without a restart.
const POLL: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Job {
    pub name: String,
    pub schedule: String,
    pub sql: String,
    pub paused: bool,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    pub id: i64,
    pub status: Status,
    pub error: Option<String>,
    pub started_at: String,
    pub finished_at: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Running,
    Succeeded,
    Failed,
}

impl Status {
    pub fn as_str(self) -> &'static str {
        match self {
            Status::Running => "running",
            Status::Succeeded => "succeeded",
            Status::Failed => "failed",
        }
    }

    fn parse(s: &str) -> Self {
        match s {
            "running" => Status::Running,
            "succeeded" => Status::Succeeded,
            _ => Status::Failed,
        }
    }
}

#[derive(Debug)]
pub struct Jobs {
    db: Mutex<Connection>,
    /// Jobs with a run in progress in this process.
    running: Mutex<HashSet<String>>,
}

/// A job that's been claimed to run. There's at most one claim per job at a
/// time, and dropping it frees the job to run again.
#[derive(Debug)]
pub struct Claim {
    jobs: Arc<Jobs>,
    job: Job,
}

impl Jobs {
    pub fn open(root: &Path) -> Result<Self> {
        let db = db::open(root)?;
        db.execute_batch(MIGRATION).map_err(db_err)?;
        Ok(Self {
            db: Mutex::new(db),
            running: Mutex::default(),
        })
    }

    /// Claims the job to run, or returns None if it's already running.
    pub fn claim(self: &Arc<Self>, job: Job) -> Option<Claim> {
        let mut running = self.running.lock().unwrap_or_else(|e| e.into_inner());
        running.insert(job.name.clone()).then(|| Claim {
            jobs: self.clone(),
            job,
        })
    }

    /// Adds a job. The schedule is a five-field cron expression in UTC, and
    /// the SQL must parse, though the tables it uses needn't exist yet.
    pub fn create(&self, name: &str, schedule: &str, sql: &str) -> Result<()> {
        check_label("job", name)?;
        parse_schedule(schedule)?;
        if DFParser::parse_sql(sql)?.is_empty() {
            return plan_err!("the job's SQL is empty");
        }
        let inserted = self
            .db()?
            .execute(
                "INSERT OR IGNORE INTO jobs (name, schedule, sql) VALUES (?1, ?2, ?3)",
                [name, schedule, sql],
            )
            .map_err(db_err)?;
        if inserted == 0 {
            return plan_err!("a job named '{name}' already exists");
        }
        Ok(())
    }

    pub fn list(&self) -> Result<Vec<Job>> {
        let db = self.db()?;
        let mut statement = db
            .prepare("SELECT name, schedule, sql, paused, created_at FROM jobs ORDER BY name")
            .map_err(db_err)?;
        statement
            .query_map([], job)
            .and_then(|rows| rows.collect())
            .map_err(db_err)
    }

    pub fn get(&self, name: &str) -> Result<Option<Job>> {
        self.db()?
            .query_row(
                "SELECT name, schedule, sql, paused, created_at FROM jobs WHERE name = ?1",
                [name],
                job,
            )
            .optional()
            .map_err(db_err)
    }

    /// Deletes a job and its runs. Returns false if there was no such job.
    pub fn delete(&self, name: &str) -> Result<bool> {
        let deleted = self
            .db()?
            .execute("DELETE FROM jobs WHERE name = ?1", [name])
            .map_err(db_err)?;
        Ok(deleted > 0)
    }

    /// Pauses or resumes a job. Returns false if there was no such job.
    pub fn set_paused(&self, name: &str, paused: bool) -> Result<bool> {
        let updated = self
            .db()?
            .execute(
                "UPDATE jobs SET paused = ?2 WHERE name = ?1",
                params![name, paused],
            )
            .map_err(db_err)?;
        Ok(updated > 0)
    }

    /// The job's most recent runs, newest first.
    pub fn runs(&self, name: &str, limit: usize) -> Result<Vec<Run>> {
        let db = self.db()?;
        let mut statement = db
            .prepare(
                "SELECT id, status, error, started_at, finished_at FROM job_runs
                 WHERE job = ?1 ORDER BY id DESC LIMIT ?2",
            )
            .map_err(db_err)?;
        statement
            .query_map(params![name, limit as i64], run)
            .and_then(|rows| rows.collect())
            .map_err(db_err)
    }

    pub fn get_run(&self, id: i64) -> Result<Option<Run>> {
        self.db()?
            .query_row(
                "SELECT id, status, error, started_at, finished_at FROM job_runs WHERE id = ?1",
                [id],
                run,
            )
            .optional()
            .map_err(db_err)
    }

    /// Marks runs that never finished, because the process running them
    /// stopped, as failed.
    pub fn fail_unfinished_runs(&self) -> Result<()> {
        self.db()?
            .execute(
                "UPDATE job_runs SET status = 'failed', finished_at = CURRENT_TIMESTAMP,
                 error = 'minibricks stopped before the run finished'
                 WHERE status = 'running'",
                [],
            )
            .map_err(db_err)?;
        Ok(())
    }

    fn start_run(&self, name: &str) -> Result<i64> {
        let db = self.db()?;
        db.execute(
            "INSERT INTO job_runs (job, status) VALUES (?1, 'running')",
            [name],
        )
        .map_err(db_err)?;
        let id = db.last_insert_rowid();
        db.execute(
            "DELETE FROM job_runs WHERE job = ?1 AND id NOT IN (
                SELECT id FROM job_runs WHERE job = ?1 ORDER BY id DESC LIMIT ?2
            )",
            params![name, KEPT_RUNS],
        )
        .map_err(db_err)?;
        Ok(id)
    }

    fn finish_run(&self, id: i64, error: Option<&str>) -> Result<()> {
        let status = match error {
            Some(_) => Status::Failed,
            None => Status::Succeeded,
        };
        self.db()?
            .execute(
                "UPDATE job_runs SET status = ?2, error = ?3, finished_at = CURRENT_TIMESTAMP
                 WHERE id = ?1",
                params![id, status.as_str(), error],
            )
            .map_err(db_err)?;
        Ok(())
    }

    fn db(&self) -> Result<MutexGuard<'_, Connection>> {
        self.db
            .lock()
            .map_err(|_| DataFusionError::Execution("the jobs database lock is poisoned".into()))
    }
}

impl Job {
    /// When the job next runs after `after`, or None if it's paused.
    pub fn next_run(&self, after: DateTime<Utc>) -> Option<DateTime<Utc>> {
        if self.paused {
            return None;
        }
        parse_schedule(&self.schedule)
            .ok()?
            .find_next_occurrence(&after, false)
            .ok()
    }
}

fn job(row: &Row) -> rusqlite::Result<Job> {
    Ok(Job {
        name: row.get(0)?,
        schedule: row.get(1)?,
        sql: row.get(2)?,
        paused: row.get(3)?,
        created_at: row.get(4)?,
    })
}

fn run(row: &Row) -> rusqlite::Result<Run> {
    Ok(Run {
        id: row.get(0)?,
        status: Status::parse(&row.get::<_, String>(1)?),
        error: row.get(2)?,
        started_at: row.get(3)?,
        finished_at: row.get(4)?,
    })
}

fn parse_schedule(schedule: &str) -> Result<Cron> {
    // Five fields only, so a schedule means the same thing as in crontab.
    if schedule.split_whitespace().count() != 5 {
        return plan_err!(
            "'{schedule}' isn't a cron schedule. Use five fields: minute, hour, day of month, month and day of week."
        );
    }
    schedule
        .parse()
        .map_err(|e| DataFusionError::Plan(format!("'{schedule}' isn't a cron schedule: {e}")))
}

impl Claim {
    /// Runs the job and records the run. A failed run is recorded too, and
    /// its error is returned.
    pub async fn run(self, engine: &Engine) -> Result<()> {
        let id = self.jobs.start_run(&self.job.name)?;
        self.finish(id, engine).await
    }

    /// Starts the run in the background and returns its id once it's
    /// recorded.
    pub fn spawn(self, engine: Arc<Engine>) -> Result<i64> {
        let id = self.jobs.start_run(&self.job.name)?;
        tokio::spawn(async move {
            let name = self.job.name.clone();
            if let Err(e) = self.finish(id, &engine).await {
                eprintln!("job '{name}' failed: {e}");
            }
        });
        Ok(id)
    }

    async fn finish(self, id: i64, engine: &Engine) -> Result<()> {
        // A job keeps no rows, so each query stops at its first batch. Writes
        // like INSERT only send their batch once they're done.
        let result = engine.run(&self.job.sql, Some(0)).await;
        let error = result.as_ref().err().map(ToString::to_string);
        self.jobs.finish_run(id, error.as_deref())?;
        result.map(|_| ())
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        let mut running = self.jobs.running.lock().unwrap_or_else(|e| e.into_inner());
        running.remove(&self.job.name);
    }
}

/// Runs jobs on their schedules until the process stops. Runs that were due
/// while nothing was running aren't made up.
pub async fn schedule(engine: Arc<Engine>, jobs: Arc<Jobs>) {
    if let Err(e) = jobs.fail_unfinished_runs() {
        eprintln!("couldn't tidy up job runs: {e}");
    }
    let mut since = Utc::now();
    loop {
        let now = Utc::now();
        let wake = match jobs.list() {
            Ok(list) => {
                let mut wake = now + POLL;
                for job in list.into_iter().filter(|job| !job.paused) {
                    let Ok(cron) = parse_schedule(&job.schedule) else {
                        continue;
                    };
                    if due(&cron, since, now) {
                        start(&engine, &jobs, job);
                    }
                    if let Ok(next) = cron.find_next_occurrence(&now, false) {
                        wake = wake.min(next);
                    }
                }
                wake
            }
            Err(e) => {
                eprintln!("couldn't read jobs: {e}");
                now + POLL
            }
        };
        since = now;
        tokio::time::sleep((wake - Utc::now()).to_std().unwrap_or_default()).await;
    }
}

/// Whether the schedule fires in `(since, now]`.
fn due(cron: &Cron, since: DateTime<Utc>, now: DateTime<Utc>) -> bool {
    cron.find_next_occurrence(&since, false)
        .is_ok_and(|next| next <= now)
}

fn start(engine: &Arc<Engine>, jobs: &Arc<Jobs>, job: Job) {
    // A run that's still going when the job comes due again is left alone.
    if let Some(claim) = jobs.claim(job) {
        let name = claim.job.name.clone();
        if let Err(e) = claim.spawn(engine.clone()) {
            eprintln!("couldn't start job '{name}': {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(time: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(time).unwrap().to_utc()
    }

    #[test]
    fn a_schedule_is_due_once_per_window() {
        let hourly = parse_schedule("0 * * * *").unwrap();

        assert!(due(
            &hourly,
            at("2026-01-01T09:59:58Z"),
            at("2026-01-01T10:00:00Z")
        ));
        assert!(!due(
            &hourly,
            at("2026-01-01T10:00:00Z"),
            at("2026-01-01T10:00:02Z")
        ));
        assert!(!due(
            &hourly,
            at("2026-01-01T10:00:02Z"),
            at("2026-01-01T10:59:59Z")
        ));
    }

    #[test]
    fn schedules_have_five_fields() {
        assert!(parse_schedule("*/5 * * * *").is_ok());
        assert!(parse_schedule("0 0 * * * *").is_err());
        assert!(parse_schedule("every day").is_err());
        assert!(parse_schedule("61 * * * *").is_err());
    }

    #[test]
    fn create_checks_the_name_schedule_and_sql() {
        let dir = tempfile::tempdir().unwrap();
        let jobs = Jobs::open(dir.path()).unwrap();

        assert!(jobs.create("bad name", "0 * * * *", "SELECT 1").is_err());
        assert!(jobs.create("hourly", "hourly", "SELECT 1").is_err());
        assert!(jobs.create("hourly", "0 * * * *", "SELEC 1").is_err());
        assert!(jobs.create("hourly", "0 * * * *", "").is_err());
        jobs.create("hourly", "0 * * * *", "SELECT 1").unwrap();
        assert!(jobs.create("hourly", "0 * * * *", "SELECT 1").is_err());
    }

    #[test]
    fn keeps_the_latest_runs() {
        let dir = tempfile::tempdir().unwrap();
        let jobs = Jobs::open(dir.path()).unwrap();
        jobs.create("often", "* * * * *", "SELECT 1").unwrap();
        jobs.create("also", "* * * * *", "SELECT 1").unwrap();

        let mut last = 0;
        for _ in 0..KEPT_RUNS + 5 {
            last = jobs.start_run("often").unwrap();
            jobs.start_run("also").unwrap();
        }

        let runs = jobs.runs("often", 1000).unwrap();
        assert_eq!(runs.len(), KEPT_RUNS as usize);
        assert_eq!(runs[0].id, last);
    }

    #[test]
    fn a_job_is_claimed_once_at_a_time() {
        let dir = tempfile::tempdir().unwrap();
        let jobs = Arc::new(Jobs::open(dir.path()).unwrap());
        jobs.create("nightly", "0 2 * * *", "SELECT 1").unwrap();
        let job = jobs.get("nightly").unwrap().unwrap();

        let claim = jobs.claim(job.clone()).unwrap();
        assert!(jobs.claim(job.clone()).is_none());
        drop(claim);
        assert!(jobs.claim(job).is_some());
    }

    #[test]
    fn unfinished_runs_are_marked_failed() {
        let dir = tempfile::tempdir().unwrap();
        let jobs = Jobs::open(dir.path()).unwrap();
        jobs.create("nightly", "0 2 * * *", "SELECT 1").unwrap();
        jobs.start_run("nightly").unwrap();

        jobs.fail_unfinished_runs().unwrap();

        let run = &jobs.runs("nightly", 1).unwrap()[0];
        assert_eq!(run.status, Status::Failed);
        assert!(run.finished_at.is_some());
    }
}
