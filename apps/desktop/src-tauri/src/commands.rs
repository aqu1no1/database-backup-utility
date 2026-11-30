use std::path::{Path, PathBuf};

use database_backup_history::History;
use database_backup_operations::desktop::{
    self, BridgeError, HISTORY_LIMIT, HistoryItem, Settings, connections,
};
use database_backup_operations::keychain::Keychain;

async fn with_history<T, F>(task: F) -> Result<T, BridgeError>
where
    T: Send + 'static,
    F: FnOnce(&History, &Path) -> Result<T, BridgeError> + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(move || {
        let path = History::default_path()?;
        let history = History::open(&path)?;
        task(&history, &path)
    })
    .await
    .map_err(|_| BridgeError::internal())?
}

fn history_path() -> Result<PathBuf, BridgeError> {
    History::default_path().map_err(BridgeError::from)
}

#[tauri::command]
pub async fn history_list() -> Result<Vec<HistoryItem>, BridgeError> {
    with_history(|history, _| desktop::history_items(history, HISTORY_LIMIT)).await
}

#[tauri::command]
pub async fn connections_list() -> Result<Vec<connections::Connection>, BridgeError> {
    with_history(|history, _| connections::list(history)).await
}

#[tauri::command]
pub async fn connections_add(
    connection: connections::NewConnection,
) -> Result<connections::Connection, BridgeError> {
    connections::add(history_path()?, Keychain::system(), connection).await
}

#[tauri::command]
pub async fn connections_test(name: String) -> Result<connections::TestReport, BridgeError> {
    connections::test_connection(history_path()?, Keychain::system(), name).await
}

#[tauri::command]
pub async fn connections_remove(name: String) -> Result<(), BridgeError> {
    connections::remove(history_path()?, Keychain::system(), name).await
}

#[tauri::command]
pub fn engines_capabilities() -> Vec<connections::EngineCapabilities> {
    connections::capabilities()
}

#[tauri::command]
pub async fn settings_get() -> Result<Settings, BridgeError> {
    with_history(desktop::settings).await
}

#[tauri::command]
pub async fn settings_set(settings: Settings) -> Result<Settings, BridgeError> {
    with_history(move |history, _| desktop::save_settings(history, settings)).await
}
