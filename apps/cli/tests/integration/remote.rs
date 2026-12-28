use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::Duration;

use rusqlite::Connection;
use tempfile::TempDir;
use testcontainers::core::{IntoContainerPort, Mount};
use testcontainers::runners::AsyncRunner;
use testcontainers::{ContainerAsync, GenericImage, ImageExt};

const IMAGE: &str = "versity/versitygw";
const TAG: &str = "v1.12.0";
const PORT: u16 = 7070;
const ACCESS_KEY: &str = "dbu-teste";
const SECRET_KEY: &str = "chave-secreta-descartavel";
const BUCKET: &str = "backups";

struct Scenario {
    dir: TempDir,
    endpoint: String,
    _container: Option<ContainerAsync<GenericImage>>,
}

impl Scenario {
    fn offline() -> Self {
        let dir = TempDir::new().unwrap();
        Connection::open(dir.path().join("app.db"))
            .unwrap()
            .execute_batch("CREATE TABLE notes (id INTEGER PRIMARY KEY);")
            .unwrap();
        let scenario = Self {
            dir,
            endpoint: "http://127.0.0.1:1".to_owned(),
            _container: None,
        };
        scenario.write_secret(SECRET_KEY);
        scenario
    }

    async fn start() -> Self {
        let mut scenario = Self::offline();
        let data = scenario.dir.path().join("s3");
        std::fs::create_dir_all(data.join(BUCKET)).unwrap();
        let container = GenericImage::new(IMAGE, TAG)
            .with_exposed_port(PORT.tcp())
            .with_env_var("ROOT_ACCESS_KEY", ACCESS_KEY)
            .with_env_var("ROOT_SECRET_KEY", SECRET_KEY)
            .with_mount(Mount::bind_mount(data.to_str().unwrap(), "/data"))
            .with_cmd(["posix", "/data"])
            .start()
            .await
            .unwrap();
        let port = container.get_host_port_ipv4(PORT.tcp()).await.unwrap();
        scenario.endpoint = format!("http://127.0.0.1:{port}");
        scenario._container = Some(container);
        for _ in 0..60 {
            if tokio::net::TcpStream::connect(("127.0.0.1", port))
                .await
                .is_ok()
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        scenario
    }

    fn write_secret(&self, value: &str) {
        let path = self.dir.path().join("s3.pass");
        std::fs::write(&path, value).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        }
    }

    fn dbu(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_dbu"))
            .arg("--json")
            .args(args)
            .current_dir(self.dir.path())
            .env("DBU_DATA_DIR", self.dir.path().join("data"))
            .env_remove("RUST_LOG")
            .env_remove("DBU_S3_SECRET_ACCESS_KEY")
            .stdin(Stdio::null())
            .output()
            .unwrap()
    }

    fn check(&self, args: &[&str], code: i32) -> serde_json::Value {
        let output = self.dbu(args);
        assert_eq!(output.status.code(), Some(code), "{args:?}: {output:?}");
        for text in [&output.stdout, &output.stderr] {
            assert!(!String::from_utf8_lossy(text).contains(SECRET_KEY));
        }
        serde_json::from_slice(&output.stdout).unwrap()
    }

    fn add(&self, extra: &[&str], code: i32) -> serde_json::Value {
        let mut args = vec![
            "remote",
            "add",
            "nuvem",
            "--bucket",
            BUCKET,
            "--region",
            "us-east-1",
            "--endpoint",
            &self.endpoint,
            "--access-key",
            ACCESS_KEY,
            "--secret-file",
            "s3.pass",
        ];
        args.extend_from_slice(extra);
        self.check(&args, code)
    }

    fn backup(&self) -> PathBuf {
        let result = self.check(&["backup", "./app.db", "-o", "out"], 0);
        self.dir.path().join(result["file"].as_str().unwrap())
    }

    fn history(&self) -> Connection {
        Connection::open(self.dir.path().join("data/history.sqlite3")).unwrap()
    }
}

fn text(path: &Path) -> &str {
    path.to_str().unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_backup_goes_to_s3_comes_back_and_old_ones_are_pruned_only_on_request() {
    let scenario = Scenario::start().await;
    scenario.write_secret("errada");
    scenario.add(&[], 3);
    scenario.write_secret(SECRET_KEY);
    scenario.add(&[], 0);

    let first = scenario.backup();
    std::thread::sleep(Duration::from_millis(1100));
    let second = scenario.backup();
    for file in [&first, &second] {
        scenario.check(&["remote", "upload", "nuvem", text(file)], 0);
    }
    scenario.check(&["remote", "upload", "nuvem", text(&first)], 2);
    let foreign = scenario
        .dir
        .path()
        .join("s3/backups/database-backup-utility/anotacoes.txt");
    let _ = std::fs::write(&foreign, "x");

    let name = first.file_name().unwrap().to_str().unwrap();
    let downloaded = scenario.check(&["remote", "download", "nuvem", name, "-o", "volta"], 0);
    let downloaded = scenario
        .dir
        .path()
        .join(downloaded["file"].as_str().unwrap());
    assert_eq!(
        std::fs::read(&downloaded).unwrap(),
        std::fs::read(&first).unwrap()
    );
    scenario.check(&["verify", text(&downloaded)], 0);

    let prune = ["remote", "prune", "nuvem", "--keep-last", "1"];
    let preview = scenario.check(&prune, 0);
    assert_eq!(preview["applied"], false);
    assert_eq!(preview["selected"][0]["file"], name);
    scenario.check(&[&prune[..], &["--apply"]].concat(), 12);
    let count = || {
        scenario.check(&["remote", "backups", "nuvem"], 0)["backups"]
            .as_array()
            .unwrap()
            .len()
    };
    assert_eq!(count(), 2);

    scenario.check(&[&prune[..], &["--apply", "-y"]].concat(), 0);
    assert_eq!(count(), 1);
    assert!(first.exists());
}

#[test]
fn a_failed_upload_fails_the_scheduled_run_and_keeps_the_local_backup() {
    let scenario = Scenario::offline();
    scenario.add(&[], 5);
    scenario.add(&["--no-test"], 0);
    scenario
        .history()
        .execute(
            "INSERT INTO file_profiles (name, path) VALUES ('local', ?1)",
            [text(&scenario.dir.path().join("app.db"))],
        )
        .unwrap();
    let schedule = [
        "schedule",
        "add",
        "noite",
        "local",
        "--at",
        "02:30",
        "--timezone",
        "UTC",
        "-o",
        "out",
        "--remote",
        "nuvem",
    ];
    scenario.check(&schedule, 0);
    scenario.check(&["remote", "remove", "nuvem", "-y"], 2);
    scenario
        .history()
        .execute(
            "UPDATE schedules SET next_run_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-1 minute')",
            [],
        )
        .unwrap();

    scenario.check(&["schedule", "run"], 1);

    let runs = scenario.check(&["schedule", "runs"], 0);
    assert_eq!(runs["runs"][0]["error_code"], "unreachable");
    let files = std::fs::read_dir(scenario.dir.path().join("out"))
        .unwrap()
        .count();
    assert_eq!(files, 2);
}
