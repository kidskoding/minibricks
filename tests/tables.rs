mod common;

use std::fs;
use std::sync::Arc;

use common::{error, minibricks, rows};
use datafusion::arrow::datatypes::{DataType, Field, Schema};
use deltalake::protocol::SaveMode;
use minibricks::catalog::Store;
use minibricks::engine::Engine;

#[test]
fn keeps_tables_between_runs() {
    let dir = tempfile::tempdir().unwrap();

    let out = minibricks(
        dir.path(),
        "CREATE TABLE trips (city VARCHAR, miles BIGINT);
         INSERT INTO trips VALUES ('chicago', 4), ('urbana', 2)",
    );
    assert_eq!(rows(&out), ["| count |", "| 2     |"]);
    assert!(dir.path().join("main/default/trips/_delta_log").is_dir());

    let out = minibricks(dir.path(), "INSERT INTO trips VALUES ('chicago', 6)");
    rows(&out);

    let out = minibricks(
        dir.path(),
        "SELECT city, sum(miles) AS miles FROM trips GROUP BY city ORDER BY city",
    );
    assert_eq!(
        rows(&out),
        [
            "| city    | miles |",
            "| chicago | 10    |",
            "| urbana  | 2     |"
        ]
    );
}

#[test]
fn creates_a_table_from_a_query() {
    let dir = tempfile::tempdir().unwrap();

    let out = minibricks(
        dir.path(),
        "CREATE TABLE squares AS SELECT value AS n, value * value AS square FROM range(1, 4);
         SELECT * FROM squares ORDER BY n",
    );
    assert_eq!(
        rows(&out),
        [
            "| n | square |",
            "| 1 | 1      |",
            "| 2 | 4      |",
            "| 3 | 9      |"
        ]
    );
}

#[test]
fn a_table_made_from_a_query_takes_nulls() {
    let dir = tempfile::tempdir().unwrap();

    let out = minibricks(
        dir.path(),
        "CREATE TABLE t AS SELECT 1 AS id, 'a' AS name;
         INSERT INTO t VALUES (2, NULL);
         SELECT * FROM t ORDER BY id",
    );
    assert_eq!(
        rows(&out),
        [
            "| count |",
            "| 1     |",
            "| id | name |",
            "| 1  | a    |",
            "| 2  |      |"
        ]
    );

    let out = minibricks(
        dir.path(),
        "CREATE TABLE strict (id BIGINT NOT NULL); INSERT INTO strict VALUES (NULL)",
    );
    assert!(!out.status.success());
}

#[test]
fn creates_a_table_from_a_csv_with_whole_second_times() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("trips.csv");
    fs::write(&path, "id,started_at\n1,2026-12-01 07:01:00\n").unwrap();

    let query = format!(
        "CREATE TABLE trips AS SELECT * FROM '{}';
         SELECT id, started_at, arrow_typeof(started_at) AS type FROM trips",
        path.display()
    );
    let out = minibricks(&dir.path().join("warehouse"), &query);
    assert_eq!(
        rows(&out),
        [
            "| id | started_at          | type          |",
            "| 1  | 2026-12-01T07:01:00 | Timestamp(µs) |"
        ]
    );
}

#[test]
fn keeps_unsigned_values_that_overflow_signed_types() {
    let dir = tempfile::tempdir().unwrap();

    let out = minibricks(
        dir.path(),
        "CREATE TABLE t AS SELECT
           arrow_cast(4000000000, 'UInt32') AS u32,
           arrow_cast(18446744073709551615, 'UInt64') AS u64;
         SELECT * FROM t",
    );
    assert_eq!(
        rows(&out),
        [
            "| u32        | u64                  |",
            "| 4000000000 | 18446744073709551615 |"
        ]
    );
}

#[test]
fn create_respects_if_not_exists_and_or_replace() {
    let dir = tempfile::tempdir().unwrap();
    rows(&minibricks(dir.path(), "CREATE TABLE t AS SELECT 1 AS x"));

    let out = minibricks(dir.path(), "CREATE TABLE t (y INT)");
    assert!(error(&out).contains("table 'main.default.t' already exists"));

    let out = minibricks(
        dir.path(),
        "CREATE TABLE IF NOT EXISTS t (y INT); SELECT * FROM t",
    );
    assert_eq!(rows(&out), ["| x |", "| 1 |"]);

    let out = minibricks(
        dir.path(),
        "CREATE OR REPLACE TABLE t AS SELECT 'two' AS y; SELECT * FROM t",
    );
    assert_eq!(rows(&out), ["| y   |", "| two |"]);
}

#[test]
fn a_failed_create_as_leaves_no_table_behind() {
    let dir = tempfile::tempdir().unwrap();
    let fails = "AS SELECT value / (value - 2) AS x FROM range(1, 4)";

    let out = minibricks(dir.path(), &format!("CREATE TABLE t {fails}"));
    assert!(error(&out).contains("Divide by zero"));
    let out = minibricks(dir.path(), "SELECT * FROM t");
    assert!(error(&out).contains("table 'main.default.t' not found"));
    assert!(!dir.path().join("main/default/t").exists());

    rows(&minibricks(dir.path(), "CREATE TABLE t AS SELECT 1 AS x"));
    let out = minibricks(dir.path(), &format!("CREATE OR REPLACE TABLE t {fails}"));
    assert!(error(&out).contains("Divide by zero"));
    let out = minibricks(dir.path(), "SELECT * FROM t");
    assert_eq!(rows(&out), ["| x |", "| 1 |"]);
}

#[tokio::test]
async fn taking_back_a_create_leaves_a_later_change_alone() {
    let dir = tempfile::tempdir().unwrap();
    rows(&minibricks(dir.path(), "CREATE TABLE t AS SELECT 1 AS x"));
    let store = Store::open(dir.path()).unwrap();
    let columns = Schema::new(vec![Field::new("x", DataType::Int64, true)]);
    let created = store
        .create_table("main", "default", "t", &columns, SaveMode::Overwrite)
        .await
        .unwrap();

    rows(&minibricks(dir.path(), "INSERT INTO t VALUES (5)"));
    let undo = store
        .undo_create("main", "default", "t", created)
        .await
        .unwrap_err();
    assert!(undo.to_string().contains("changed in the meantime"));
    let out = minibricks(dir.path(), "SELECT * FROM t");
    assert_eq!(rows(&out), ["| x |", "| 5 |"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_replace_keeps_writes_made_alongside_it() {
    let dir = tempfile::tempdir().unwrap();
    let engine = Arc::new(Engine::open(dir.path()).unwrap());
    engine
        .run("CREATE TABLE t AS SELECT 0 AS x", None)
        .await
        .unwrap();

    let replace = tokio::spawn({
        let engine = engine.clone();
        async move {
            engine
                .run(
                    "CREATE OR REPLACE TABLE t AS SELECT value / (value - 2) AS x FROM range(1, 4)",
                    None,
                )
                .await
        }
    });
    let inserts: Vec<_> = (1..=20)
        .map(|i| {
            let engine = engine.clone();
            tokio::spawn(async move {
                engine
                    .run(&format!("INSERT INTO t VALUES ({i})"), None)
                    .await
            })
        })
        .collect();
    assert!(replace.await.unwrap().is_err());
    for insert in inserts {
        insert.await.unwrap().unwrap();
    }

    let out = engine
        .run("SELECT count(*) AS n FROM t", None)
        .await
        .unwrap();
    let batch = &out[0].as_ref().unwrap().batches[0];
    let n = batch
        .column(0)
        .as_any()
        .downcast_ref::<datafusion::arrow::array::Int64Array>()
        .unwrap()
        .value(0);
    assert_eq!(n, 21);
}

#[test]
fn drops_a_table_and_its_data() {
    let dir = tempfile::tempdir().unwrap();
    rows(&minibricks(dir.path(), "CREATE TABLE t AS SELECT 1 AS x"));

    rows(&minibricks(dir.path(), "DROP TABLE t"));
    assert!(!dir.path().join("main/default/t").exists());

    let out = minibricks(dir.path(), "DROP TABLE t");
    assert!(error(&out).contains("table 'main.default.t' doesn't exist"));
    rows(&minibricks(dir.path(), "DROP TABLE IF EXISTS t"));
}

#[test]
fn rejects_table_names_that_are_not_plain_identifiers() {
    let dir = tempfile::tempdir().unwrap();

    let out = minibricks(dir.path(), r#"CREATE TABLE "../outside" (x INT)"#);
    assert!(error(&out).contains("isn't a valid name"));
    assert!(!dir.path().join("main/outside").exists());
}
