use std::collections::HashMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use database_backup_adapters::postgres::RunnerChoice;
use database_backup_core::{CredentialStore, DatabaseEngine, Password, SecretSource};
use database_backup_history::{BackupSummary, History, JobKind, NewJob, is_valid_profile_name};
use database_backup_storage::{
    Compression, Encoding, Identities, Recipients, StorageError, StoredArtifact,
    check_restore_source, generate_identity, read_metadata,
};
use serde::{Deserialize, Serialize};

use super::connections::{blocking, not_found, stored_config, stored_password};
use super::{BridgeError, HISTORY_LIMIT, OperationStatus, backup_item, settings};
use crate::archive::{detect_engine, verify_checksum};
use crate::connection::ServerConfig;
use crate::jobs::{Job, JobState, file_key, server_key};
use crate::sealing::open_backup;
use crate::verification::structure;
use crate::{
    Cancellation, ErrorCode, OperationError, Progress, ProgressSink, mongo, mysql, postgres,
    remotes, sqlite,
};

const MAX_PATH_BYTES: usize = 4096;
const MAX_TRANSFER_ID_BYTES: usize = 64;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BackupRequest {
    pub connection: String,
    pub compress: bool,
    pub recipients: Vec<String>,
    pub recipients_file: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum BackupEvent {
    Job { id: String, state: &'static str },
    Stage { stage: &'static str },
    Bytes { written: u64 },
}

pub type BackupSink = Arc<dyn Fn(BackupEvent) + Send + Sync>;

impl From<Progress> for BackupEvent {
    fn from(progress: Progress) -> Self {
        match progress {
            Progress::Stage(stage) => Self::Stage {
                stage: stage.as_str(),
            },
            Progress::BytesWritten(written) => Self::Bytes { written },
        }
    }
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BackupResult {
    pub id: String,
    pub file: String,
    pub size_bytes: u64,
    pub sha256: String,
    pub compressed: bool,
    pub encrypted: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Artifact {
    pub id: String,
    pub started_at: String,
    pub status: OperationStatus,
    pub file: Option<String>,
    pub size_bytes: Option<u64>,
    pub compressed: bool,
    pub encrypted: bool,
    pub error_code: Option<&'static str>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Verification {
    pub id: String,
    pub file: String,
    pub sha256: String,
    pub checksum_verified: bool,
    pub objects: usize,
    pub tables: usize,
    pub compressed: bool,
    pub encrypted: bool,
    pub manifest_version: Option<u32>,
    pub created_at: Option<String>,
}

#[derive(Debug, Default)]
pub struct Running(Mutex<HashMap<String, Cancellation>>);

impl Running {
    pub fn track(&self, job: &Job) -> Result<RunningGuard<'_>, BridgeError> {
        self.insert(job.id().to_owned(), job.cancellation())
    }

    pub fn track_transfer(
        &self,
        id: &str,
        cancellation: Cancellation,
    ) -> Result<RunningGuard<'_>, BridgeError> {
        if id.is_empty() || id.len() > MAX_TRANSFER_ID_BYTES {
            return Err(BridgeError::invalid("transfer"));
        }
        self.insert(transfer_key(id), cancellation)
    }

    pub fn cancel_transfer(&self, id: &str) -> bool {
        self.cancel(&transfer_key(id))
    }

    fn insert(
        &self,
        id: String,
        cancellation: Cancellation,
    ) -> Result<RunningGuard<'_>, BridgeError> {
        let mut jobs = self.0.lock().map_err(|_| BridgeError::internal())?;
        if jobs.contains_key(&id) {
            return Err(BridgeError::internal());
        }
        jobs.insert(id.clone(), cancellation);
        Ok(RunningGuard { running: self, id })
    }

    pub fn cancel(&self, id: &str) -> bool {
        let Ok(jobs) = self.0.lock() else {
            return false;
        };
        let Some(cancellation) = jobs.get(id) else {
            return false;
        };
        cancellation.cancel();
        true
    }
}

pub struct RunningGuard<'a> {
    running: &'a Running,
    id: String,
}

impl Drop for RunningGuard<'_> {
    fn drop(&mut self) {
        if let Ok(mut jobs) = self.running.0.lock() {
            jobs.remove(&self.id);
        }
    }
}

fn transfer_key(id: &str) -> String {
    format!("transfer:{id}")
}

enum Source {
    File(PathBuf),
    Server {
        config: ServerConfig,
        password: Password,
        secret_ref: String,
    },
}

struct Prepared {
    source: Source,
    database_key: String,
    output_dir: PathBuf,
    runner: RunnerChoice,
}

pub async fn enqueue(
    history_path: PathBuf,
    kind: JobKind,
    connection: String,
    schedule: Option<String>,
    cancellation: Cancellation,
) -> Result<Job, BridgeError> {
    if !is_valid_profile_name(&connection) {
        return Err(BridgeError::invalid("connection"));
    }
    blocking(move || {
        let new = NewJob {
            kind,
            connection: &connection,
            schedule: schedule.as_deref(),
        };
        Job::enqueue(&history_path, &new, cancellation).map_err(bridge)
    })
    .await
}

#[derive(Debug, Clone, Default)]
pub struct Overrides {
    pub output_dir: Option<PathBuf>,
    pub runner: Option<RunnerChoice>,
    pub remote: Option<String>,
}

pub async fn start<K>(
    job: Job,
    keychain: K,
    request: BackupRequest,
    progress: BackupSink,
) -> Result<BackupResult, BridgeError>
where
    K: CredentialStore + Send + 'static,
{
    start_with(job, keychain, request, Overrides::default(), progress).await
}

pub async fn start_with<K>(
    mut job: Job,
    keychain: K,
    request: BackupRequest,
    overrides: Overrides,
    progress: BackupSink,
) -> Result<BackupResult, BridgeError>
where
    K: CredentialStore + Send + 'static,
{
    let result = execute(&mut job, keychain, request, overrides, progress).await;
    finish_job(job, result).await
}

async fn execute<K>(
    job: &mut Job,
    keychain: K,
    request: BackupRequest,
    overrides: Overrides,
    progress: BackupSink,
) -> Result<BackupResult, BridgeError>
where
    K: CredentialStore + Send + 'static,
{
    let notify = |id: &str, state: JobState| {
        progress(BackupEvent::Job {
            id: id.to_owned(),
            state: state.as_str(),
        });
    };
    notify(job.id(), JobState::Queued);
    let history_path = job.history_path().to_owned();
    let name = request.connection.clone();
    let remote = overrides.remote;
    let (mut prepared, remote) = blocking(move || {
        let prepared = prepare(&history_path, &keychain, &name)?;
        let remote = remote
            .map(|name| {
                remotes::open(&History::open(&history_path)?, &keychain, &name).map_err(bridge)
            })
            .transpose()?;
        Ok((prepared, remote))
    })
    .await?;
    if let Some(output_dir) = overrides.output_dir {
        prepared.output_dir = output_dir;
    }
    if let Some(runner) = overrides.runner {
        prepared.runner = runner;
    }
    let engine = match &prepared.source {
        Source::File(_) => DatabaseEngine::Sqlite,
        Source::Server { config, .. } => config.engine(),
    };
    let encoding = encoding(engine, &request)?;
    job.admit(&prepared.database_key).await.map_err(bridge)?;
    notify(job.id(), JobState::Running);
    let cancellation = job.cancellation();
    let sink: Arc<dyn ProgressSink> =
        Arc::new(move |update: Progress| progress(BackupEvent::from(update)));
    let canceled = cancellation.clone();
    let result = on_blocking_runtime(move || run(prepared, encoding, canceled, sink)).await?;
    if let Some(remote) = remote {
        remotes::upload(&remote, Path::new(&result.file), &cancellation)
            .await
            .map_err(bridge)?;
    }
    Ok(result)
}

pub(super) async fn finish_job<T>(
    job: Job,
    result: Result<T, BridgeError>,
) -> Result<T, BridgeError>
where
    T: Send + 'static,
{
    blocking(move || {
        let code = result.as_ref().err().map(BridgeError::code);
        if let Err(error) = job.finish(code) {
            tracing::warn!(%error, "falha ao registrar o fim do job");
        }
        result
    })
    .await
}

pub async fn artifacts(
    history_path: PathBuf,
    connection: String,
) -> Result<Vec<Artifact>, BridgeError> {
    if !is_valid_profile_name(&connection) {
        return Err(BridgeError::invalid("connection"));
    }
    let summaries = blocking(move || connection_backups(&history_path, &connection)).await?;
    let mut artifacts = Vec::with_capacity(summaries.len());
    for summary in summaries {
        let location = summary.location.clone();
        let size_bytes = summary.size_bytes;
        let (_, item) = backup_item(summary)?;
        let manifest = match &location {
            Some(file) => read_metadata(Path::new(file)).await.ok().flatten(),
            None => None,
        };
        artifacts.push(Artifact {
            id: item.id,
            started_at: item.started_at,
            status: item.status,
            file: location,
            size_bytes,
            compressed: manifest.as_ref().is_some_and(|m| m.compression.is_some()),
            encrypted: manifest.as_ref().is_some_and(|m| m.encryption.is_some()),
            error_code: item.error_code.or_else(|| failed_code(item.status)),
        });
    }
    Ok(artifacts)
}

pub async fn verify(
    history_path: PathBuf,
    id: String,
    identity: Option<String>,
) -> Result<Verification, BridgeError> {
    if let Some(identity) = &identity
        && !is_absolute_path(identity)
    {
        return Err(BridgeError::invalid("identity"));
    }
    on_blocking_runtime(move || verify_backup(history_path, id, identity, None)).await
}

pub async fn generate_key(path: String) -> Result<String, BridgeError> {
    if !is_absolute_path(&path) {
        return Err(BridgeError::invalid("path"));
    }
    blocking(move || generate_identity(Path::new(&path)).map_err(|error| key_file_error(&error)))
        .await
}

pub async fn public_keys(path: String) -> Result<Vec<String>, BridgeError> {
    if !is_absolute_path(&path) {
        return Err(BridgeError::invalid("path"));
    }
    blocking(move || {
        Identities::read_file(Path::new(&path))
            .map(|identities| identities.public_keys())
            .map_err(|_| BridgeError::invalid("path"))
    })
    .await
}

pub(super) async fn on_blocking_runtime<T, F, Fut>(task: F) -> Result<T, BridgeError>
where
    T: Send + 'static,
    F: FnOnce() -> Fut + Send + 'static,
    Fut: Future<Output = Result<T, BridgeError>>,
{
    let handle = tokio::runtime::Handle::current();
    tokio::task::spawn_blocking(move || handle.block_on(task()))
        .await
        .map_err(|_| BridgeError::internal())?
}

fn prepare(
    history_path: &Path,
    keychain: &dyn CredentialStore,
    name: &str,
) -> Result<Prepared, BridgeError> {
    let history = History::open(history_path)?;
    let settings = settings(&history, history_path)?;
    let output_dir = PathBuf::from(&settings.backup_directory).join(name);
    let runner = settings.runner.choice();
    if let Some(file) = history.get_sqlite_profile(name)? {
        return Ok(Prepared {
            database_key: file_key(Path::new(&file.path)),
            source: Source::File(PathBuf::from(file.path)),
            output_dir,
            runner,
        });
    }
    let Some(profile) = history.get_profile(name)? else {
        return Err(not_found());
    };
    let config = stored_config(&profile)?;
    let password = stored_password(&profile, keychain)?;
    let secret_ref = match &profile.password_file {
        Some(file) if !profile.keyring => SecretSource::File(PathBuf::from(file)),
        _ => SecretSource::Keyring(profile.name.clone()),
    }
    .secret_ref();
    Ok(Prepared {
        database_key: server_key(&profile.host, profile.port, &profile.database_name),
        source: Source::Server {
            config,
            password,
            secret_ref,
        },
        output_dir,
        runner,
    })
}

pub(crate) fn encoding(
    engine: DatabaseEngine,
    request: &BackupRequest,
) -> Result<Encoding, BridgeError> {
    let compression =
        (request.compress && engine != DatabaseEngine::Postgres).then_some(Compression::Zstd);
    let mut recipients = Recipients::default();
    for key in &request.recipients {
        recipients
            .add_key(key)
            .map_err(|_| BridgeError::invalid("recipients"))?;
    }
    if let Some(file) = &request.recipients_file {
        if !is_absolute_path(file) {
            return Err(BridgeError::invalid("recipientsFile"));
        }
        recipients
            .add_file(Path::new(file))
            .map_err(|_| BridgeError::invalid("recipientsFile"))?;
    }
    Ok(Encoding::new(compression, recipients))
}

async fn run(
    prepared: Prepared,
    encoding: Encoding,
    cancellation: Cancellation,
    progress: Arc<dyn ProgressSink>,
) -> Result<BackupResult, BridgeError> {
    let Prepared {
        source,
        output_dir,
        runner,
        ..
    } = prepared;
    let output_dir = Some(output_dir);
    let sink = progress.as_ref();
    let (id, artifact) = match source {
        Source::File(source) => {
            let request = sqlite::BackupRequest {
                source,
                output_dir,
                timeout: None,
                encoding,
            };
            let outcome = sqlite::prepare_backup(request)
                .await
                .map_err(bridge)?
                .run(&cancellation, sink)
                .await
                .map_err(bridge)?;
            (outcome.execution_id, outcome.artifact)
        }
        Source::Server {
            config: ServerConfig::Postgres(config),
            password,
            secret_ref,
        } => {
            let request = postgres::backup::BackupRequest {
                config,
                password,
                secret_ref,
                output_dir,
                runner,
                timeout: None,
                encoding,
            };
            let outcome = postgres::backup::prepare(request)
                .await
                .map_err(bridge)?
                .run(&cancellation, sink)
                .await
                .map_err(bridge)?;
            (outcome.execution_id, outcome.artifact)
        }
        Source::Server {
            config: ServerConfig::Mysql(flavor, config),
            password,
            secret_ref,
        } => {
            let request = mysql::BackupRequest {
                flavor,
                config,
                password,
                secret_ref,
                output_dir,
                runner,
                timeout: None,
                encoding,
            };
            let outcome = mysql::prepare_backup(request)
                .await
                .map_err(bridge)?
                .run(&cancellation, sink)
                .await
                .map_err(bridge)?;
            (outcome.execution_id, outcome.artifact)
        }
        Source::Server {
            config: ServerConfig::Mongo(config),
            password,
            secret_ref,
        } => {
            let request = mongo::BackupRequest {
                config,
                password,
                secret_ref,
                output_dir,
                runner,
                timeout: None,
                encoding,
            };
            let outcome = mongo::prepare_backup(request)
                .await
                .map_err(bridge)?
                .run(&cancellation, sink)
                .await
                .map_err(bridge)?;
            (outcome.execution_id, outcome.artifact)
        }
    };
    Ok(backup_result(id, &artifact))
}

pub(super) async fn verify_backup(
    history_path: PathBuf,
    id: String,
    identity: Option<String>,
    expected: Option<DatabaseEngine>,
) -> Result<Verification, BridgeError> {
    let history = History::open(&history_path)?;
    let Some(record) = history.get_artifacts(&id)?.into_iter().next() else {
        return Err(BridgeError::new(ErrorCode::BackupMissing));
    };
    let file = PathBuf::from(&record.location);
    check_restore_source(&file)
        .await
        .map_err(|_| BridgeError::new(ErrorCode::BackupMissing))?;
    let cancellation = Cancellation::new();
    let identity = identity.map(PathBuf::from);
    let opened = open_backup(&file, identity.as_deref(), "backup.verify", &cancellation)
        .await
        .map_err(bridge)?;
    let readable = opened.path();
    let engine = detect_engine(readable)
        .await
        .map_err(bridge)?
        .unwrap_or(DatabaseEngine::Postgres);
    if expected.is_some_and(|expected| expected != engine) {
        return Err(BridgeError::new(ErrorCode::EngineMismatch));
    }
    let verified = verify_checksum(readable, &file, &history, false, engine)
        .await
        .map_err(bridge)?;
    let runner = settings(&history, &history_path)?.runner.choice();
    let found = structure(engine, readable, &verified, runner)
        .await
        .map_err(bridge)?;
    let encoded = opened.encoded_manifest();
    let manifest = encoded.or(verified.manifest.as_ref());
    Ok(Verification {
        id,
        file: file.display().to_string(),
        sha256: encoded.map_or_else(|| verified.sha256.clone(), |m| m.sha256.clone()),
        checksum_verified: verified.matched_reference,
        objects: found.objects,
        tables: found.tables,
        compressed: encoded.is_some_and(|m| m.compression.is_some()),
        encrypted: encoded.is_some_and(|m| m.encryption.is_some()),
        manifest_version: manifest.map(|m| m.manifest_version),
        created_at: manifest.map(|m| m.created_at.clone()),
    })
}

pub(super) fn connection_backups(
    history_path: &Path,
    name: &str,
) -> Result<Vec<BackupSummary>, BridgeError> {
    let history = History::open(history_path)?;
    if let Some(file) = history.get_sqlite_profile(name)? {
        let summaries = history.list_backups(HISTORY_LIMIT, Some(&file.path))?;
        return Ok(summaries
            .into_iter()
            .filter(|summary| summary.engine == DatabaseEngine::Sqlite.as_str())
            .collect());
    }
    let Some(profile) = history.get_profile(name)? else {
        return Err(not_found());
    };
    let summaries = history.list_backups(HISTORY_LIMIT, Some(&profile.database_name))?;
    Ok(summaries
        .into_iter()
        .filter(|summary| {
            summary.engine == profile.engine
                && summary.host.as_deref() == Some(profile.host.as_str())
                && summary.port == Some(profile.port)
        })
        .collect())
}

fn failed_code(status: OperationStatus) -> Option<&'static str> {
    (status == OperationStatus::Failed).then(|| ErrorCode::BackupFailed.as_str())
}

fn backup_result(id: String, artifact: &StoredArtifact) -> BackupResult {
    let encoding = artifact.encoding.as_ref();
    BackupResult {
        id,
        file: artifact.path.display().to_string(),
        size_bytes: artifact.size_bytes,
        sha256: artifact.sha256.clone(),
        compressed: encoding.is_some_and(|e| e.compression.is_some()),
        encrypted: encoding.is_some_and(|e| e.encryption.is_some()),
    }
}

pub(super) fn is_absolute_path(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= MAX_PATH_BYTES
        && !path.contains('\0')
        && Path::new(path).is_absolute()
}

fn key_file_error(error: &StorageError) -> BridgeError {
    if matches!(error, StorageError::AlreadyExists(_)) {
        return BridgeError::invalid("path").with_param("reason", "exists");
    }
    BridgeError::internal()
}

pub(super) fn bridge(error: OperationError) -> BridgeError {
    BridgeError::from(&error)
}

#[cfg(test)]
mod tests {
    use database_backup_history::{
        ConnectionProfile, DATABASE_FILE, ExecutionStatus, JobStatus, NewArtifact, NewConnection,
    };
    use serde_json::Value;
    use tempfile::TempDir;

    use super::*;
    use crate::Stage;

    const CONTRACT: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../apps/desktop/src/app/core/tauri/contract"
    );

    fn fixture(name: &str) -> Value {
        let path = format!("{CONTRACT}/{name}");
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap()
    }

    fn json_of<T: Serialize>(value: &T) -> Value {
        serde_json::to_value(value).unwrap()
    }

    fn request(recipients: &[&str], recipients_file: Option<&str>) -> BackupRequest {
        BackupRequest {
            connection: "prod".to_owned(),
            compress: true,
            recipients: recipients.iter().map(|key| (*key).to_owned()).collect(),
            recipients_file: recipients_file.map(str::to_owned),
        }
    }

    fn record_backup(history: &History, host: &str, status: ExecutionStatus) -> String {
        let connection = history
            .upsert_connection(&NewConnection {
                display_name: host,
                engine: "postgres",
                host: Some(host),
                port: Some(5432),
                database_name: "app",
                username: Some("backup"),
                secret_ref: None,
            })
            .unwrap();
        let job = history.create_job(&connection, "app-full").unwrap();
        let execution = history.start_execution(&job).unwrap();
        if status == ExecutionStatus::Succeeded {
            let checksum = "a".repeat(64);
            let artifact = NewArtifact {
                location: "/srv/backups/prod/app.dump",
                format: "pg_dump-custom",
                size_bytes: 2048,
                checksum_sha256: Some(&checksum),
                tool_version: None,
            };
            history.add_artifact(&execution, &artifact).unwrap();
        }
        history.finish_execution(&execution, status, None).unwrap();
        execution
    }

    #[test]
    fn responses_and_progress_events_match_the_angular_contract() {
        let events = [
            BackupEvent::Job {
                id: "job-1".to_owned(),
                state: JobState::Queued.as_str(),
            },
            BackupEvent::Job {
                id: "job-1".to_owned(),
                state: JobState::Running.as_str(),
            },
            BackupEvent::from(Progress::Stage(Stage::Dump)),
            BackupEvent::from(Progress::BytesWritten(1_048_576)),
        ];
        assert_eq!(json_of(&events), fixture("backup-events.json"));

        let result = BackupResult {
            id: "bkp-1".to_owned(),
            file: "/srv/backups/prod/app-20261130T120000Z.dump".to_owned(),
            size_bytes: 2048,
            sha256: "a".repeat(64),
            compressed: false,
            encrypted: true,
        };
        assert_eq!(json_of(&result), fixture("backup-result.json"));

        let verification = Verification {
            id: "bkp-1".to_owned(),
            file: "/srv/backups/prod/app-20261130T120000Z.dump".to_owned(),
            sha256: "a".repeat(64),
            checksum_verified: true,
            objects: 12,
            tables: 4,
            compressed: false,
            encrypted: true,
            manifest_version: Some(3),
            created_at: Some("2026-11-30T12:00:00Z".to_owned()),
        };
        assert_eq!(json_of(&verification), fixture("verification.json"));

        let artifacts = [
            Artifact {
                id: "bkp-1".to_owned(),
                started_at: "2026-11-30T12:00:00Z".to_owned(),
                status: OperationStatus::Verified,
                file: Some("/srv/backups/prod/app-20261130T120000Z.dump".to_owned()),
                size_bytes: Some(2048),
                compressed: false,
                encrypted: true,
                error_code: None,
            },
            Artifact {
                id: "bkp-2".to_owned(),
                started_at: "2026-11-29T22:05:00Z".to_owned(),
                status: OperationStatus::Failed,
                file: None,
                size_bytes: None,
                compressed: false,
                encrypted: false,
                error_code: Some("backup_failed"),
            },
        ];
        assert_eq!(json_of(&artifacts), fixture("artifacts.json"));
    }

    #[test]
    fn a_transfer_is_canceled_by_its_own_id_and_leaves_when_it_ends() {
        let running = Running::default();
        let cancellation = Cancellation::new();
        assert!(running.track_transfer("", Cancellation::new()).is_err());
        let guard = running.track_transfer("t-1", cancellation.clone()).unwrap();
        assert!(running.track_transfer("t-1", Cancellation::new()).is_err());

        assert!(!running.cancel("t-1"));
        assert!(!running.cancel_transfer("t-2"));
        assert!(!cancellation.is_canceled());
        assert!(running.cancel_transfer("t-1"));
        assert!(cancellation.is_canceled());

        drop(guard);
        assert!(!running.cancel_transfer("t-1"));
    }

    #[tokio::test]
    async fn cancel_reaches_only_the_chosen_job_while_it_exists() {
        let dir = TempDir::new().unwrap();
        let running = Running::default();
        let mut jobs = Vec::new();
        for _ in 0..2 {
            let job = enqueue(
                dir.path().join(DATABASE_FILE),
                JobKind::Backup,
                "prod".to_owned(),
                None,
                Cancellation::new(),
            )
            .await
            .unwrap();
            jobs.push(job);
        }
        let first = running.track(&jobs[0]).unwrap();
        let _second = running.track(&jobs[1]).unwrap();

        assert!(!running.cancel("outro"));
        assert!(running.cancel(jobs[0].id()));
        assert!(jobs[0].cancellation().is_canceled());
        assert!(!jobs[1].cancellation().is_canceled());

        drop(first);
        assert!(!running.cancel(jobs[0].id()));
    }

    #[tokio::test]
    async fn a_backup_that_fails_before_the_dump_is_recorded_in_the_job() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join(DATABASE_FILE);
        let job = enqueue(
            path.clone(),
            JobKind::Backup,
            "prod".to_owned(),
            None,
            Cancellation::new(),
        )
        .await
        .unwrap();

        let error = start(
            job,
            crate::keychain::Keychain::system(),
            request(&[], None),
            Arc::new(|_| {}),
        )
        .await
        .unwrap_err();

        assert_eq!(json_of(&error)["params"]["reason"], "missing");
        let jobs = History::open(&path).unwrap().list_jobs(10).unwrap();
        assert_eq!(jobs[0].status, JobStatus::Failed);
        assert_eq!(jobs[0].error_code.as_deref(), Some("invalid_input"));
    }

    #[test]
    fn recipients_are_checked_before_the_backup_starts() {
        let invalid = encoding(DatabaseEngine::Mysql, &request(&["age1nao-e-chave"], None));
        let Err(error) = invalid else {
            panic!("chave inválida deveria ser recusada");
        };
        assert_eq!(json_of(&error)["params"]["field"], "recipients");

        let relative = encoding(DatabaseEngine::Mysql, &request(&[], Some("chaves.txt")));
        let Err(error) = relative else {
            panic!("arquivo relativo deveria ser recusado");
        };
        assert_eq!(json_of(&error)["params"]["field"], "recipientsFile");

        assert!(encoding(DatabaseEngine::Postgres, &request(&[], None)).is_ok());
    }

    #[tokio::test]
    async fn keys_are_generated_once_and_only_the_public_key_comes_back() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("backup.key").display().to_string();

        let public = generate_key(path.clone()).await.unwrap();

        assert!(public.starts_with("age1"));
        assert!(!public.contains("AGE-SECRET-KEY"));
        assert_eq!(public_keys(path.clone()).await.unwrap(), [public]);
        let again = generate_key(path).await.unwrap_err();
        assert_eq!(json_of(&again)["params"]["reason"], "exists");
        let relative = generate_key("backup.key".to_owned()).await.unwrap_err();
        assert_eq!(json_of(&relative)["params"]["field"], "path");
    }

    #[tokio::test]
    async fn backups_are_listed_only_for_the_chosen_connection() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join(DATABASE_FILE);
        let history = History::open(&path).unwrap();
        history
            .add_profile(&ConnectionProfile {
                name: "prod".to_owned(),
                engine: "postgres".to_owned(),
                host: "localhost".to_owned(),
                port: 5432,
                database_name: "app".to_owned(),
                username: "backup".to_owned(),
                tls: "auto".to_owned(),
                auth_database: None,
                password_file: None,
                keyring: true,
            })
            .unwrap();
        let verified = record_backup(&history, "localhost", ExecutionStatus::Succeeded);
        let failed = record_backup(&history, "localhost", ExecutionStatus::Failed);
        record_backup(&history, "db.example.org", ExecutionStatus::Succeeded);

        let listed = artifacts(path.clone(), "prod".to_owned()).await.unwrap();

        let ids: Vec<&str> = listed.iter().map(|artifact| artifact.id.as_str()).collect();
        assert_eq!(ids.len(), 2);
        assert!(ids.contains(&verified.as_str()));
        assert!(ids.contains(&failed.as_str()));
        let failure = listed
            .iter()
            .find(|artifact| artifact.id == failed)
            .unwrap();
        assert_eq!(failure.status, OperationStatus::Failed);
        assert_eq!(failure.error_code, Some("backup_failed"));
        let missing = artifacts(path, "outra".to_owned()).await.unwrap_err();
        assert_eq!(json_of(&missing)["params"]["reason"], "missing");
    }
}
