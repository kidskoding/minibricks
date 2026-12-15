use std::fs;
use std::process::{Command, Output};

fn minibricks(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_minibricks"))
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn queries_a_csv_file_by_path() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("trips.csv");
    fs::write(&path, "city,miles\nchicago,4\nurbana,2\nchicago,6\n").unwrap();

    let query = format!(
        "SELECT city, sum(miles) AS miles FROM '{}' GROUP BY city ORDER BY city",
        path.display()
    );
    let out = minibricks(&["sql", &query]);

    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8(out.stdout).unwrap();
    let rows: Vec<&str> = stdout.lines().filter(|l| l.starts_with("| ")).collect();
    assert_eq!(
        rows,
        [
            "| city    | miles |",
            "| chicago | 10    |",
            "| urbana  | 2     |"
        ]
    );
}

#[test]
fn reports_bad_sql_and_exits_nonzero() {
    let out = minibricks(&["sql", "SELEC 1"]);

    assert!(!out.status.success());
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert!(stderr.starts_with("error: "), "{stderr}");
}
