const COMMANDS: &[&str] = &[
    "history_list",
    "connections_list",
    "connections_add",
    "connections_test",
    "connections_remove",
    "engines_capabilities",
    "artifacts_list",
    "backup_start",
    "backup_cancel",
    "backup_verify",
    "restore_check",
    "restore_start",
    "restore_cancel",
    "schedules_list",
    "schedules_set_enabled",
    "schedules_add",
    "schedules_remove",
    "schedules_timer",
    "schedules_set_timer",
    "remotes_list",
    "remotes_add",
    "remotes_test",
    "remotes_remove",
    "remotes_upload",
    "remotes_backups",
    "remotes_download",
    "remotes_prune_plan",
    "remotes_prune",
    "remotes_cancel",
    "keys_generate",
    "keys_public",
    "settings_get",
    "settings_set",
];

fn main() {
    let attributes = tauri_build::Attributes::new()
        .app_manifest(tauri_build::AppManifest::new().commands(COMMANDS));
    if let Err(error) = tauri_build::try_build(attributes) {
        panic!("{error:#}");
    }
}
