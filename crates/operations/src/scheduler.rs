use std::path::{Path, PathBuf};
use std::process::Command;

use database_backup_history::DATA_DIR_ENV;
use directories::BaseDirs;
use serde::Serialize;

use crate::{ErrorCode, OperationError};

pub const UNIT_NAME: &str = "database-backup-utility";

const SYSTEMD_RUNTIME: &str = "/run/systemd/system";

const TIMER: &str = "[Unit]
Description=Database Backup Utility: verifica os agendamentos a cada minuto

[Timer]
OnCalendar=minutely
AccuracySec=1s

[Install]
WantedBy=timers.target
";

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TimerState {
    Installed,
    Available,
    MissingCli,
    Unsupported,
}

#[must_use]
pub fn state(executable: &Path) -> TimerState {
    if is_installed() {
        TimerState::Installed
    } else if !cfg!(target_os = "linux") || !Path::new(SYSTEMD_RUNTIME).exists() {
        TimerState::Unsupported
    } else if executable.is_file() {
        TimerState::Available
    } else {
        TimerState::MissingCli
    }
}

pub fn install(executable: &Path) -> Result<PathBuf, OperationError> {
    ensure_supported()?;
    let data_dir = std::env::var_os(DATA_DIR_ENV)
        .filter(|value| !value.is_empty())
        .map(std::path::absolute)
        .transpose()
        .map_err(|error| OperationError::internal(&error))?;
    let service = service_unit(executable, data_dir.as_deref())?;
    let directory = unit_dir()?;
    std::fs::create_dir_all(&directory).map_err(|error| OperationError::internal(&error))?;
    let (service_path, timer_path) = unit_paths(&directory);
    std::fs::write(&service_path, service).map_err(|error| OperationError::internal(&error))?;
    std::fs::write(&timer_path, TIMER).map_err(|error| OperationError::internal(&error))?;
    systemctl(&["daemon-reload"])?;
    systemctl(&["enable", "--now", &format!("{UNIT_NAME}.timer")])?;
    Ok(timer_path)
}

pub fn uninstall() -> Result<bool, OperationError> {
    ensure_supported()?;
    let (service_path, timer_path) = unit_paths(&unit_dir()?);
    if !service_path.exists() && !timer_path.exists() {
        return Ok(false);
    }
    if timer_path.exists() {
        systemctl(&["disable", "--now", &format!("{UNIT_NAME}.timer")])?;
    }
    for path in [timer_path, service_path] {
        match std::fs::remove_file(&path) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(OperationError::internal(&error)),
        }
    }
    systemctl(&["daemon-reload"])?;
    Ok(true)
}

#[must_use]
pub fn is_installed() -> bool {
    cfg!(target_os = "linux") && unit_dir().is_ok_and(|directory| unit_paths(&directory).1.exists())
}

fn service_unit(executable: &Path, data_dir: Option<&Path>) -> Result<String, OperationError> {
    let executable = quoted(executable)?;
    let environment = match data_dir {
        Some(path) => {
            let path = quoted(path)?;
            format!("Environment=\"DBU_DATA_DIR={path}\"\n")
        }
        None => String::new(),
    };
    Ok(format!(
        "[Unit]
Description=Database Backup Utility: executa os agendamentos vencidos

[Service]
Type=oneshot
ExecStart=:\"{executable}\" schedule run
{environment}UMask=0077
NoNewPrivileges=yes
KillMode=mixed
KillSignal=SIGINT
"
    ))
}

fn quoted(path: &Path) -> Result<String, OperationError> {
    let text = path
        .to_str()
        .filter(|text| path.is_absolute() && !text.chars().any(char::is_control))
        .ok_or_else(|| {
            OperationError::new(
                ErrorCode::InvalidInput,
                "o systemd exige caminhos absolutos, em UTF-8 e sem caracteres de controle",
            )
        })?;
    Ok(text
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('%', "%%"))
}

fn unit_paths(directory: &Path) -> (PathBuf, PathBuf) {
    (
        directory.join(format!("{UNIT_NAME}.service")),
        directory.join(format!("{UNIT_NAME}.timer")),
    )
}

fn unit_dir() -> Result<PathBuf, OperationError> {
    BaseDirs::new()
        .map(|directories| directories.config_dir().join("systemd").join("user"))
        .ok_or_else(|| {
            OperationError::new(
                ErrorCode::Internal,
                "não foi possível encontrar a pasta de configuração do usuário",
            )
        })
}

fn ensure_supported() -> Result<(), OperationError> {
    if cfg!(target_os = "linux") {
        return Ok(());
    }
    Err(OperationError::new(
        ErrorCode::InvalidInput,
        "a instalação automática usa o systemd do Linux; em outros sistemas, configure o agendador para rodar \"dbu schedule run\" a cada minuto (ver docs/agendamento.md)",
    ))
}

fn systemctl(arguments: &[&str]) -> Result<(), OperationError> {
    let output = Command::new("systemctl")
        .arg("--user")
        .args(arguments)
        .output()
        .map_err(|error| {
            OperationError::new(
                ErrorCode::ToolUnavailable,
                format!("não foi possível executar o systemctl ({error}); use o cron (ver docs/agendamento.md)"),
            )
        })?;
    if output.status.success() {
        return Ok(());
    }
    Err(OperationError::new(
        ErrorCode::Internal,
        format!(
            "systemctl --user {} falhou: {}",
            arguments.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        ),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn the_service_escapes_paths_and_has_no_shell() {
        let unit = service_unit(
            Path::new("/opt/meus \"apps\"/100%/dbu"),
            Some(Path::new("/srv/dados dbu")),
        )
        .unwrap();

        assert!(unit.contains("ExecStart=:\"/opt/meus \\\"apps\\\"/100%%/dbu\" schedule run\n"));
        assert!(unit.contains("Environment=\"DBU_DATA_DIR=/srv/dados dbu\"\n"));
        assert!(!unit.contains("PASSWORD"));
    }

    #[test]
    fn a_path_that_could_inject_a_directive_is_refused() {
        for path in ["dbu", "/opt/dbu\nExecStartPre=/bin/true"] {
            assert!(service_unit(Path::new(path), None).is_err());
        }
    }
}
