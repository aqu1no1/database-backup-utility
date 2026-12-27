use std::path::{Path, PathBuf};
use std::sync::Arc;

use database_backup_history::History;
use database_backup_operations::desktop::{
    self, BridgeError, HISTORY_LIMIT, HistoryItem, Settings, backups, connections, restores,
};
use database_backup_operations::keychain::Keychain;
use database_backup_operations::{Progress, ProgressSink};
use tauri::State;
use tauri::ipc::Channel;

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

#[tauri::command]
pub async fn artifacts_list(connection: String) -> Result<Vec<backups::Artifact>, BridgeError> {
    backups::artifacts(history_path()?, connection).await
}

#[tauri::command]
pub async fn backup_start(
    request: backups::BackupRequest,
    on_event: Channel<backups::BackupEvent>,
    running: State<'_, backups::Running>,
) -> Result<backups::BackupResult, BridgeError> {
    let guard = running.begin()?;
    let sink: Arc<dyn ProgressSink> = Arc::new(move |progress: Progress| {
        let _ = on_event.send(backups::BackupEvent::from(progress));
    });
    let path = history_path()?;
    backups::start(
        path,
        Keychain::system(),
        request,
        guard.cancellation(),
        sink,
    )
    .await
}

#[tauri::command]
pub fn backup_cancel(running: State<'_, backups::Running>) -> bool {
    running.cancel()
}

#[tauri::command]
pub async fn backup_verify(
    id: String,
    identity: Option<String>,
) -> Result<backups::Verification, BridgeError> {
    backups::verify(history_path()?, id, identity).await
}

#[tauri::command]
pub async fn restore_check(
    connection: String,
    backup: String,
    identity: Option<String>,
) -> Result<backups::Verification, BridgeError> {
    restores::check(history_path()?, connection, backup, identity).await
}

#[tauri::command]
pub async fn restore_start(
    request: restores::RestoreRequest,
    on_event: Channel<restores::RestoreEvent>,
    running: State<'_, backups::Running>,
) -> Result<restores::RestoreResult, BridgeError> {
    let guard = running.begin()?;
    let sink: restores::RestoreSink = Arc::new(move |event| {
        let _ = on_event.send(event);
    });
    let path = history_path()?;
    restores::start(
        path,
        Keychain::system(),
        request,
        guard.cancellation(),
        sink,
    )
    .await
}

#[tauri::command]
pub fn restore_cancel(running: State<'_, backups::Running>) -> bool {
    running.cancel()
}

#[tauri::command]
pub async fn keys_generate(path: String) -> Result<String, BridgeError> {
    backups::generate_key(path).await
}

#[tauri::command]
pub async fn keys_public(path: String) -> Result<Vec<String>, BridgeError> {
    backups::public_keys(path).await
}
