use std::path::{Path, PathBuf};

use database_backup_core::CredentialStore;
use database_backup_history::{
    ExecutionStatus, History, NewArtifact, NewConnection, is_valid_profile_name,
};
use database_backup_storage::{
    RemoteStore, Retention, StoredMetadata, check_restore_source, read_metadata,
};
use serde::{Deserialize, Serialize};

use super::backups::bridge;
use super::connections::{SecretText, blocking, not_found};
use super::{BridgeError, Engine, settings, started_at};
use crate::{Cancellation, ErrorCode, remotes};

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Remote {
    pub name: String,
    pub bucket: String,
    pub region: String,
    pub prefix: String,
    pub endpoint: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NewRemote {
    pub name: String,
    pub bucket: String,
    pub region: String,
    pub prefix: String,
    pub endpoint: Option<String>,
    pub access_key_id: String,
    pub secret_access_key: SecretText,
    pub test: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RemoteBackup {
    pub name: String,
    pub engine: Engine,
    pub database: String,
    pub host: Option<String>,
    pub created_at: String,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RemoteBackups {
    pub backups: Vec<RemoteBackup>,
    pub ignored: usize,
}

#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RetentionRule {
    pub keep_last: usize,
    pub older_than_days: Option<u32>,
}

struct Origin {
    engine: String,
    host: Option<String>,
    port: Option<u16>,
    database: String,
}

pub fn list(history: &History) -> Result<Vec<Remote>, BridgeError> {
    Ok(history
        .list_remotes()?
        .into_iter()
        .map(|remote| Remote {
            name: remote.name,
            bucket: remote.bucket,
            region: remote.region,
            prefix: remote.prefix,
            endpoint: remote.endpoint,
        })
        .collect())
}

pub async fn add<K>(
    history_path: PathBuf,
    keychain: K,
    input: NewRemote,
) -> Result<Vec<Remote>, BridgeError>
where
    K: CredentialStore + Send + 'static,
{
    let secret = input
        .secret_access_key
        .into_password()
        .ok_or_else(|| BridgeError::invalid("secretAccessKey"))?;
    let remote = database_backup_history::Remote {
        name: input.name,
        bucket: input.bucket,
        region: input.region,
        prefix: input.prefix,
        endpoint: input.endpoint.filter(|endpoint| !endpoint.is_empty()),
        access_key_id: input.access_key_id,
        credential_file: None,
        keyring: true,
    };
    if !is_valid_profile_name(&remote.name) {
        return Err(BridgeError::invalid("name"));
    }
    if let Some(field) = remotes::invalid_field(&remote) {
        return Err(BridgeError::invalid(field));
    }
    let (remote, history_path) = blocking(move || {
        if History::open(&history_path)?
            .get_remote(&remote.name)?
            .is_some()
        {
            return Err(BridgeError::invalid("name").with_param("reason", "exists"));
        }
        Ok((remote, history_path))
    })
    .await?;
    if input.test {
        let store = remotes::connect(&remote, &secret).map_err(bridge)?;
        remotes::check(&store).await.map_err(bridge)?;
    }
    blocking(move || {
        let history = History::open(&history_path)?;
        remotes::save(&history, &keychain, &remote, &secret).map_err(bridge)?;
        list(&history)
    })
    .await
}

pub async fn test<K>(history_path: PathBuf, keychain: K, name: String) -> Result<(), BridgeError>
where
    K: CredentialStore + Send + 'static,
{
    let store = blocking(move || {
        remotes::open(&History::open(&history_path)?, &keychain, &name).map_err(bridge)
    })
    .await?;
    remotes::check(&store).await.map_err(bridge)
}

pub async fn remove<K>(
    history_path: PathBuf,
    keychain: K,
    name: String,
) -> Result<Vec<Remote>, BridgeError>
where
    K: CredentialStore + Send + 'static,
{
    blocking(move || {
        let history = History::open(&history_path)?;
        let in_use = history
            .list_schedules()?
            .iter()
            .any(|schedule| schedule.remote.as_deref() == Some(name.as_str()));
        if in_use {
            return Err(BridgeError::invalid("name").with_param("reason", "in_use"));
        }
        remotes::remove(&history, &keychain, &name).map_err(bridge)?;
        list(&history)
    })
    .await
}

pub async fn upload<K>(
    history_path: PathBuf,
    keychain: K,
    name: String,
    backup: String,
    cancellation: Cancellation,
) -> Result<(), BridgeError>
where
    K: CredentialStore + Send + 'static,
{
    let (store, file) = blocking(move || {
        let history = History::open(&history_path)?;
        let Some(record) = history.get_artifacts(&backup)?.into_iter().next() else {
            return Err(BridgeError::new(ErrorCode::BackupMissing));
        };
        let store = remotes::open(&history, &keychain, &name).map_err(bridge)?;
        Ok((store, PathBuf::from(record.location)))
    })
    .await?;
    check_restore_source(&file)
        .await
        .map_err(|_| BridgeError::new(ErrorCode::BackupMissing))?;
    remotes::upload(&store, &file, &cancellation)
        .await
        .map_err(|error| match error.code() {
            ErrorCode::InvalidInput => {
                BridgeError::invalid("backup").with_param("reason", "exists")
            }
            _ => bridge(error),
        })?;
    Ok(())
}

pub async fn backups<K>(
    history_path: PathBuf,
    keychain: K,
    name: String,
) -> Result<RemoteBackups, BridgeError>
where
    K: CredentialStore + Send + 'static,
{
    let store = open(history_path, keychain, name).await?;
    let listing = remotes::list(&store).await.map_err(bridge)?;
    let mut ignored = listing.ignored;
    let mut backups = Vec::with_capacity(listing.backups.len());
    for backup in listing.backups {
        match remote_backup(backup) {
            Ok(backup) => backups.push(backup),
            Err(_) => ignored += 1,
        }
    }
    Ok(RemoteBackups { backups, ignored })
}

pub async fn download<K>(
    history_path: PathBuf,
    keychain: K,
    name: String,
    backup: String,
    connection: String,
    cancellation: Cancellation,
) -> Result<String, BridgeError>
where
    K: CredentialStore + Send + 'static,
{
    if !is_valid_profile_name(&connection) {
        return Err(BridgeError::invalid("connection"));
    }
    let (origin, directory) = {
        let history_path = history_path.clone();
        let connection = connection.clone();
        blocking(move || {
            let history = History::open(&history_path)?;
            let directory = settings(&history, &history_path)?.backup_directory;
            let origin = origin(&history, &connection)?;
            Ok((origin, PathBuf::from(directory).join(connection)))
        })
        .await?
    };
    let store = open(history_path.clone(), keychain, name).await?;
    let described = remotes::stored_backup(&store, &backup)
        .await
        .map_err(bridge)?;
    if described.engine != origin.engine {
        return Err(BridgeError::new(ErrorCode::EngineMismatch));
    }
    let file = remotes::download(&store, &backup, &directory, &cancellation)
        .await
        .map_err(|error| match error.code() {
            ErrorCode::InvalidInput => {
                BridgeError::invalid("backup").with_param("reason", "exists")
            }
            _ => bridge(error),
        })?;
    let manifest = read_metadata(&file)
        .await
        .ok()
        .flatten()
        .ok_or_else(|| BridgeError::new(ErrorCode::ChecksumMissing))?;
    blocking(move || {
        let history = History::open(&history_path)?;
        record_download(&history, &connection, &origin, &file, &manifest)
    })
    .await
}

pub async fn prune_plan<K>(
    history_path: PathBuf,
    keychain: K,
    name: String,
    rule: RetentionRule,
) -> Result<Vec<RemoteBackup>, BridgeError>
where
    K: CredentialStore + Send + 'static,
{
    let retention = retention(rule)?;
    let store = open(history_path, keychain, name).await?;
    remotes::plan_prune(&store, retention)
        .await
        .map_err(bridge)?
        .selected
        .into_iter()
        .map(remote_backup)
        .collect()
}

pub async fn prune<K>(
    history_path: PathBuf,
    keychain: K,
    name: String,
    rule: RetentionRule,
    confirmed: Vec<String>,
) -> Result<(), BridgeError>
where
    K: CredentialStore + Send + 'static,
{
    let retention = retention(rule)?;
    let store = open(history_path, keychain, name).await?;
    let mut plan = remotes::plan_prune(&store, retention)
        .await
        .map_err(bridge)?;
    let selected = plan
        .selected
        .iter()
        .map(|backup| backup.name.clone())
        .collect();
    if !same_names(selected, confirmed) {
        return Err(BridgeError::invalid("backups").with_param("reason", "changed"));
    }
    remotes::apply_prune(&store, &mut plan)
        .await
        .map_err(bridge)
}

async fn open<K>(
    history_path: PathBuf,
    keychain: K,
    name: String,
) -> Result<RemoteStore, BridgeError>
where
    K: CredentialStore + Send + 'static,
{
    blocking(move || {
        remotes::open(&History::open(&history_path)?, &keychain, &name).map_err(bridge)
    })
    .await
}

fn retention(rule: RetentionRule) -> Result<Retention, BridgeError> {
    if rule.keep_last == 0 {
        return Err(BridgeError::invalid("keepLast"));
    }
    Ok(Retention {
        keep_last: rule.keep_last,
        older_than_days: rule.older_than_days,
    })
}

fn same_names(mut selected: Vec<String>, mut confirmed: Vec<String>) -> bool {
    selected.sort_unstable();
    confirmed.sort_unstable();
    selected == confirmed
}

fn remote_backup(
    backup: database_backup_storage::RemoteBackup,
) -> Result<RemoteBackup, BridgeError> {
    Ok(RemoteBackup {
        engine: Engine::parse(&backup.engine)?,
        name: backup.name,
        database: backup.database,
        host: backup.host,
        created_at: started_at(backup.created_at)?,
        size_bytes: backup.size_bytes,
    })
}

fn origin(history: &History, connection: &str) -> Result<Origin, BridgeError> {
    if let Some(file) = history.get_sqlite_profile(connection)? {
        return Ok(Origin {
            engine: Engine::Sqlite.as_profile().to_owned(),
            host: None,
            port: None,
            database: file.path,
        });
    }
    let profile = history.get_profile(connection)?.ok_or_else(not_found)?;
    Ok(Origin {
        engine: profile.engine,
        host: Some(profile.host),
        port: Some(profile.port),
        database: profile.database_name,
    })
}

fn record_download(
    history: &History,
    connection: &str,
    origin: &Origin,
    file: &Path,
    manifest: &StoredMetadata,
) -> Result<String, BridgeError> {
    let location = file.to_str().ok_or_else(BridgeError::internal)?;
    let connection_id = history.upsert_connection(&NewConnection {
        display_name: &format!("s3:{connection}"),
        engine: &origin.engine,
        host: origin.host.as_deref(),
        port: origin.port,
        database_name: &origin.database,
        username: None,
        secret_ref: None,
    })?;
    let job = history.create_job(&connection_id, "s3-download")?;
    let execution = history.start_execution(&job)?;
    history.add_artifact(
        &execution,
        &NewArtifact {
            location,
            format: &manifest.format,
            size_bytes: manifest.size_bytes,
            checksum_sha256: Some(&manifest.sha256),
            tool_version: None,
        },
    )?;
    history.finish_execution(&execution, ExecutionStatus::Succeeded, None)?;
    Ok(execution)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use database_backup_history::DATABASE_FILE;
    use keyring_core::mock;
    use serde_json::{Value, json};
    use tempfile::TempDir;

    use super::*;
    use crate::keychain::Keychain;

    const NEW_REMOTE: &str = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../apps/desktop/src/app/core/tauri/contract/new-remote.json"
    ));
    const REMOTES: &str = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../apps/desktop/src/app/core/tauri/contract/remotes.json"
    ));

    fn setup() -> (TempDir, PathBuf, Keychain) {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join(DATABASE_FILE);
        History::open(&path).unwrap();
        let store: Arc<keyring_core::CredentialStore> = mock::Store::new().unwrap();
        (dir, path, Keychain::with_store(store))
    }

    fn input(change: &[(&str, Value)]) -> NewRemote {
        let mut value: Value = serde_json::from_str(NEW_REMOTE).unwrap();
        for (key, changed) in change {
            value[*key] = changed.clone();
        }
        serde_json::from_value(value).unwrap()
    }

    #[tokio::test]
    async fn a_remote_matches_the_contract_and_leaves_with_its_secret() {
        let (_dir, path, keychain) = setup();
        assert!(!format!("{:?}", input(&[])).contains("chave-secreta-de-exemplo"));

        let saved = add(path.clone(), keychain.clone(), input(&[]))
            .await
            .unwrap();
        let expected: Value = serde_json::from_str(REMOTES).unwrap();
        assert_eq!(serde_json::to_value(&saved).unwrap(), expected);

        let again = add(path.clone(), keychain.clone(), input(&[]))
            .await
            .unwrap_err();
        assert_eq!(
            serde_json::to_value(again).unwrap(),
            json!({ "code": "invalid_input", "params": { "field": "name", "reason": "exists" } })
        );
        let missing = upload(
            path.clone(),
            keychain.clone(),
            "nuvem".to_owned(),
            "bkp-0".to_owned(),
            Cancellation::new(),
        )
        .await
        .unwrap_err();
        assert_eq!(missing.code(), "backup_missing");

        let left = remove(path.clone(), keychain.clone(), "nuvem".to_owned())
            .await
            .unwrap();
        assert!(left.is_empty());
        assert!(test(path, keychain, "nuvem".to_owned()).await.is_err());
    }

    #[test]
    fn remote_backups_match_the_contract() {
        let listed = RemoteBackups {
            backups: vec![RemoteBackup {
                name: "app-20261130T120000Z.dump".to_owned(),
                engine: Engine::Postgres,
                database: "app".to_owned(),
                host: Some("db.interno".to_owned()),
                created_at: "2026-11-30T12:00:00Z".to_owned(),
                size_bytes: 2048,
            }],
            ignored: 1,
        };
        let expected: Value = serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../apps/desktop/src/app/core/tauri/contract/remote-backups.json"
        )))
        .unwrap();
        assert_eq!(serde_json::to_value(&listed).unwrap(), expected);
        let rule: RetentionRule =
            serde_json::from_value(json!({ "keepLast": 0, "olderThanDays": null })).unwrap();
        assert!(retention(rule).is_err());
    }

    #[test]
    fn only_the_confirmed_backups_can_be_pruned() {
        let names = |list: &[&str]| list.iter().map(|name| (*name).to_owned()).collect();
        assert!(same_names(names(&["b", "a"]), names(&["a", "b"])));
        assert!(!same_names(names(&["a", "b"]), names(&["a"])));
        assert!(!same_names(names(&["a"]), names(&["a", "b"])));
    }

    #[test]
    fn a_downloaded_backup_is_listed_under_the_chosen_connection() {
        let (dir, path, _) = setup();
        let history = History::open(&path).unwrap();
        history
            .add_sqlite_profile(&database_backup_history::SqliteProfile {
                name: "local".to_owned(),
                path: "/srv/app.db".to_owned(),
            })
            .unwrap();
        let file = dir.path().join("app-20261130T120000Z.sqlite3");
        let manifest: StoredMetadata = serde_json::from_value(json!({
            "manifest_version": 2,
            "tool": { "name": "database-backup", "version": "0.5.0" },
            "engine": "sqlite",
            "format": "sqlite-backup-api",
            "file_name": "app-20261130T120000Z.sqlite3",
            "sha256": "a".repeat(64),
            "size_bytes": 2048,
            "database": "/outra/maquina/app.db",
            "server_version": "3.50.0",
            "created_at": "2026-11-30T12:00:00Z",
        }))
        .unwrap();

        let origin = origin(&history, "local").unwrap();
        let id = record_download(&history, "local", &origin, &file, &manifest).unwrap();

        let listed = super::super::backups::connection_backups(&path, "local").unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].execution_id, id);
        assert_eq!(listed[0].location.as_deref(), file.to_str());
        assert_eq!(listed[0].status, ExecutionStatus::Succeeded);
        assert!(super::origin(&history, "outra").is_err());
    }

    #[tokio::test]
    async fn invalid_fields_and_a_failed_test_save_nothing() {
        let (_dir, path, keychain) = setup();
        for (field, value) in [
            ("name", "../x"),
            ("bucket", "a b"),
            ("region", ""),
            ("prefix", "/raiz"),
            ("endpoint", "http://exemplo.com"),
            ("accessKeyId", ""),
            ("secretAccessKey", ""),
        ] {
            let error = add(
                path.clone(),
                keychain.clone(),
                input(&[(field, json!(value))]),
            )
            .await
            .unwrap_err();
            assert_eq!(
                serde_json::to_value(error).unwrap()["params"]["field"],
                field
            );
        }

        let offline = input(&[
            ("endpoint", json!("http://127.0.0.1:1")),
            ("test", json!(true)),
        ]);
        let error = add(path.clone(), keychain, offline).await.unwrap_err();
        assert_eq!(error.code(), "unreachable");
        assert!(list(&History::open(&path).unwrap()).unwrap().is_empty());
    }
}
