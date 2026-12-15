use std::path::Path;
use std::process::{Command, Output};

pub fn minibricks(warehouse: &Path, query: &str) -> Output {
    Command::new(env!("CARGO_BIN_EXE_minibricks"))
        .args(["sql", query, "--warehouse"])
        .arg(warehouse)
        .output()
        .unwrap()
}

/// The header and data rows of the tables printed on success.
pub fn rows(out: &Output) -> Vec<String> {
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|l| l.starts_with("| "))
        .map(String::from)
        .collect()
}

pub fn error(out: &Output) -> String {
    assert!(!out.status.success());
    String::from_utf8_lossy(&out.stderr).into_owned()
}
