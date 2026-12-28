use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use database_backup_adapters::postgres::RunnerChoice;
use database_backup_core::{
    CredentialStore, DatabaseEngine, Operation, Password, SecretError, SecretProvider,
    SecretSource, Support, TlsMode,
};
use database_backup_history::{ExecutionStatus, History, is_valid_profile_name};
use database_backup_storage::check_restore_source;
use serde::{Deserialize, Serialize};

use super::backups::{
    Verification, bridge, connection_backups, finish_job, is_absolute_path, on_blocking_runtime,
    verify_backup,
};
use super::connections::{Tls, blocking, not_found, runner_choice, stored_config, stored_password};
use super::{BridgeError, settings};
use crate::archive::detect_engine;
use crate::connection::ServerConfig;
use crate::jobs::{Job, JobState, file_key, server_key};
use crate::sealing::open_backup;
use crate::{Cancellation, ErrorCode, OperationError, mongo, mysql, postgres, sqlite};

const OPERATION: &str = "restore.run";

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RestoreRequest {
    pub connection: String,
    pub backup: String,
    pub identity: Option<String>,
    pub destination: Destination,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum Destination {
    Separate { target: String },
    Overwrite { confirmation: String },
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RestoreStage {
    Opening,
    Preparing,
    Restoring,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum RestoreEvent {
    Job { id: String, state: &'static str },
    Stage { stage: RestoreStage },
}

pub type RestoreSink = Arc<dyn Fn(RestoreEvent) + Send + Sync>;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RestoreResult {
    pub id: String,
    pub target: String,
    pub previous: Option<String>,
    pub objects: usize,
    pub tool_version: Option<String>,
    pub duration_ms: u64,
}

#[derive(Debug, PartialEq, Eq)]
struct Target {
    name: String,
    overwrite: bool,
}

struct Server {
    config: ServerConfig,
    tls: TlsMode,
    secret: StoredSecret,
}

struct Plan {
    history_path: PathBuf,
    database_key: String,
    location: PathBuf,
    identity: Option<PathBuf>,
    engine: DatabaseEngine,
    target: Target,
    server: Option<Server>,
    runner: RunnerChoice,
    safety_dir: PathBuf,
}

struct StoredSecret {
    password: Password,
    source: SecretSource,
}

impl SecretProvider for StoredSecret {
    fn password(&self, _: &dyn fmt::Display) -> Result<(Password, SecretSource), SecretError> {
        let password = Password::new(self.password.expose().to_owned());
        Ok((password, self.source.clone()))
    }
}

pub async fn check(
    history_path: PathBuf,
    connection: String,
    backup: String,
    identity: Option<String>,
) -> Result<Verification, BridgeError> {
    validate(&connection, identity.as_deref())?;
    let (engine, _) = {
        let history_path = history_path.clone();
        let backup = backup.clone();
        blocking(move || find_backup(&history_path, &connection, &backup)).await?
    };
    on_blocking_runtime(move || async move {
        verify_backup(history_path, backup, identity, Some(engine))
            .await
            .map_err(|error| {
                if error.code() == ErrorCode::InvalidInput.as_str() {
                    BridgeError::invalid("identity")
                } else {
                    error
                }
            })
    })
    .await
}

pub async fn start<K>(
    mut job: Job,
    keychain: K,
    request: RestoreRequest,
    progress: RestoreSink,
) -> Result<RestoreResult, BridgeError>
where
    K: CredentialStore + Send + 'static,
{
    let result = execute(&mut job, keychain, request, progress).await;
    finish_job(job, result).await
}

async fn execute<K>(
    job: &mut Job,
    keychain: K,
    request: RestoreRequest,
    progress: RestoreSink,
) -> Result<RestoreResult, BridgeError>
where
    K: CredentialStore + Send + 'static,
{
    let notify = |id: &str, state: JobState| {
        progress(RestoreEvent::Job {
            id: id.to_owned(),
            state: state.as_str(),
        });
    };
    notify(job.id(), JobState::Queued);
    validate(&request.connection, request.identity.as_deref())?;
    let history_path = job.history_path().to_owned();
    let plan = blocking(move || plan(history_path, &keychain, request)).await?;
    job.admit(&plan.database_key).await.map_err(bridge)?;
    notify(job.id(), JobState::Running);
    let cancellation = job.cancellation();
    on_blocking_runtime(move || run(plan, cancellation, progress)).await
}

fn validate(connection: &str, identity: Option<&str>) -> Result<(), BridgeError> {
    if !is_valid_profile_name(connection) {
        return Err(BridgeError::invalid("connection"));
    }
    if identity.is_some_and(|path| !is_absolute_path(path)) {
        return Err(BridgeError::invalid("identity"));
    }
    Ok(())
}

fn find_backup(
    history_path: &Path,
    connection: &str,
    backup: &str,
) -> Result<(DatabaseEngine, PathBuf), BridgeError> {
    let summary = connection_backups(history_path, connection)?
        .into_iter()
        .find(|summary| summary.execution_id == backup)
        .filter(|summary| summary.status == ExecutionStatus::Succeeded)
        .ok_or_else(|| BridgeError::new(ErrorCode::BackupMissing))?;
    if summary.checksum_sha256.is_none() {
        return Err(BridgeError::new(ErrorCode::ChecksumMissing));
    }
    let engine = summary
        .engine
        .parse()
        .map_err(|_| BridgeError::internal())?;
    let location = summary
        .location
        .ok_or_else(|| BridgeError::new(ErrorCode::BackupMissing))?;
    Ok((engine, PathBuf::from(location)))
}

fn plan(
    history_path: PathBuf,
    keychain: &dyn CredentialStore,
    request: RestoreRequest,
) -> Result<Plan, BridgeError> {
    let (engine, location) = find_backup(&history_path, &request.connection, &request.backup)?;
    let history = History::open(&history_path)?;
    let runner = runner_choice(&history, &history_path)?;
    let safety_dir = PathBuf::from(settings(&history, &history_path)?.backup_directory)
        .join(&request.connection);
    let identity = request.identity.map(PathBuf::from);
    if let Some(file) = history.get_sqlite_profile(&request.connection)? {
        let target = resolve_target(engine, &file.path, request.destination)?;
        if !is_absolute_path(&target.name) {
            return Err(BridgeError::invalid("target"));
        }
        return Ok(Plan {
            history_path,
            database_key: file_key(Path::new(&target.name)),
            location,
            identity,
            engine,
            target,
            server: None,
            runner,
            safety_dir,
        });
    }
    let Some(mut profile) = history.get_profile(&request.connection)? else {
        return Err(not_found());
    };
    let target = resolve_target(engine, &profile.database_name, request.destination)?;
    stored_config(&profile)?;
    profile.database_name.clone_from(&target.name);
    let config = stored_config(&profile).map_err(|_| BridgeError::invalid("target"))?;
    let source = match &profile.password_file {
        Some(file) if !profile.keyring => SecretSource::File(PathBuf::from(file)),
        _ => SecretSource::Keyring(profile.name.clone()),
    };
    Ok(Plan {
        history_path,
        database_key: server_key(&profile.host, profile.port, &target.name),
        location,
        identity,
        engine,
        target,
        server: Some(Server {
            config,
            tls: Tls::parse(&profile.tls)?.mode(),
            secret: StoredSecret {
                password: stored_password(&profile, keychain)?,
                source,
            },
        }),
        runner,
        safety_dir,
    })
}

fn resolve_target(
    engine: DatabaseEngine,
    origin: &str,
    destination: Destination,
) -> Result<Target, BridgeError> {
    match destination {
        Destination::Separate { target } => Ok(Target {
            name: target,
            overwrite: false,
        }),
        Destination::Overwrite { confirmation } => {
            let supported = engine.capabilities().iter().any(|capability| {
                capability.operation == Operation::RestoreOverwrite
                    && capability.support == Support::Supported
            });
            if !supported {
                return Err(BridgeError::invalid("destination").with_param("reason", "unsupported"));
            }
            if confirmation != confirmation_name(engine, origin) {
                return Err(BridgeError::new(ErrorCode::ConfirmationRequired));
            }
            Ok(Target {
                name: origin.to_owned(),
                overwrite: true,
            })
        }
    }
}

fn confirmation_name(engine: DatabaseEngine, origin: &str) -> String {
    if engine != DatabaseEngine::Sqlite {
        return origin.to_owned();
    }
    Path::new(origin).file_name().map_or_else(
        || origin.to_owned(),
        |name| name.to_string_lossy().into_owned(),
    )
}

async fn run(
    plan: Plan,
    cancellation: Cancellation,
    progress: RestoreSink,
) -> Result<RestoreResult, BridgeError> {
    let notify = |stage| progress(RestoreEvent::Stage { stage });
    notify(RestoreStage::Opening);
    check_restore_source(&plan.location)
        .await
        .map_err(|error| bridge(OperationError::source_file(&error)))?;
    let opened = open_backup(
        &plan.location,
        plan.identity.as_deref(),
        OPERATION,
        &cancellation,
    )
    .await
    .map_err(|error| match error.code() {
        ErrorCode::InvalidInput => BridgeError::invalid("identity"),
        _ => bridge(error),
    })?;
    let file = opened.path().to_owned();
    let found = detect_engine(&file).await.map_err(bridge)?;
    if found.is_some_and(|found| found != plan.engine) {
        return Err(BridgeError::new(ErrorCode::EngineMismatch));
    }
    notify(RestoreStage::Preparing);
    let Target { name, overwrite } = plan.target;
    let confirmation = overwrite.then_some(name.as_str());
    let refused = |error| target_error(error, overwrite);
    let source = plan.location;
    let runner = plan.runner;
    let safety_dir = plan.safety_dir;
    let Some(server) = plan.server else {
        let request = sqlite::RestoreRequest {
            file,
            source,
            target: PathBuf::from(&name),
            overwrite,
            allow_unverified: false,
            timeout: None,
        };
        let prepared = sqlite::prepare_restore_in(request, &plan.history_path)
            .await
            .map_err(refused)?;
        ensure_running(&cancellation)?;
        notify(RestoreStage::Restoring);
        let outcome = prepared
            .run(confirmation, &cancellation)
            .await
            .map_err(refused)?;
        return Ok(RestoreResult {
            id: outcome.restore_id,
            target: outcome.database,
            previous: outcome.previous_database,
            objects: outcome.objects,
            tool_version: None,
            duration_ms: milliseconds(outcome.elapsed),
        });
    };
    let Server {
        config,
        tls,
        secret,
    } = server;
    match config {
        ServerConfig::Postgres(config) => {
            let request = postgres::restore::RestoreRequest {
                file,
                source,
                host: config.host().to_owned(),
                port: config.port(),
                user: config.user().to_owned(),
                tls,
                target_database: name.clone(),
                runner,
                allow_unverified: false,
                timeout: None,
            };
            let prepared = postgres::restore::prepare(request, &secret)
                .await
                .map_err(refused)?;
            let tool_version = prepared.tool_version();
            ensure_running(&cancellation)?;
            notify(RestoreStage::Restoring);
            let outcome = prepared
                .run(confirmation, &cancellation)
                .await
                .map_err(refused)?;
            Ok(RestoreResult {
                id: outcome.restore_id,
                target: outcome.database,
                previous: outcome.previous_database,
                objects: outcome.objects,
                tool_version: Some(tool_version),
                duration_ms: milliseconds(outcome.elapsed),
            })
        }
        ServerConfig::Mysql(flavor, config) => {
            let request = mysql::RestoreRequest {
                flavor,
                file,
                source,
                host: config.host().to_owned(),
                port: config.port(),
                user: config.user().to_owned(),
                tls,
                target_database: name.clone(),
                overwrite,
                safety_dir: Some(safety_dir),
                runner,
                allow_unverified: false,
                timeout: None,
            };
            let prepared = mysql::prepare_restore(request, &secret)
                .await
                .map_err(refused)?;
            let tool_version = prepared.tool_version();
            ensure_running(&cancellation)?;
            notify(RestoreStage::Restoring);
            let outcome = prepared
                .run(confirmation, &cancellation)
                .await
                .map_err(refused)?;
            Ok(RestoreResult {
                id: outcome.restore_id,
                target: outcome.database,
                previous: outcome.previous.map(|path| path.display().to_string()),
                objects: outcome.objects,
                tool_version: Some(tool_version),
                duration_ms: milliseconds(outcome.elapsed),
            })
        }
        ServerConfig::Mongo(config) => {
            let request = mongo::RestoreRequest {
                file,
                source,
                host: config.host().to_owned(),
                port: config.port(),
                user: config.user().to_owned(),
                tls,
                auth_database: config.auth_database().to_owned(),
                target_database: name.clone(),
                overwrite,
                safety_dir: Some(safety_dir),
                runner,
                allow_unverified: false,
                timeout: None,
            };
            let prepared = mongo::prepare_restore(request, &secret)
                .await
                .map_err(refused)?;
            let tool_version = prepared.tool_version();
            ensure_running(&cancellation)?;
            notify(RestoreStage::Restoring);
            let outcome = prepared
                .run(confirmation, &cancellation)
                .await
                .map_err(refused)?;
            Ok(RestoreResult {
                id: outcome.restore_id,
                target: outcome.database,
                previous: outcome.previous.map(|path| path.display().to_string()),
                objects: outcome.objects,
                tool_version: Some(tool_version),
                duration_ms: milliseconds(outcome.elapsed),
            })
        }
    }
}

fn ensure_running(cancellation: &Cancellation) -> Result<(), BridgeError> {
    if cancellation.is_canceled() {
        return Err(BridgeError::new(ErrorCode::Canceled));
    }
    Ok(())
}

fn target_error(error: OperationError, overwrite: bool) -> BridgeError {
    match (error.code(), error.reason()) {
        (ErrorCode::ConfirmationRequired, _) if !overwrite => {
            BridgeError::invalid("target").with_param("reason", "exists")
        }
        (ErrorCode::InvalidInput, Some(reason)) => {
            BridgeError::invalid("target").with_param("reason", reason)
        }
        (ErrorCode::InvalidInput, None) => BridgeError::invalid("target"),
        _ => bridge(error),
    }
}

fn milliseconds(elapsed: Duration) -> u64 {
    u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
}

#[cfg(test)]
#[cfg(unix)]
mod tests {
    use std::fs::Permissions;
    use std::os::unix::fs::PermissionsExt;
    use std::sync::Mutex;

    use database_backup_history::{
        DATABASE_FILE, JobKind, JobStatus, NewArtifact, NewConnection, NewJob, SqliteProfile,
    };
    use database_backup_storage::sha256_file;
    use rusqlite::Connection;
    use serde_json::Value;
    use tempfile::TempDir;

    use super::super::backups::enqueue;
    use super::*;

    const CONTRACT: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../apps/desktop/src/app/core/tauri/contract"
    );

    struct NoKeychain;

    impl CredentialStore for NoKeychain {
        fn get(&self, _: &str) -> Result<Option<Password>, SecretError> {
            Ok(None)
        }

        fn set(&self, _: &str, _: &Password) -> Result<(), SecretError> {
            Ok(())
        }

        fn delete(&self, _: &str) -> Result<bool, SecretError> {
            Ok(false)
        }
    }

    struct Scenario {
        dir: TempDir,
        history: PathBuf,
        origin: PathBuf,
        dump: PathBuf,
        backup: String,
    }

    impl Scenario {
        async fn new() -> Self {
            let dir = TempDir::new().unwrap();
            let history_path = dir.path().join(DATABASE_FILE);
            let origin = database(&dir.path().join("app.sqlite3"), "atual");
            let dump = database(&dir.path().join("backup.sqlite3"), "do backup");
            std::fs::set_permissions(&dump, Permissions::from_mode(0o600)).unwrap();
            let (size_bytes, checksum) = sha256_file(&dump).await.unwrap();
            let history = History::open(&history_path).unwrap();
            let path = origin.display().to_string();
            history
                .add_sqlite_profile(&SqliteProfile {
                    name: "local".to_owned(),
                    path: path.clone(),
                })
                .unwrap();
            let connection = history
                .upsert_connection(&NewConnection {
                    display_name: "local",
                    engine: "sqlite",
                    host: None,
                    port: None,
                    database_name: &path,
                    username: None,
                    secret_ref: None,
                })
                .unwrap();
            let job = history.create_job(&connection, "local-full").unwrap();
            let backup = history.start_execution(&job).unwrap();
            history
                .add_artifact(
                    &backup,
                    &NewArtifact {
                        location: &dump.display().to_string(),
                        format: "sqlite",
                        size_bytes,
                        checksum_sha256: Some(&checksum),
                        tool_version: None,
                    },
                )
                .unwrap();
            history
                .finish_execution(&backup, ExecutionStatus::Succeeded, None)
                .unwrap();
            Self {
                dir,
                history: history_path,
                origin,
                dump,
                backup,
            }
        }

        async fn restore(&self, destination: Destination) -> Result<RestoreResult, BridgeError> {
            self.restore_with(destination, Cancellation::new(), Arc::new(|_| {}))
                .await
        }

        async fn restore_with(
            &self,
            destination: Destination,
            cancellation: Cancellation,
            progress: RestoreSink,
        ) -> Result<RestoreResult, BridgeError> {
            let request = RestoreRequest {
                connection: "local".to_owned(),
                backup: self.backup.clone(),
                identity: None,
                destination,
            };
            let job = enqueue(
                self.history.clone(),
                JobKind::Restore,
                "local".to_owned(),
                None,
                cancellation,
            )
            .await?;
            start(job, NoKeychain, request, progress).await
        }

        fn job_statuses(&self) -> Vec<JobStatus> {
            let history = History::open(&self.history).unwrap();
            let jobs = history.list_jobs(10).unwrap();
            jobs.into_iter().map(|job| job.status).collect()
        }

        fn restores(&self) -> usize {
            let history = History::open(&self.history).unwrap();
            history.list_restores(10).unwrap().len()
        }
    }

    fn database(path: &Path, body: &str) -> PathBuf {
        let conn = Connection::open(path).unwrap();
        conn.execute_batch("CREATE TABLE notes (body TEXT NOT NULL)")
            .unwrap();
        conn.execute("INSERT INTO notes (body) VALUES (?1)", [body])
            .unwrap();
        path.to_owned()
    }

    fn note(path: &Path) -> String {
        Connection::open(path)
            .unwrap()
            .query_row("SELECT body FROM notes", [], |row| row.get(0))
            .unwrap()
    }

    fn separate(target: &Path) -> Destination {
        Destination::Separate {
            target: target.display().to_string(),
        }
    }

    fn overwrite(confirmation: &str) -> Destination {
        Destination::Overwrite {
            confirmation: confirmation.to_owned(),
        }
    }

    fn fixture(name: &str) -> Value {
        let path = format!("{CONTRACT}/{name}");
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap()
    }

    fn json_of<T: Serialize>(value: &T) -> Value {
        serde_json::to_value(value).unwrap()
    }

    fn expected_events(id: &str) -> Vec<RestoreEvent> {
        let states = [JobState::Queued, JobState::Running].map(|state| RestoreEvent::Job {
            id: id.to_owned(),
            state: state.as_str(),
        });
        let stages = [
            RestoreStage::Opening,
            RestoreStage::Preparing,
            RestoreStage::Restoring,
        ]
        .map(|stage| RestoreEvent::Stage { stage });
        states.into_iter().chain(stages).collect()
    }

    #[test]
    fn requests_events_and_results_match_the_angular_contract() {
        let requests: Vec<RestoreRequest> =
            serde_json::from_value(fixture("restore-requests.json")).unwrap();
        assert!(matches!(
            &requests[0].destination,
            Destination::Separate { target } if target == "app_restore"
        ));
        assert!(matches!(
            &requests[1].destination,
            Destination::Overwrite { confirmation } if confirmation == "app"
        ));

        assert_eq!(
            json_of(&expected_events("job-1")),
            fixture("restore-events.json")
        );

        let result = RestoreResult {
            id: "rst-1".to_owned(),
            target: "app".to_owned(),
            previous: Some("app__previous_20261130T120000Z".to_owned()),
            objects: 12,
            tool_version: Some("16.4".to_owned()),
            duration_ms: 1500,
        };
        assert_eq!(json_of(&result), fixture("restore-result.json"));
    }

    #[test]
    fn overwriting_needs_the_exact_name() {
        for wrong in ["", "APP", "app ", "outro"] {
            let error =
                resolve_target(DatabaseEngine::Postgres, "app", overwrite(wrong)).unwrap_err();
            assert_eq!(error.code(), "confirmation_required", "{wrong:?}");
        }
        for engine in DatabaseEngine::ALL {
            let target = resolve_target(engine, "app", overwrite("app")).unwrap();
            assert_eq!(target.name, "app");
            assert!(target.overwrite);
        }
    }

    #[tokio::test]
    async fn restoring_to_a_new_file_keeps_the_origin_and_never_replaces_a_file() {
        let scenario = Scenario::new().await;
        let target = scenario.dir.path().join("app.restore.sqlite3");
        let stages = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&stages);

        let result = scenario
            .restore_with(
                separate(&target),
                Cancellation::new(),
                Arc::new(move |event| seen.lock().unwrap().push(event)),
            )
            .await
            .unwrap();

        assert_eq!(result.target, target.display().to_string());
        assert_eq!(result.previous, None);
        assert_eq!(note(&target), "do backup");
        assert_eq!(note(&scenario.origin), "atual");
        let job = History::open(&scenario.history)
            .unwrap()
            .list_jobs(1)
            .unwrap()[0]
            .clone();
        assert_eq!(job.status, JobStatus::Succeeded);
        assert_eq!(*stages.lock().unwrap(), expected_events(&job.id));
        assert_eq!(scenario.restores(), 1);

        let again = scenario
            .restore(separate(&scenario.origin))
            .await
            .unwrap_err();
        assert_eq!(json_of(&again)["params"]["reason"], "exists");
        assert_eq!(note(&scenario.origin), "atual");
        assert_eq!(scenario.restores(), 1);
    }

    #[tokio::test]
    async fn overwriting_keeps_the_previous_file_and_needs_the_file_name() {
        let scenario = Scenario::new().await;

        let refused = scenario.restore(overwrite("app")).await.unwrap_err();
        assert_eq!(refused.code(), "confirmation_required");
        assert_eq!(note(&scenario.origin), "atual");
        assert_eq!(scenario.restores(), 0);

        let result = scenario.restore(overwrite("app.sqlite3")).await.unwrap();
        assert_eq!(note(&scenario.origin), "do backup");
        assert_eq!(note(Path::new(&result.previous.unwrap())), "atual");
    }

    #[tokio::test]
    async fn a_canceled_restore_does_not_create_the_target() {
        let scenario = Scenario::new().await;
        let target = scenario.dir.path().join("novo.sqlite3");
        let cancellation = Cancellation::new();
        cancellation.cancel();

        let error = scenario
            .restore_with(separate(&target), cancellation, Arc::new(|_| {}))
            .await
            .unwrap_err();

        assert_eq!(error.code(), "cancelled");
        assert!(!target.exists());
        assert_eq!(scenario.job_statuses(), [JobStatus::Canceled]);
    }

    #[tokio::test]
    async fn a_restore_waits_for_the_database_and_can_be_canceled_in_the_queue() {
        let scenario = Scenario::new().await;
        let new = NewJob {
            kind: JobKind::Backup,
            connection: "local",
            schedule: Some("noite"),
        };
        let mut backup = Job::enqueue(&scenario.history, &new, Cancellation::new()).unwrap();
        backup.admit(&file_key(&scenario.origin)).await.unwrap();
        let cancellation = Cancellation::new();
        let states = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&states);

        let (result, ()) = tokio::join!(
            scenario.restore_with(
                overwrite("app.sqlite3"),
                cancellation.clone(),
                Arc::new(move |event| seen.lock().unwrap().push(event)),
            ),
            async {
                tokio::time::sleep(Duration::from_millis(600)).await;
                cancellation.cancel();
            }
        );

        assert_eq!(result.unwrap_err().code(), "cancelled");
        assert_eq!(states.lock().unwrap().len(), 1);
        assert_eq!(note(&scenario.origin), "atual");
        assert_eq!(scenario.restores(), 0);

        backup.finish(None).unwrap();
        scenario.restore(overwrite("app.sqlite3")).await.unwrap();
        assert_eq!(note(&scenario.origin), "do backup");
    }

    #[tokio::test]
    async fn a_changed_backup_is_refused_by_the_check_and_by_the_restore() {
        let scenario = Scenario::new().await;
        let id = scenario.backup.clone();
        let checked = check(
            scenario.history.clone(),
            "local".to_owned(),
            id.clone(),
            None,
        )
        .await
        .unwrap();
        assert!(checked.checksum_verified);
        Connection::open(&scenario.dump)
            .unwrap()
            .execute("UPDATE notes SET body = 'alterado'", [])
            .unwrap();

        let error = check(scenario.history.clone(), "local".to_owned(), id, None)
            .await
            .unwrap_err();
        assert_eq!(error.code(), "backup_corrupted");
        let error = scenario
            .restore(overwrite("app.sqlite3"))
            .await
            .unwrap_err();
        assert_eq!(error.code(), "backup_corrupted");
        assert_eq!(note(&scenario.origin), "atual");
    }

    #[tokio::test]
    async fn only_backups_of_the_chosen_connection_can_be_restored() {
        let scenario = Scenario::new().await;

        let error = check(
            scenario.history.clone(),
            "local".to_owned(),
            "outro-backup".to_owned(),
            None,
        )
        .await
        .unwrap_err();

        assert_eq!(error.code(), "backup_missing");
    }
}
