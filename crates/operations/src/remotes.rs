use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use database_backup_core::{CredentialStore, Password, read_keyring, read_password_file};
use database_backup_history::{History, HistoryError, Remote, is_valid_profile_name};
use database_backup_storage::{
    RemoteBackup, RemoteError, RemoteListing, RemoteStore, Retention, S3Config, StorageError,
    expired,
};
use time::OffsetDateTime;

use crate::{Cancellation, ErrorCode, OperationError, describe};

pub const DEFAULT_PREFIX: &str = "database-backup-utility";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PrunePlan {
    pub selected: Vec<RemoteBackup>,
    pub kept: usize,
    pub ignored: usize,
    pub applied: bool,
}

pub fn check_new(history: &History, remote: &Remote) -> Result<(), OperationError> {
    if !is_valid_profile_name(&remote.name) {
        return Err(invalid(
            "o nome do armazenamento deve ter até 64 caracteres, começar com letra ou número e conter apenas letras ASCII, números, -, _ ou .",
        ));
    }
    config(remote).validate().map_err(|error| failure(&error))?;
    if history
        .get_remote(&remote.name)
        .map_err(internal)?
        .is_some()
    {
        return Err(exists(&remote.name));
    }
    Ok(())
}

#[must_use]
pub fn invalid_field(remote: &Remote) -> Option<&'static str> {
    match config(remote).validate() {
        Ok(()) => None,
        Err(RemoteError::InvalidConfig(reason)) => Some(match reason {
            "bucket" => "bucket",
            "região" => "region",
            "chave de acesso" => "accessKeyId",
            reason if reason.starts_with("prefixo") => "prefix",
            _ => "endpoint",
        }),
        Err(_) => Some("endpoint"),
    }
}

pub fn save(
    history: &History,
    keychain: &dyn CredentialStore,
    remote: &Remote,
    secret: &Password,
) -> Result<(), OperationError> {
    if remote.keyring {
        keychain
            .set(&account(&remote.name), secret)
            .map_err(|error| OperationError::secret(&error))?;
    }
    history.add_remote(remote).map_err(|error| {
        if remote.keyring {
            let _ = keychain.delete(&account(&remote.name));
        }
        match error {
            HistoryError::RemoteExists(name) => exists(&name),
            error => internal(error),
        }
    })
}

pub fn remove(
    history: &History,
    keychain: &dyn CredentialStore,
    name: &str,
) -> Result<(), OperationError> {
    let remote = find(history, name)?;
    let used: Vec<String> = history
        .list_schedules()
        .map_err(internal)?
        .into_iter()
        .filter(|schedule| schedule.remote.as_deref() == Some(name))
        .map(|schedule| schedule.name)
        .collect();
    if !used.is_empty() {
        return Err(invalid(&format!(
            "o armazenamento é usado pelos agendamentos: {}",
            used.join(", ")
        )));
    }
    history.remove_remote(name).map_err(internal)?;
    if remote.keyring {
        keychain
            .delete(&account(name))
            .map_err(|error| OperationError::secret(&error))?;
    }
    Ok(())
}

pub fn connect(remote: &Remote, secret: &Password) -> Result<RemoteStore, OperationError> {
    RemoteStore::s3(&config(remote), secret.expose()).map_err(|error| failure(&error))
}

pub fn open(
    history: &History,
    keychain: &dyn CredentialStore,
    name: &str,
) -> Result<RemoteStore, OperationError> {
    let remote = find(history, name)?;
    let secret = match &remote.credential_file {
        Some(file) => read_password_file(Path::new(file)),
        None => read_keyring(keychain, &account(name)).map(|(secret, _)| secret),
    }
    .map_err(|error| OperationError::secret(&error))?;
    connect(&remote, &secret)
}

pub fn find(history: &History, name: &str) -> Result<Remote, OperationError> {
    history.get_remote(name).map_err(internal)?.ok_or_else(|| {
        invalid(&format!(
            "armazenamento {} não encontrado",
            name.escape_debug()
        ))
    })
}

pub async fn check(store: &RemoteStore) -> Result<(), OperationError> {
    store.check().await.map_err(|error| failure(&error))
}

pub async fn list(store: &RemoteStore) -> Result<RemoteListing, OperationError> {
    store.list().await.map_err(|error| failure(&error))
}

pub async fn stored_backup(
    store: &RemoteStore,
    name: &str,
) -> Result<RemoteBackup, OperationError> {
    store.describe(name).await.map_err(|error| failure(&error))
}

pub async fn upload(
    store: &RemoteStore,
    artifact: &Path,
    cancellation: &Cancellation,
) -> Result<RemoteBackup, OperationError> {
    let cancel = Arc::new(AtomicBool::new(false));
    until_canceled(store.upload(artifact, &cancel), cancellation, &cancel).await
}

pub async fn download(
    store: &RemoteStore,
    name: &str,
    directory: &Path,
    cancellation: &Cancellation,
) -> Result<PathBuf, OperationError> {
    let cancel = Arc::new(AtomicBool::new(false));
    until_canceled(
        store.download(name, directory, &cancel),
        cancellation,
        &cancel,
    )
    .await
}

pub async fn plan_prune(
    store: &RemoteStore,
    retention: Retention,
) -> Result<PrunePlan, OperationError> {
    if retention.keep_last == 0 {
        return Err(invalid("a retenção precisa manter ao menos um backup"));
    }
    let listing = list(store).await?;
    let selected = expired(&listing.backups, retention, OffsetDateTime::now_utc());
    Ok(PrunePlan {
        kept: listing.backups.len() - selected.len(),
        ignored: listing.ignored,
        selected,
        applied: false,
    })
}

pub async fn apply_prune(store: &RemoteStore, plan: &mut PrunePlan) -> Result<(), OperationError> {
    for backup in &plan.selected {
        store
            .delete(backup)
            .await
            .map_err(|error| failure(&error))?;
        tracing::info!(
            operation = "remote.prune",
            file = %backup.name,
            status = "succeeded",
            "backup removido do armazenamento"
        );
    }
    plan.applied = true;
    Ok(())
}

async fn until_canceled<T>(
    operation: impl Future<Output = Result<T, RemoteError>>,
    cancellation: &Cancellation,
    cancel: &AtomicBool,
) -> Result<T, OperationError> {
    tokio::pin!(operation);
    let result = tokio::select! {
        result = &mut operation => result,
        () = cancellation.canceled() => {
            cancel.store(true, Ordering::Relaxed);
            operation.await
        }
    };
    result.map_err(|error| failure(&error))
}

fn config(remote: &Remote) -> S3Config {
    S3Config {
        bucket: remote.bucket.clone(),
        region: remote.region.clone(),
        prefix: remote.prefix.clone(),
        endpoint: remote.endpoint.clone(),
        access_key_id: remote.access_key_id.clone(),
    }
}

fn account(name: &str) -> String {
    format!("s3:{name}")
}

fn failure(error: &RemoteError) -> OperationError {
    let code = match error {
        RemoteError::InvalidConfig(_) | RemoteError::AlreadyExists(_) => ErrorCode::InvalidInput,
        RemoteError::AccessDenied => ErrorCode::AuthFailed,
        RemoteError::Unreachable => ErrorCode::Unreachable,
        RemoteError::NotFound(_) => ErrorCode::BackupMissing,
        RemoteError::MissingManifest => ErrorCode::ChecksumMissing,
        RemoteError::InvalidManifest(_) => ErrorCode::BackupCorrupted,
        RemoteError::Failed => ErrorCode::RemoteFailed,
        RemoteError::Local(StorageError::Canceled) => ErrorCode::Canceled,
        RemoteError::Local(StorageError::AlreadyExists(_)) => ErrorCode::InvalidInput,
        RemoteError::Local(StorageError::Io { .. } | StorageError::Read(_)) => ErrorCode::Internal,
        RemoteError::Local(error) => return OperationError::source_file(error),
    };
    OperationError::new(code, describe(error))
}

fn exists(name: &str) -> OperationError {
    invalid(&format!("o armazenamento {name} já existe"))
}

fn internal(error: HistoryError) -> OperationError {
    OperationError::internal(&error)
}

fn invalid(message: &str) -> OperationError {
    OperationError::new(ErrorCode::InvalidInput, message)
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::Mutex;

    use database_backup_core::SecretError;
    use database_backup_history::DATABASE_FILE;
    use tempfile::TempDir;

    use super::*;

    const SECRET: &str = "chave-secreta-de-teste";

    #[derive(Default)]
    struct MemoryKeychain(Mutex<HashMap<String, String>>);

    impl CredentialStore for MemoryKeychain {
        fn get(&self, account: &str) -> Result<Option<Password>, SecretError> {
            Ok(self
                .0
                .lock()
                .unwrap()
                .get(account)
                .cloned()
                .map(Password::new))
        }

        fn set(&self, account: &str, password: &Password) -> Result<(), SecretError> {
            self.0
                .lock()
                .unwrap()
                .insert(account.to_owned(), password.expose().to_owned());
            Ok(())
        }

        fn delete(&self, account: &str) -> Result<bool, SecretError> {
            Ok(self.0.lock().unwrap().remove(account).is_some())
        }
    }

    fn remote(keyring: bool) -> Remote {
        Remote {
            name: "nuvem".to_owned(),
            bucket: "backups".to_owned(),
            region: "us-east-1".to_owned(),
            prefix: DEFAULT_PREFIX.to_owned(),
            endpoint: Some("http://127.0.0.1:1".to_owned()),
            access_key_id: "AKIAEXEMPLO".to_owned(),
            credential_file: (!keyring).then(|| "/nao/existe/s3.pass".to_owned()),
            keyring,
        }
    }

    #[test]
    fn missing_credentials_fail_before_any_request() {
        let dir = TempDir::new().unwrap();
        let history = History::open(&dir.path().join(DATABASE_FILE)).unwrap();
        let keychain = MemoryKeychain::default();
        history.add_remote(&remote(true)).unwrap();
        let error = open(&history, &keychain, "nuvem").unwrap_err();
        assert_eq!(error.code(), ErrorCode::InvalidInput);

        history.remove_remote("nuvem").unwrap();
        history.add_remote(&remote(false)).unwrap();
        let error = open(&history, &keychain, "nuvem").unwrap_err();
        assert_eq!(error.code(), ErrorCode::InvalidInput);
        assert!(open(&history, &keychain, "outro").is_err());
    }

    #[test]
    fn the_secret_stays_in_the_keychain_and_leaves_with_the_remote() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join(DATABASE_FILE);
        let history = History::open(&path).unwrap();
        let keychain = MemoryKeychain::default();
        let secret = Password::new(SECRET.to_owned());
        check_new(&history, &remote(true)).unwrap();
        save(&history, &keychain, &remote(true), &secret).unwrap();

        assert!(check_new(&history, &remote(true)).is_err());
        assert!(open(&history, &keychain, "nuvem").is_ok());
        for entry in std::fs::read_dir(dir.path()).unwrap() {
            let bytes = std::fs::read(entry.unwrap().path()).unwrap();
            assert!(
                !bytes
                    .windows(SECRET.len())
                    .any(|part| part == SECRET.as_bytes())
            );
        }

        remove(&history, &keychain, "nuvem").unwrap();
        assert!(keychain.0.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn an_unreachable_endpoint_is_reported_without_the_secret() {
        let secret = Password::new(SECRET.to_owned());
        let store = connect(&remote(true), &secret).unwrap();

        let error = check(&store).await.unwrap_err();

        assert_eq!(error.code(), ErrorCode::Unreachable);
        assert!(!error.message().contains(SECRET));
        assert!(!error.message().contains("AKIAEXEMPLO"));
    }
}
