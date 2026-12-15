mod common;

use std::fs;

use common::{error, minibricks, rows};

#[test]
fn queries_a_csv_file_by_path() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("trips.csv");
    fs::write(&path, "city,miles\nchicago,4\nurbana,2\nchicago,6\n").unwrap();

    let query = format!(
        "SELECT city, sum(miles) AS miles FROM '{}' GROUP BY city ORDER BY city",
        path.display()
    );
    let out = minibricks(&dir.path().join("warehouse"), &query);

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
fn reports_bad_sql_and_exits_nonzero() {
    let dir = tempfile::tempdir().unwrap();
    let out = minibricks(dir.path(), "SELEC 1");

    assert!(error(&out).starts_with("error: "));
}
