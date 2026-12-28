use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use crate::support::{MysqlTestDb, TestResult};
use database_backup_adapters::mysql::{MysqlTools, MysqlVersion, RunnerChoice};
use tempfile::TempDir;

const SNAPSHOT: [&str; 4] = [
    "SELECT id, name, email FROM customers ORDER BY id",
    "SELECT id, customer_id, total, HEX(payload) FROM orders ORDER BY id",
    "SELECT order_id, note FROM audit_log ORDER BY id",
    "SELECT id, name, total FROM customer_totals ORDER BY id",
];

struct Env {
    dir: TempDir,
    data: PathBuf,
    out: PathBuf,
    tmp: PathBuf,
}

impl Env {
    fn new() -> Self {
        let dir = TempDir::new().unwrap();
        let data = dir.path().join("data");
        let out = dir.path().join("out");
        let tmp = dir.path().join("tmp");
        std::fs::create_dir(&tmp).unwrap();
        Self {
            dir,
            data,
            out,
            tmp,
        }
    }

    fn run(&self, db: &MysqlTestDb, args: &[&str]) -> Output {
        self.run_with_password(db.password(), args)
    }

    fn run_with_password(&self, password: &str, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_dbu"))
            .args(args)
            .env("DBU_DATA_DIR", &self.data)
            .env("TMPDIR", &self.tmp)
            .env_remove("RUST_LOG")
            .env_remove("DBU_PG_PASSWORD")
            .env_remove("DBU_PG_PASSWORD_FILE")
            .env_remove("DBU_MYSQL_PASSWORD_FILE")
            .env("DBU_MYSQL_PASSWORD", password)
            .stdin(Stdio::null())
            .output()
            .unwrap()
    }

    fn backup(&self, db: &MysqlTestDb, runner: &str) -> Output {
        let port = db.port().to_string();
        self.run(
            db,
            &[
                "--json",
                "backup",
                "run",
                "--engine",
                "mysql",
                "--runner",
                runner,
                "--host",
                db.host(),
                "--port",
                &port,
                "--database",
                db.database(),
                "--user",
                db.user(),
                "--output-dir",
                self.out.to_str().unwrap(),
            ],
        )
    }

    fn restore(&self, db: &MysqlTestDb, file: &Path, target: &str, extra: &[&str]) -> Output {
        let port = db.port().to_string();
        let mut args = vec![
            "--json",
            "restore",
            "run",
            "--engine",
            "mysql",
            "--runner",
            "docker",
            "--host",
            db.host(),
            "--port",
            &port,
            "--user",
            db.user(),
            "--target-database",
            target,
            "--file",
            file.to_str().unwrap(),
        ];
        args.extend_from_slice(extra);
        self.run(db, &args)
    }

    fn verify(&self, db: &MysqlTestDb, file: &Path, extra: &[&str]) -> Output {
        let mut args = vec![
            "--json",
            "backup",
            "verify",
            "--file",
            file.to_str().unwrap(),
        ];
        args.extend_from_slice(extra);
        self.run(db, &args)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }
}

fn write_private(path: &Path, content: &[u8]) {
    std::fs::write(path, content).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).unwrap();
    }
}

fn text(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

fn json(output: &Output) -> serde_json::Value {
    serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
        panic!("saída não é JSON ({error}): {}", text(output));
    })
}

fn assert_code(output: &Output, code: i32) {
    assert_eq!(output.status.code(), Some(code), "{}", text(output));
}

async fn snapshot(db: &MysqlTestDb, database: &str) -> TestResult<Vec<Vec<Vec<String>>>> {
    let mut tables = Vec::new();
    for query in SNAPSHOT {
        tables.push(db.rows(database, query).await?);
    }
    Ok(tables)
}

async fn database_exists(db: &MysqlTestDb, name: &str) -> TestResult<bool> {
    let rows = db
        .rows(
            "information_schema",
            &format!("SELECT COUNT(*) FROM SCHEMATA WHERE SCHEMA_NAME = '{name}'"),
        )
        .await?;
    Ok(rows == vec![vec!["1".to_owned()]])
}

async fn native_available(db: &MysqlTestDb) -> TestResult<bool> {
    let version = db.rows(db.database(), "SELECT VERSION()").await?;
    let server = MysqlVersion::parse(&version[0][0]).ok_or("versão do servidor inválida")?;
    let native = MysqlTools::detect(RunnerChoice::Native, server).await;
    if let Err(error) = &native {
        assert!(
            std::env::var_os("DBU_REQUIRE_NATIVE_MYSQL").is_none(),
            "cliente MySQL nativo exigido: {error}"
        );
        eprintln!("runner nativo ignorado: {error}");
    }
    Ok(native.is_ok())
}

#[tokio::test]
async fn backup_verify_and_restore_round_trip_preserves_data() -> TestResult {
    let db = MysqlTestDb::start_seeded().await?;
    let expected = snapshot(&db, db.database()).await?;
    let mut runners = vec!["docker"];
    if native_available(&db).await? {
        runners.push("native");
    }

    for runner in runners {
        let env = Env::new();
        let port = db.port().to_string();
        let test = env.run(
            &db,
            &[
                "connection",
                "test",
                "--engine",
                "mysql",
                "--host",
                db.host(),
                "--port",
                &port,
                "--database",
                db.database(),
                "--user",
                db.user(),
            ],
        );
        assert_code(&test, 0);
        assert!(
            text(&test).contains(&format!("Conexão OK: MySQL {}", db.tag())),
            "{}",
            text(&test)
        );

        let backup = env.backup(&db, runner);
        assert_code(&backup, 0);
        let file = PathBuf::from(json(&backup)["file"].as_str().unwrap());
        assert_eq!(file.extension().and_then(|e| e.to_str()), Some("sql"));
        let meta_path = PathBuf::from(format!("{}.meta.json", file.display()));
        let manifest: serde_json::Value = serde_json::from_slice(&std::fs::read(&meta_path)?)?;
        assert_eq!(manifest["engine"], "mysql", "{runner}");
        assert_eq!(manifest["format"], "mysqldump-sql");
        assert_eq!(manifest["runner"], runner);
        assert!(
            manifest["mysqldump_version"]
                .as_str()
                .is_some_and(|v| v.starts_with("8."))
        );
        assert!(manifest.get("pg_dump_version").is_none());
        assert_eq!(manifest["non_transactional_tables"], serde_json::json!([]));
        assert_eq!(
            json(&backup)["non_transactional_tables"],
            serde_json::json!([])
        );

        let verify = env.verify(&db, &file, &[]);
        assert_code(&verify, 0);
        let verified = json(&verify);
        assert_eq!(verified["engine"], "mysql");
        assert_eq!(verified["checksum_verified"], true);
        assert_eq!(verified["tables"], 3);
        assert_eq!(verified["database"], db.database());

        let target = format!("restaurado_{runner}");
        let restore = env.restore(&db, &file, &target, &[]);
        assert_code(&restore, 0);
        assert_eq!(json(&restore)["mode"], "create");
        assert_eq!(snapshot(&db, &target).await?, expected, "{runner}");

        let inferred_target = format!("inferido_{runner}");
        let inferred = env.run(
            &db,
            &[
                "--json",
                "restore",
                file.to_str().unwrap(),
                "--to",
                &inferred_target,
                "--runner",
                "docker",
                "-H",
                db.host(),
                "-p",
                &port,
                "-u",
                db.user(),
            ],
        );
        assert_code(&inferred, 0);
        assert_eq!(snapshot(&db, &inferred_target).await?, expected, "{runner}");

        let history = rusqlite::Connection::open(env.data.join("history.sqlite3"))?;
        let engines: (String, String) = history.query_row(
            "SELECT (SELECT engine FROM connections), (SELECT engine FROM restore_executions)",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        assert_eq!(engines, ("mysql".to_owned(), "mysql".to_owned()));

        for output in [&test, &backup, &verify, &restore] {
            assert!(!text(output).contains(db.password()), "{runner}");
        }
        assert!(!std::fs::read_to_string(&meta_path)?.contains(db.password()));
        assert_eq!(
            std::fs::read_dir(&env.tmp)?.count(),
            0,
            "credenciais temporárias ficaram"
        );
    }
    Ok(())
}

#[tokio::test]
async fn an_existing_database_is_only_replaced_with_the_confirmed_name() -> TestResult {
    let db = MysqlTestDb::start_seeded().await?;
    let env = Env::new();
    let backup = env.backup(&db, "docker");
    assert_code(&backup, 0);
    let file = PathBuf::from(json(&backup)["file"].as_str().unwrap());
    db.execute(
        db.database(),
        "INSERT INTO customers (name, email) VALUES ('Nova', 'nova@example.com')",
    )
    .await?;
    let before = snapshot(&db, db.database()).await?;
    db.execute("information_schema", "CREATE DATABASE vazio")
        .await?;

    let existing = env.restore(&db, &file, db.database(), &[]);
    let empty = env.restore(&db, &file, "vazio", &[]);
    let overwrite = env.restore(
        &db,
        &file,
        db.database(),
        &["--overwrite", "--confirm", "outro"],
    );
    let system = env.restore(&db, &file, "mysql", &["--overwrite", "--confirm", "mysql"]);

    assert_code(&existing, 12);
    assert!(text(&existing).contains("já existe"), "{}", text(&existing));
    assert_code(&empty, 12);
    assert_code(&overwrite, 12);
    assert_code(&system, 2);
    assert!(text(&system).contains("banco interno"), "{}", text(&system));
    assert_eq!(snapshot(&db, db.database()).await?, before);
    assert_eq!(
        db.rows(
            "vazio",
            "SELECT COUNT(*) FROM information_schema.TABLES WHERE TABLE_SCHEMA = 'vazio'"
        )
        .await?,
        vec![vec!["0".to_owned()]]
    );

    let port = db.port().to_string();
    let wrong = env.run_with_password(
        "senha-errada",
        &[
            "connection",
            "test",
            "--engine",
            "mysql",
            "--host",
            db.host(),
            "--port",
            &port,
            "--database",
            db.database(),
            "--user",
            db.user(),
        ],
    );
    let missing = env.run(
        &db,
        &[
            "connection",
            "test",
            "--engine",
            "mysql",
            "--host",
            db.host(),
            "--port",
            &port,
            "--database",
            "nao_existe",
            "--user",
            db.user(),
        ],
    );
    assert_code(&wrong, 3);
    assert_code(&missing, 4);
    assert!(!text(&wrong).contains("senha-errada"));
    Ok(())
}

#[tokio::test]
async fn overwrite_saves_the_current_version_first_and_undoes_a_failed_swap() -> TestResult {
    let db = MysqlTestDb::start_seeded().await?;
    let env = Env::new();
    let backup = env.backup(&db, "docker");
    assert_code(&backup, 0);
    let file = PathBuf::from(json(&backup)["file"].as_str().unwrap());
    let original = snapshot(&db, db.database()).await?;
    db.execute(
        "information_schema",
        &format!(
            "ALTER DATABASE `{}` CHARACTER SET latin1 COLLATE latin1_bin",
            db.database()
        ),
    )
    .await?;
    db.execute(
        db.database(),
        "INSERT INTO customers (name, email) VALUES ('Nova', 'nova@example.com')",
    )
    .await?;
    let changed = snapshot(&db, db.database()).await?;
    let confirmed = ["--overwrite", "--confirm", db.database()];

    let source = std::fs::read_to_string(&file)?;
    let insert = source
        .find("INSERT INTO `orders`")
        .expect("insert de orders");
    let broken = env.path("quebrado.sql");
    write_private(
        &broken,
        format!(
            "{}INSERT INTO tabela_inexistente VALUES (1);\n{}",
            &source[..insert],
            &source[insert..]
        )
        .as_bytes(),
    );
    let refused = env.restore(
        &db,
        &broken,
        db.database(),
        &[
            "--overwrite",
            "--confirm",
            db.database(),
            "--allow-unverified",
        ],
    );
    assert_code(&refused, 11);
    assert!(
        text(&refused).contains("não foi alterado"),
        "{}",
        text(&refused)
    );
    assert_eq!(snapshot(&db, db.database()).await?, changed);

    let footer = source.rfind("-- Dump completed").expect("rodapé do dump");
    let trap = env.path("so_no_destino.sql");
    write_private(
        &trap,
        format!(
            "{}INSERT INTO customers (id, name, email) SELECT id, name, email FROM customers WHERE DATABASE() NOT LIKE 'dbu\\_trial\\_%';\n{}",
            &source[..footer],
            &source[footer..]
        )
        .as_bytes(),
    );
    let undone = env.restore(
        &db,
        &trap,
        db.database(),
        &[
            "--overwrite",
            "--confirm",
            db.database(),
            "--allow-unverified",
        ],
    );
    assert_code(&undone, 11);
    assert!(
        text(&undone).contains("devolvido à versão anterior"),
        "{}",
        text(&undone)
    );
    assert_eq!(snapshot(&db, db.database()).await?, changed);

    let replaced = env.restore(&db, &file, db.database(), &confirmed);
    assert_code(&replaced, 0);
    let report = json(&replaced);
    assert_eq!(report["mode"], "overwrite");
    assert_eq!(snapshot(&db, db.database()).await?, original);
    let previous = PathBuf::from(report["previous_database"].as_str().unwrap());
    assert!(previous.is_file());

    assert_eq!(
        db.rows(
            "information_schema",
            &format!(
                "SELECT DEFAULT_COLLATION_NAME FROM SCHEMATA WHERE SCHEMA_NAME = '{}'",
                db.database()
            )
        )
        .await?,
        vec![vec!["latin1_bin".to_owned()]]
    );
    assert_eq!(
        db.rows(
            "information_schema",
            "SELECT COUNT(*) FROM SCHEMATA WHERE SCHEMA_NAME LIKE 'dbu%trial%'"
        )
        .await?,
        vec![vec!["0".to_owned()]]
    );

    assert_code(&env.restore(&db, &previous, "voltou", &[]), 0);
    assert_eq!(snapshot(&db, "voltou").await?, changed);
    assert!(!text(&replaced).contains(db.password()));
    Ok(())
}

#[tokio::test]
async fn damaged_dumps_are_rejected_and_failed_restore_leaves_no_database() -> TestResult {
    let db = MysqlTestDb::start_seeded().await?;
    let env = Env::new();
    let backup = env.backup(&db, "docker");
    assert_code(&backup, 0);
    let file = PathBuf::from(json(&backup)["file"].as_str().unwrap());
    let original = std::fs::read(&file)?;

    let mut tampered = original.clone();
    let middle = tampered.len() / 2;
    tampered[middle] ^= 0x01;
    std::fs::write(&file, &tampered)?;
    assert_code(&env.verify(&db, &file, &[]), 10);
    assert_code(&env.restore(&db, &file, "adulterado", &[]), 10);
    assert!(!database_exists(&db, "adulterado").await?);
    std::fs::write(&file, &original)?;

    let truncated = env.path("cortado.sql");
    write_private(&truncated, &original[..original.len() * 2 / 3]);
    let verify = env.verify(&db, &truncated, &["--allow-unverified"]);
    assert_code(&verify, 10);
    assert!(text(&verify).contains("incompleto"), "{}", text(&verify));
    assert_code(
        &env.restore(&db, &truncated, "cortado", &["--allow-unverified"]),
        10,
    );
    assert!(!database_exists(&db, "cortado").await?);

    let broken = env.path("quebrado.sql");
    let source = String::from_utf8(original)?;
    let insert = source
        .find("INSERT INTO `orders`")
        .expect("insert de orders");
    write_private(
        &broken,
        format!(
            "{}INSERT INTO tabela_inexistente VALUES (1);\n{}",
            &source[..insert],
            &source[insert..]
        )
        .as_bytes(),
    );
    let failed = env.restore(&db, &broken, "falhou", &["--allow-unverified"]);
    assert_code(&failed, 11);
    assert!(text(&failed).contains("foi apagado"), "{}", text(&failed));
    assert!(!database_exists(&db, "falhou").await?);
    Ok(())
}

fn sql_files(dir: &Path) -> usize {
    std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .filter(|entry| entry.file_name().to_string_lossy().ends_with(".sql"))
                .count()
        })
        .unwrap_or(0)
}

#[tokio::test]
async fn risky_mysql_objects_are_caught_before_they_cost_a_backup_or_a_restore() -> TestResult {
    let db = MysqlTestDb::start_seeded().await?;
    let env = Env::new();
    let port = db.port().to_string();

    db.execute(
        db.database(),
        "CREATE TABLE legacy (id INT PRIMARY KEY) ENGINE=MyISAM",
    )
    .await?;
    let backup = env.backup(&db, "docker");
    assert_code(&backup, 0);
    let result = json(&backup);
    assert_eq!(
        result["non_transactional_tables"],
        serde_json::json!(["legacy"])
    );
    let file = PathBuf::from(result["file"].as_str().unwrap());
    let manifest: serde_json::Value =
        serde_json::from_slice(&std::fs::read(format!("{}.meta.json", file.display()))?)?;
    assert_eq!(
        manifest["non_transactional_tables"],
        serde_json::json!(["legacy"])
    );

    db.execute(
        "mysql",
        "CREATE USER 'restaurador'@'%' IDENTIFIED BY 'senha-do-restaurador';
         GRANT CREATE, DROP ON *.* TO 'restaurador'@'%';
         GRANT ALL ON `alvo`.* TO 'restaurador'@'%'",
    )
    .await?;
    let refused = env.run_with_password(
        "senha-do-restaurador",
        &[
            "restore",
            "run",
            "--engine",
            "mysql",
            "--runner",
            "docker",
            "--host",
            db.host(),
            "--port",
            &port,
            "--user",
            "restaurador",
            "--target-database",
            "alvo",
            "--file",
            file.to_str().unwrap(),
        ],
    );
    assert_code(&refused, 2);
    assert!(text(&refused).contains("DEFINER"), "{}", text(&refused));
    assert!(
        text(&refused).contains("nenhum dado foi restaurado"),
        "{}",
        text(&refused)
    );
    assert!(!database_exists(&db, "alvo").await?);
    assert!(!text(&refused).contains("senha-do-restaurador"));

    db.execute(
        db.database(),
        "CREATE TRIGGER legacy_touch BEFORE INSERT ON legacy FOR EACH ROW SET NEW.id = NEW.id;
         CREATE TABLE depois (i INT)",
    )
    .await?;
    let fresh = Env::new();
    let broken = fresh.backup(&db, "docker");
    assert_code(&broken, 8);
    assert!(text(&broken).contains("legacy_touch"), "{}", text(&broken));
    assert_eq!(
        sql_files(&fresh.out),
        0,
        "um backup que não restaura foi publicado"
    );
    Ok(())
}

#[tokio::test]
async fn compressed_and_encrypted_dump_restores_the_same_rows_with_the_key() -> TestResult {
    let db = MysqlTestDb::start_seeded().await?;
    let env = Env::new();
    let key = env.dir.path().join("backup.key");
    let generated = env.run(
        &db,
        &["--json", "key", "generate", "-o", key.to_str().unwrap()],
    );
    assert_eq!(generated.status.code(), Some(0), "{}", text(&generated));
    let public = json(&generated)["public_keys"][0]
        .as_str()
        .unwrap()
        .to_owned();
    let port = db.port().to_string();

    let backup = env.run(
        &db,
        &[
            "--json",
            "backup",
            "-e",
            "mysql",
            "--runner",
            "docker",
            "-H",
            db.host(),
            "-p",
            &port,
            "-d",
            db.database(),
            "-u",
            db.user(),
            "-o",
            env.out.to_str().unwrap(),
            "--compress",
            "--recipient",
            &public,
        ],
    );
    assert_eq!(backup.status.code(), Some(0), "{}", text(&backup));
    let result = json(&backup);
    assert_eq!(result["compression"], "zstd");
    assert_eq!(result["encryption"], "age");
    let file = PathBuf::from(result["file"].as_str().unwrap());
    assert!(
        file.to_string_lossy().ends_with(".sql.zst.age"),
        "{}",
        file.display()
    );

    let without_key = env.restore(&db, &file, "sem_chave", &[]);
    let restore = env.restore(
        &db,
        &file,
        "cifrado",
        &["--identity", key.to_str().unwrap()],
    );

    assert_eq!(without_key.status.code(), Some(2), "{}", text(&without_key));
    assert!(!database_exists(&db, "sem_chave").await?);
    assert_eq!(restore.status.code(), Some(0), "{}", text(&restore));
    assert_eq!(
        snapshot(&db, "cifrado").await?,
        snapshot(&db, db.database()).await?
    );
    let work = std::fs::read_dir(env.data.join("work"))?.count();
    assert_eq!(work, 0);
    Ok(())
}
