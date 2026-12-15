mod common;

use std::fs::File;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::{error, minibricks, rows};
use datafusion::arrow::datatypes::{DataType, Field, Schema};
use deltalake::protocol::SaveMode;
use minibricks::catalog::Store;
use minibricks::engine::Engine;

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_replace_in_the_cli_keeps_the_servers_insert() {
    let dir = tempfile::tempdir().unwrap();
    let server = Engine::open(dir.path()).unwrap();
    server
        .run("CREATE TABLE t AS SELECT 0 AS x", None)
        .await
        .unwrap();

    // Fails on the last row, well after the replace has emptied the table.
    let cli = spawn_cli(
        dir.path(),
        "CREATE OR REPLACE TABLE t AS SELECT value / (value - 3000000) AS x FROM range(1, 3000001)",
    );
    let replaced = dir
        .path()
        .join("main/default/t/_delta_log/00000000000000000002.json");
    let started = Instant::now();
    while !replaced.exists() {
        assert!(
            started.elapsed() < Duration::from_secs(30),
            "the replace never started"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    server.run("INSERT INTO t VALUES (1)", None).await.unwrap();

    let out = cli.wait_with_output().unwrap();
    assert!(error(&out).contains("Divide by zero"));
    let out = minibricks(dir.path(), "SELECT x FROM t ORDER BY x");
    assert_eq!(rows(&out), ["| x |", "| 0 |", "| 1 |"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn dropping_a_table_the_cli_is_writing_leaves_nothing_behind() {
    let dir = tempfile::tempdir().unwrap();
    let server = Engine::open(dir.path()).unwrap();
    server.run("CREATE TABLE t (x BIGINT)", None).await.unwrap();

    let cli = spawn_cli(
        dir.path(),
        "INSERT INTO t SELECT value FROM range(0, 5000000)",
    );
    std::thread::sleep(Duration::from_millis(300));
    server.run("DROP TABLE t", None).await.unwrap();

    cli.wait_with_output().unwrap();
    assert!(!dir.path().join("main/default/t").exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_write_waits_while_another_process_replaces_its_table() {
    let dir = tempfile::tempdir().unwrap();
    let server = Arc::new(Engine::open(dir.path()).unwrap());
    server.run("CREATE TABLE t (x BIGINT)", None).await.unwrap();

    // Stands in for another process partway through dropping and recreating t.
    let other = File::create(dir.path().join("minibricks.lock")).unwrap();
    other.lock().unwrap();
    let store = Store::open(dir.path()).unwrap();
    store.drop_table("main", "default", "t").unwrap();

    let insert = tokio::spawn({
        let server = server.clone();
        async move { server.run("INSERT INTO t VALUES (1)", None).await }
    });
    std::thread::sleep(Duration::from_millis(200));
    assert!(!insert.is_finished());

    let columns = Schema::new(vec![Field::new("x", DataType::Int64, true)]);
    store
        .create_table("main", "default", "t", &columns, SaveMode::ErrorIfExists)
        .await
        .unwrap();
    drop(other);

    insert.await.unwrap().unwrap();
    let out = minibricks(dir.path(), "SELECT x FROM t");
    assert_eq!(rows(&out), ["| x |", "| 1 |"]);
}

fn spawn_cli(warehouse: &Path, sql: &str) -> Child {
    Command::new(env!("CARGO_BIN_EXE_minibricks"))
        .args(["sql", sql, "--warehouse"])
        .arg(warehouse)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap()
}
