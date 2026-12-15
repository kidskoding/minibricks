mod common;

use std::process::{Command, Output};

use common::{error, minibricks, rows};

fn job(warehouse: &tempfile::TempDir, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_minibricks"))
        .arg("job")
        .args(args)
        .arg("--warehouse")
        .arg(warehouse.path())
        .output()
        .unwrap()
}

fn stdout(out: &Output) -> String {
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn run_a_job_now() {
    let dir = tempfile::tempdir().unwrap();
    rows(&minibricks(
        dir.path(),
        "CREATE TABLE counts AS SELECT 1 AS n",
    ));
    stdout(&job(
        &dir,
        &[
            "create",
            "count",
            "--schedule",
            "0 * * * *",
            "INSERT INTO counts VALUES (2); SELECT * FROM counts",
        ],
    ));

    stdout(&job(&dir, &["run", "count"]));

    let counts = rows(&minibricks(dir.path(), "SELECT count(*) AS n FROM counts"));
    assert_eq!(counts[1], "| 2 |");
    let runs = stdout(&job(&dir, &["runs", "count"]));
    let fields: Vec<_> = runs.trim_end().split('\t').collect();
    assert_eq!(fields[..2], ["1", "succeeded"]);
}

#[test]
fn a_failed_run_is_recorded() {
    let dir = tempfile::tempdir().unwrap();
    stdout(&job(
        &dir,
        &[
            "create",
            "broken",
            "--schedule",
            "0 * * * *",
            "SELECT * FROM missing",
        ],
    ));

    let err = error(&job(&dir, &["run", "broken"]));

    assert!(err.contains("missing"), "{err}");
    let runs = stdout(&job(&dir, &["runs", "broken"]));
    assert!(runs.contains("\tfailed\t"), "{runs}");
    assert!(runs.contains("missing"), "{runs}");
}

#[test]
fn list_pause_resume_and_delete() {
    let dir = tempfile::tempdir().unwrap();
    stdout(&job(
        &dir,
        &["create", "nightly", "--schedule", "0 2 * * *", "SELECT 1"],
    ));
    stdout(&job(
        &dir,
        &["create", "hourly", "--schedule", "0 * * * *", "SELECT 1"],
    ));

    assert_eq!(
        stdout(&job(&dir, &["list"])),
        "hourly\t0 * * * *\tactive\nnightly\t0 2 * * *\tactive\n"
    );

    stdout(&job(&dir, &["pause", "nightly"]));
    assert!(stdout(&job(&dir, &["list"])).contains("nightly\t0 2 * * *\tpaused"));
    stdout(&job(&dir, &["resume", "nightly"]));
    assert!(stdout(&job(&dir, &["list"])).contains("nightly\t0 2 * * *\tactive"));

    stdout(&job(&dir, &["delete", "nightly"]));
    assert_eq!(stdout(&job(&dir, &["list"])), "hourly\t0 * * * *\tactive\n");
}

#[test]
fn unknown_jobs_are_errors() {
    let dir = tempfile::tempdir().unwrap();

    for command in ["run", "runs", "pause", "resume", "delete"] {
        let err = error(&job(&dir, &[command, "nope"]));
        assert!(err.contains("no job named 'nope'"), "{command}: {err}");
    }
}

#[test]
fn create_rejects_a_bad_schedule() {
    let dir = tempfile::tempdir().unwrap();

    let err = error(&job(
        &dir,
        &["create", "daily", "--schedule", "daily", "SELECT 1"],
    ));

    assert!(err.contains("isn't a cron schedule"), "{err}");
}
