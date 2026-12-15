use std::process::{Command, Output};

fn token(warehouse: &tempfile::TempDir, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_minibricks"))
        .arg("token")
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
fn create_prints_only_the_token() {
    let dir = tempfile::tempdir().unwrap();

    let out = stdout(&token(&dir, &["create", "laptop"]));

    let token = out.trim_end();
    assert!(token.starts_with("mbk_"), "{out}");
    assert!(!token.contains(char::is_whitespace));
}

#[test]
fn list_and_revoke() {
    let dir = tempfile::tempdir().unwrap();
    stdout(&token(&dir, &["create", "laptop"]));
    stdout(&token(&dir, &["create", "ci"]));

    let list = stdout(&token(&dir, &["list"]));
    let names: Vec<_> = list
        .lines()
        .map(|l| l.split('\t').next().unwrap())
        .collect();
    assert_eq!(names, ["ci", "laptop"]);
    assert!(list.contains("last used never"));

    stdout(&token(&dir, &["revoke", "ci"]));
    assert!(!stdout(&token(&dir, &["list"])).contains("ci"));

    let out = token(&dir, &["revoke", "ci"]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("no token named 'ci'"));
}
