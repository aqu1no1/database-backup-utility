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
    let connection = ["connection", "add", "local", "--source", "app.db"];
    check(&dbu(dir.path(), &connection), 0);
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

fn webhook_server(status: &'static str) -> (String, std::thread::JoinHandle<Vec<String>>) {
    use std::io::{Read, Write};

    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!(
        "http://{}/services/segredo-do-webhook",
        listener.local_addr().unwrap()
    );
    let server = std::thread::spawn(move || {
        let mut bodies = Vec::new();
        for _ in 0..2 {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            let mut buffer = [0; 4096];
            loop {
                let read = stream.read(&mut buffer).unwrap();
                request.extend_from_slice(&buffer[..read]);
                let text = String::from_utf8_lossy(&request).into_owned();
                let Some((head, body)) = text.split_once("\r\n\r\n") else {
                    continue;
                };
                let expected: usize = head
                    .lines()
                    .find_map(|line| {
                        let (name, value) = line.split_once(':')?;
                        name.eq_ignore_ascii_case("content-length")
                            .then(|| value.trim().parse().unwrap())
                    })
                    .unwrap();
                if body.len() >= expected || read == 0 {
                    bodies.push(body.to_owned());
                    break;
                }
            }
            write!(
                stream,
                "HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            )
            .unwrap();
        }
        bodies
    });
    (address, server)
}

#[cfg(unix)]
fn failing_schedule_with_webhook(status: &'static str) -> (TempDir, Output, Vec<String>) {
    use std::os::unix::fs::PermissionsExt;

    let dir = workspace();
    let (address, server) = webhook_server(status);
    let file = dir.path().join("slack.url");
    std::fs::write(&file, address).unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
    add(dir.path(), "noite");
    let save = [
        "notify",
        "slack",
        "--webhook-file",
        "slack.url",
        "--no-test",
    ];
    check(&dbu(dir.path(), &save), 0);
    dbu(dir.path(), &["notify", "test"]);
    make_due(dir.path());
    std::fs::remove_file(dir.path().join("app.db")).unwrap();
    let output = dbu(dir.path(), &["schedule", "run"]);
    (dir, output, server.join().unwrap())
}

#[cfg(unix)]
#[test]
fn a_scheduled_failure_is_sent_to_slack_without_paths_or_the_webhook() {
    let (dir, output, bodies) = failing_schedule_with_webhook("200 OK");

    check(&output, 1);
    let message: serde_json::Value = serde_json::from_str(&bodies[1]).unwrap();
    let text = message["text"].as_str().unwrap();
    assert!(text.contains("noite (conexão local): "), "{text}");
    assert!(!text.contains("app.db"), "{text}");
    let status = check(&dbu(dir.path(), &["notify", "status"]), 0);
    assert_eq!(status["source"], "file");
    let saved = std::fs::read(dir.path().join("data/history.sqlite3")).unwrap();
    let secret = b"segredo-do-webhook";
    assert!(!saved.windows(secret.len()).any(|part| part == secret));

    check(&dbu(dir.path(), &["notify", "remove"]), 0);
    check(&dbu(dir.path(), &["notify", "test"]), 2);
}

#[cfg(unix)]
#[test]
fn a_refused_notification_does_not_change_the_result_of_the_schedule() {
    let (dir, output, _) = failing_schedule_with_webhook("404 Not Found");

    check(&output, 1);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("aviso de falha não enviado"), "{stderr}");
    assert!(!stderr.contains("segredo-do-webhook"), "{stderr}");
    let runs = check(&dbu(dir.path(), &["schedule", "runs"]), 0);
    assert_eq!(runs["runs"][0]["status"], "failed");
}
