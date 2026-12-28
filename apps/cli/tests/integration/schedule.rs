use std::path::Path;
use std::process::{Command, Output, Stdio};

use rusqlite::Connection;
use tempfile::TempDir;

fn dbu(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_dbu"))
        .arg("--json")
        .args(args)
        .current_dir(dir)
        .env("DBU_DATA_DIR", dir.join("data"))
        .env("XDG_CONFIG_HOME", dir.join("config"))
        .env_remove("RUST_LOG")
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

fn check(output: &Output, code: i32) -> serde_json::Value {
    assert_eq!(output.status.code(), Some(code), "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}

fn history(dir: &Path) -> Connection {
    Connection::open(dir.join("data/history.sqlite3")).unwrap()
}

fn workspace() -> TempDir {
    let dir = TempDir::new().unwrap();
    let source = dir.path().join("app.db");
    Connection::open(&source)
        .unwrap()
        .execute_batch("CREATE TABLE notes (id INTEGER PRIMARY KEY); INSERT INTO notes VALUES (1);")
        .unwrap();
    check(&dbu(dir.path(), &["schedule", "list"]), 0);
    history(dir.path())
        .execute(
            "INSERT INTO file_profiles (name, path) VALUES ('local', ?1)",
            [source.to_str().unwrap()],
        )
        .unwrap();
    dir
}

fn add(dir: &Path, name: &str) {
    let args = [
        "schedule",
        "add",
        name,
        "local",
        "--at",
        "02:30",
        "--timezone",
        "UTC",
        "-o",
        "out",
    ];
    check(&dbu(dir, &args), 0);
}

fn make_due(dir: &Path) {
    history(dir)
        .execute(
            "UPDATE schedules SET next_run_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-1 minute')",
            [],
        )
        .unwrap();
}

#[test]
fn a_due_schedule_runs_once_without_a_terminal_and_shows_the_result() {
    let dir = workspace();
    add(dir.path(), "noite");
    assert_eq!(
        check(&dbu(dir.path(), &["schedule", "run"]), 0)["executed"],
        0
    );
    make_due(dir.path());

    assert_eq!(
        check(&dbu(dir.path(), &["schedule", "run"]), 0)["executed"],
        1
    );
    assert_eq!(
        check(&dbu(dir.path(), &["schedule", "run"]), 0)["executed"],
        0
    );

    let copies = std::fs::read_dir(dir.path().join("out"))
        .unwrap()
        .filter(|entry| {
            let name = entry.as_ref().unwrap().file_name();
            Path::new(&name).extension().is_some_and(|e| e == "sqlite3")
        })
        .count();
    assert_eq!(copies, 1);
    let listed = check(&dbu(dir.path(), &["schedule", "list"]), 0);
    assert_eq!(listed["schedules"][0]["last_status"], "succeeded");
    assert_eq!(listed["schedules"][0]["days"].as_array().unwrap().len(), 7);
}

#[test]
fn a_paused_schedule_does_not_run_and_a_failure_is_traceable() {
    let dir = workspace();
    add(dir.path(), "noite");
    check(&dbu(dir.path(), &["schedule", "pause", "noite"]), 0);
    make_due(dir.path());
    assert_eq!(
        check(&dbu(dir.path(), &["schedule", "run"]), 0)["executed"],
        0
    );

    check(&dbu(dir.path(), &["schedule", "resume", "noite"]), 0);
    make_due(dir.path());
    history(dir.path())
        .execute("DELETE FROM file_profiles", [])
        .unwrap();
    check(&dbu(dir.path(), &["schedule", "run"]), 1);

    let runs = check(&dbu(dir.path(), &["schedule", "runs", "noite"]), 0);
    assert_eq!(runs["runs"].as_array().unwrap().len(), 1);
    assert_eq!(runs["runs"][0]["status"], "failed");
    assert_eq!(runs["runs"][0]["error_code"], "invalid_input");

    check(&dbu(dir.path(), &["schedule", "remove", "noite"]), 12);
    check(&dbu(dir.path(), &["schedule", "remove", "noite", "-y"]), 0);
    check(&dbu(dir.path(), &["schedule", "remove", "noite", "-y"]), 2);
}

#[test]
fn a_connection_without_a_saved_password_cannot_be_scheduled() {
    let dir = workspace();
    let profile = [
        "connection",
        "add",
        "prod",
        "-d",
        "app",
        "-u",
        "backup",
        "--no-test",
    ];
    check(&dbu(dir.path(), &profile), 0);

    let refused = dbu(
        dir.path(),
        &["schedule", "add", "noite", "prod", "--at", "02:30"],
    );

    let error = check(&refused, 2);
    assert!(error["error"].as_str().unwrap().contains("senha"));
}
