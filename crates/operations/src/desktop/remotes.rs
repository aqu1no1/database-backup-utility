use std::path::PathBuf;

use database_backup_core::CredentialStore;
use database_backup_history::{History, is_valid_profile_name};
use database_backup_storage::check_restore_source;
use serde::{Deserialize, Serialize};

use super::BridgeError;
use super::backups::bridge;
use super::connections::{SecretText, blocking};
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
    remotes::upload(&store, &file, &Cancellation::new())
        .await
        .map_err(|error| match error.code() {
            ErrorCode::InvalidInput => {
                BridgeError::invalid("backup").with_param("reason", "exists")
            }
            _ => bridge(error),
        })?;
    Ok(())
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
