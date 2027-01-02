use std::path::{Path, PathBuf};
use std::sync::Arc;

use database_backup_history::{History, JobKind};
use database_backup_operations::Cancellation;
use database_backup_operations::desktop::{
    self, BridgeError, HISTORY_LIMIT, HistoryItem, Settings, backups, connections, remotes,
    restores, schedules,
};
use database_backup_operations::keychain::Keychain;
use database_backup_operations::scheduler::TimerState;
use tauri::State;
use tauri::ipc::Channel;

async fn with_history<T, F>(task: F) -> Result<T, BridgeError>
where
    T: Send + 'static,
    F: FnOnce(&History, &Path) -> Result<T, BridgeError> + Send + 'static,
{
    blocking(move || {
        let path = History::default_path()?;
        let history = History::open(&path)?;
        task(&history, &path)
    })
    .await
}

async fn blocking<T, F>(task: F) -> Result<T, BridgeError>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, BridgeError> + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(task)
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
pub async fn schedules_list() -> Result<Vec<schedules::Schedule>, BridgeError> {
    with_history(|history, _| schedules::list(history)).await
}

#[tauri::command]
pub async fn schedules_set_enabled(
    name: String,
    enabled: bool,
) -> Result<Vec<schedules::Schedule>, BridgeError> {
    with_history(move |history, _| schedules::set_enabled(history, &name, enabled)).await
}

#[tauri::command]
pub async fn schedules_add(
    schedule: schedules::NewSchedule,
) -> Result<Vec<schedules::Schedule>, BridgeError> {
    with_history(move |history, path| schedules::add(history, path, schedule)).await
}

#[tauri::command]
pub async fn schedules_remove(name: String) -> Result<Vec<schedules::Schedule>, BridgeError> {
    with_history(move |history, _| schedules::remove(history, &name)).await
}

#[tauri::command]
pub async fn schedules_timer() -> Result<TimerState, BridgeError> {
    blocking(schedules::timer).await
}

#[tauri::command]
pub async fn schedules_set_timer(enabled: bool) -> Result<TimerState, BridgeError> {
    blocking(move || schedules::set_timer(enabled)).await
}

#[tauri::command]
pub async fn remotes_list() -> Result<Vec<remotes::Remote>, BridgeError> {
    with_history(|history, _| remotes::list(history)).await
}

#[tauri::command]
pub async fn remotes_add(remote: remotes::NewRemote) -> Result<Vec<remotes::Remote>, BridgeError> {
    remotes::add(history_path()?, Keychain::system(), remote).await
}

#[tauri::command]
pub async fn remotes_test(name: String) -> Result<(), BridgeError> {
    remotes::test(history_path()?, Keychain::system(), name).await
}

#[tauri::command]
pub async fn remotes_remove(name: String) -> Result<Vec<remotes::Remote>, BridgeError> {
    remotes::remove(history_path()?, Keychain::system(), name).await
}

#[tauri::command]
pub async fn remotes_upload(
    name: String,
    backup: String,
    transfer: String,
    running: State<'_, backups::Running>,
) -> Result<(), BridgeError> {
    let cancellation = Cancellation::new();
    let _guard = running.track_transfer(&transfer, cancellation.clone())?;
    remotes::upload(
        history_path()?,
        Keychain::system(),
        name,
        backup,
        cancellation,
    )
    .await
}

#[tauri::command]
pub async fn remotes_backups(name: String) -> Result<remotes::RemoteBackups, BridgeError> {
    remotes::backups(history_path()?, Keychain::system(), name).await
}

#[tauri::command]
pub async fn remotes_download(
    name: String,
    backup: String,
    connection: String,
    transfer: String,
    running: State<'_, backups::Running>,
) -> Result<String, BridgeError> {
    let cancellation = Cancellation::new();
    let _guard = running.track_transfer(&transfer, cancellation.clone())?;
    remotes::download(
        history_path()?,
        Keychain::system(),
        name,
        backup,
        connection,
        cancellation,
    )
    .await
}

#[tauri::command]
pub async fn remotes_prune_plan(
    name: String,
    retention: remotes::RetentionRule,
) -> Result<Vec<remotes::RemoteBackup>, BridgeError> {
    remotes::prune_plan(history_path()?, Keychain::system(), name, retention).await
}

#[tauri::command]
pub async fn remotes_prune(
    name: String,
    retention: remotes::RetentionRule,
    confirmed: Vec<String>,
) -> Result<(), BridgeError> {
    remotes::prune(
        history_path()?,
        Keychain::system(),
        name,
        retention,
        confirmed,
    )
    .await
}

#[tauri::command]
pub fn remotes_cancel(transfer: String, running: State<'_, backups::Running>) -> bool {
    running.cancel_transfer(&transfer)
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
    let job = backups::enqueue(
        history_path()?,
        JobKind::Backup,
        request.connection.clone(),
        None,
        Cancellation::new(),
    )
    .await?;
    let _guard = running.track(&job)?;
    let sink: backups::BackupSink = Arc::new(move |event| {
        let _ = on_event.send(event);
    });
    backups::start(job, Keychain::system(), request, sink).await
}

#[tauri::command]
pub fn backup_cancel(job: String, running: State<'_, backups::Running>) -> bool {
    running.cancel(&job)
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
    let job = backups::enqueue(
        history_path()?,
        JobKind::Restore,
        request.connection.clone(),
        None,
        Cancellation::new(),
    )
    .await?;
    let _guard = running.track(&job)?;
    let sink: restores::RestoreSink = Arc::new(move |event| {
        let _ = on_event.send(event);
    });
    restores::start(job, Keychain::system(), request, sink).await
}

#[tauri::command]
pub fn restore_cancel(job: String, running: State<'_, backups::Running>) -> bool {
    running.cancel(&job)
}

#[tauri::command]
pub async fn keys_generate(path: String) -> Result<String, BridgeError> {
    backups::generate_key(path).await
}

#[tauri::command]
pub async fn keys_public(path: String) -> Result<Vec<String>, BridgeError> {
    backups::public_keys(path).await
}
