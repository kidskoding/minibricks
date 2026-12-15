mod common;

use common::{error, minibricks, rows};

#[test]
fn tables_go_in_main_default_unless_named() {
    let dir = tempfile::tempdir().unwrap();

    let out = minibricks(
        dir.path(),
        "CREATE TABLE a AS SELECT 1 AS x;
         SELECT * FROM main.default.a",
    );
    assert_eq!(rows(&out), ["| x |", "| 1 |"]);
    assert!(dir.path().join("minibricks.db").is_file());
    assert!(dir.path().join("main/default/a/_delta_log").is_dir());
}

#[test]
fn creates_catalogs_and_schemas() {
    let dir = tempfile::tempdir().unwrap();

    rows(&minibricks(
        dir.path(),
        "CREATE DATABASE lab;
         CREATE SCHEMA lab.raw;
         CREATE SCHEMA sales;
         CREATE TABLE lab.raw.events AS SELECT 'click' AS kind;
         CREATE TABLE sales.orders AS SELECT 7 AS id",
    ));

    let out = minibricks(
        dir.path(),
        "SELECT table_catalog, table_schema, table_name
         FROM information_schema.tables
         WHERE table_schema != 'information_schema'
         ORDER BY 1, 2, 3",
    );
    assert_eq!(
        rows(&out),
        [
            "| table_catalog | table_schema | table_name |",
            "| lab           | raw          | events     |",
            "| main          | sales        | orders     |"
        ]
    );
    assert!(dir.path().join("lab/raw/events/_delta_log").is_dir());
}

#[test]
fn needs_the_catalog_and_schema_to_exist() {
    let dir = tempfile::tempdir().unwrap();

    let out = minibricks(dir.path(), "CREATE SCHEMA nowhere.raw");
    assert!(error(&out).contains("catalog 'nowhere' doesn't exist"));

    let out = minibricks(dir.path(), "CREATE TABLE nowhere.t (x INT)");
    assert!(error(&out).contains("schema 'main.nowhere' doesn't exist"));
}

#[test]
fn drops_a_schema_only_when_empty_or_with_cascade() {
    let dir = tempfile::tempdir().unwrap();
    rows(&minibricks(
        dir.path(),
        "CREATE SCHEMA sales; CREATE TABLE sales.orders AS SELECT 1 AS id",
    ));

    let out = minibricks(dir.path(), "DROP SCHEMA sales");
    assert!(error(&out).contains("still has tables"));

    rows(&minibricks(dir.path(), "DROP SCHEMA sales CASCADE"));
    assert!(!dir.path().join("main/sales").exists());
    let out = minibricks(dir.path(), "SELECT * FROM sales.orders");
    assert!(error(&out).contains("not found"));

    let out = minibricks(dir.path(), "DROP SCHEMA default");
    assert!(error(&out).contains("can't be dropped"));
}
