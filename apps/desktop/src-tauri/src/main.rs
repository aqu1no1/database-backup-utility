#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;

use database_backup_operations::desktop::backups::Running;

fn main() -> tauri::Result<()> {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(Running::default())
        .invoke_handler(tauri::generate_handler![
            commands::history_list,
            commands::connections_list,
            commands::connections_add,
            commands::connections_test,
            commands::connections_remove,
            commands::engines_capabilities,
            commands::artifacts_list,
            commands::backup_start,
            commands::backup_cancel,
            commands::backup_verify,
            commands::restore_check,
            commands::restore_start,
            commands::restore_cancel,
            commands::schedules_list,
            commands::schedules_set_enabled,
            commands::schedules_add,
            commands::schedules_remove,
            commands::schedules_timer,
            commands::schedules_set_timer,
            commands::remotes_list,
            commands::remotes_add,
            commands::remotes_test,
            commands::remotes_remove,
            commands::remotes_upload,
            commands::remotes_backups,
            commands::remotes_download,
            commands::remotes_prune_plan,
            commands::remotes_prune,
            commands::remotes_cancel,
            commands::keys_generate,
            commands::keys_public,
            commands::settings_get,
            commands::settings_set
        ])
        .run(tauri::generate_context!())
}
