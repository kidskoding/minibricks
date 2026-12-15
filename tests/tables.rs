mod common;

use common::{error, minibricks, rows};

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
