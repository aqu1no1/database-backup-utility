use std::path::{Path, PathBuf};

use database_backup_history::{History, is_valid_profile_name};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

use super::{BridgeError, settings, started_at};
use crate::scheduler::{self, TimerState};
use crate::schedules::{self, DEFAULT_WINDOW_MINUTES};
use crate::{ErrorCode, OperationError, remotes};

const DAYS: [&str; 7] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LastRun {
    pub status: &'static str,
    pub at: String,
    pub error_code: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Schedule {
    pub name: String,
    pub connection: String,
    pub time: String,
    pub days: Vec<&'static str>,
    pub timezone: String,
    pub remote: Option<String>,
    pub enabled: bool,
    pub next_run_at: String,
    pub last_run: Option<LastRun>,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NewSchedule {
    pub name: String,
    pub connection: String,
    pub time: String,
    pub days: Vec<String>,
    pub compress: bool,
    pub recipients_file: Option<String>,
    pub remote: Option<String>,
}

pub fn list(history: &History) -> Result<Vec<Schedule>, BridgeError> {
    history
        .list_schedules()?
        .into_iter()
        .map(|schedule| {
            let last_run = history
                .last_scheduled_job(&schedule.name)?
                .map(|job| {
                    Ok::<_, BridgeError>(LastRun {
                        status: job.status.as_str(),
                        at: started_at(job.queued_at)?,
                        error_code: job.error_code,
                    })
                })
                .transpose()?;
            Ok(Schedule {
                name: schedule.name,
                connection: schedule.connection,
                time: format!(
                    "{:02}:{:02}",
                    schedule.minute_of_day / 60,
                    schedule.minute_of_day % 60
                ),
                days: DAYS
                    .iter()
                    .enumerate()
                    .filter(|(index, _)| schedule.weekdays & (1 << index) != 0)
                    .map(|(_, day)| *day)
                    .collect(),
                timezone: schedule.timezone,
                remote: schedule.remote,
                enabled: schedule.enabled,
                next_run_at: started_at(schedule.next_run_at)?,
                last_run,
            })
        })
        .collect()
}

pub fn set_enabled(
    history: &History,
    name: &str,
    enabled: bool,
) -> Result<Vec<Schedule>, BridgeError> {
    if !is_valid_profile_name(name) {
        return Err(BridgeError::invalid("name"));
    }
    schedules::set_enabled(history, name, enabled, OffsetDateTime::now_utc())
        .map_err(|error| BridgeError::from(&error))?;
    list(history)
}

pub fn add(
    history: &History,
    history_path: &Path,
    input: NewSchedule,
) -> Result<Vec<Schedule>, BridgeError> {
    if !is_valid_profile_name(&input.name) {
        return Err(BridgeError::invalid("name"));
    }
    if history.get_schedule(&input.name)?.is_some() {
        return Err(BridgeError::invalid("name").with_param("reason", "exists"));
    }
    let minute_of_day = minute_of_day(&input.time).ok_or_else(|| BridgeError::invalid("time"))?;
    let weekdays = weekdays(&input.days).ok_or_else(|| BridgeError::invalid("days"))?;
    schedules::unattended_engine(history, &input.connection)
        .map_err(|error| field_error(&error, "connection"))?;
    if let Some(remote) = &input.remote {
        remotes::find(history, remote).map_err(|error| field_error(&error, "remote"))?;
    }
    let encrypted = input.recipients_file.is_some();
    let new = schedules::NewSchedule {
        name: input.name,
        connection: input.connection,
        minute_of_day,
        weekdays,
        timezone: None,
        window_minutes: DEFAULT_WINDOW_MINUTES,
        runner: settings(history, history_path)?.runner.choice(),
        output_dir: None,
        compress: input.compress,
        recipients: Vec::new(),
        recipients_file: input.recipients_file,
        remote: input.remote,
    };
    schedules::create(history, new, OffsetDateTime::now_utc()).map_err(|error| {
        field_error(
            &error,
            if encrypted {
                "recipientsFile"
            } else {
                "timezone"
            },
        )
    })?;
    list(history)
}

pub fn remove(history: &History, name: &str) -> Result<Vec<Schedule>, BridgeError> {
    schedules::remove(history, name).map_err(|error| field_error(&error, "name"))?;
    list(history)
}

pub fn timer() -> Result<TimerState, BridgeError> {
    Ok(scheduler::state(&bundled_cli()?))
}

pub fn set_timer(enabled: bool) -> Result<TimerState, BridgeError> {
    let executable = bundled_cli()?;
    let changed = if enabled {
        if !executable.is_file() {
            return Err(BridgeError::new(ErrorCode::ToolUnavailable));
        }
        scheduler::install(&executable).map(|_| ())
    } else {
        scheduler::uninstall().map(|_| ())
    };
    changed.map_err(|error| BridgeError::from(&error))?;
    Ok(scheduler::state(&executable))
}

fn bundled_cli() -> Result<PathBuf, BridgeError> {
    std::env::current_exe()
        .map(|executable| cli_beside(&executable))
        .map_err(|error| BridgeError::from(&OperationError::internal(&error)))
}

fn cli_beside(executable: &Path) -> PathBuf {
    executable.with_file_name(format!("dbu{}", std::env::consts::EXE_SUFFIX))
}

fn field_error(error: &OperationError, field: &str) -> BridgeError {
    match error.code() {
        ErrorCode::InvalidInput => BridgeError::invalid(field),
        _ => BridgeError::from(error),
    }
}

fn minute_of_day(time: &str) -> Option<u16> {
    let (hour, minute) = time.split_once(':')?;
    let hour = hour.parse::<u16>().ok()?;
    let minute = minute.parse::<u16>().ok()?;
    (hour < 24 && minute < 60).then_some(hour * 60 + minute)
}

fn weekdays(days: &[String]) -> Option<u8> {
    let mut selected = 0;
    for day in days {
        let index = DAYS.iter().position(|known| known == day)?;
        selected |= 1 << index;
    }
    (selected != 0).then_some(selected)
}

#[cfg(test)]
mod tests {
    use database_backup_history::DATABASE_FILE;
    use serde_json::Value;
    use tempfile::TempDir;
    use time::macros::datetime;

    use super::*;

    const CONTRACT: &str = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../apps/desktop/src/app/core/tauri/contract/schedules.json"
    ));

    const TIMER_STATES: &str = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../apps/desktop/src/app/core/tauri/contract/timer-states.json"
    ));

    fn stored(name: &str, weekdays: u8, enabled: bool) -> database_backup_history::Schedule {
        database_backup_history::Schedule {
            name: name.to_owned(),
            connection: "prod".to_owned(),
            minute_of_day: 150,
            weekdays,
            timezone: "America/Sao_Paulo".to_owned(),
            window_minutes: 60,
            runner: "auto".to_owned(),
            output_dir: None,
            compress: false,
            recipients: Vec::new(),
            recipients_file: None,
            enabled,
            next_run_at: datetime!(2026-12-01 05:30 UTC),
            last_run_at: None,
            remote: None,
        }
    }

    #[test]
    fn the_timer_only_uses_the_cli_shipped_with_the_app() {
        let expected = format!("dbu{}", std::env::consts::EXE_SUFFIX);
        for executable in [
            "/usr/bin/database-backup-desktop",
            "/usr/bin/database-backup-desktop (deleted)",
        ] {
            assert_eq!(
                cli_beside(Path::new(executable)),
                Path::new("/usr/bin").join(&expected)
            );
        }
        let states = [
            TimerState::Installed,
            TimerState::Available,
            TimerState::MissingCli,
            TimerState::Unsupported,
        ];
        assert_eq!(
            serde_json::to_value(states).unwrap(),
            serde_json::from_str::<Value>(TIMER_STATES).unwrap()
        );
    }

    #[test]
    fn schedules_match_the_contract_and_can_be_paused() {
        let dir = TempDir::new().unwrap();
        let history = History::open(&dir.path().join(DATABASE_FILE)).unwrap();
        let failed = stored("noite", 0b001_1111, true);
        history.add_schedule(&failed).unwrap();
        history
            .add_schedule(&stored("semanal", 0b100_0000, false))
            .unwrap();
        history.record_missed_run(&failed).unwrap();

        let mut listed = list(&history).unwrap();
        listed[0].last_run.as_mut().unwrap().at = "2026-11-30T05:30:00Z".to_owned();
        let expected: Value = serde_json::from_str(CONTRACT).unwrap();
        assert_eq!(serde_json::to_value(&listed).unwrap(), expected);

        let paused = set_enabled(&history, "noite", false).unwrap();
        assert!(!paused[0].enabled);
        assert!(set_enabled(&history, "outro", true).is_err());
    }

    #[test]
    fn the_schedule_sent_by_the_interface_is_created_and_removed() {
        const NEW: &str = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../apps/desktop/src/app/core/tauri/contract/new-schedule.json"
        ));
        let dir = TempDir::new().unwrap();
        let path = dir.path().join(DATABASE_FILE);
        let history = History::open(&path).unwrap();
        let input: NewSchedule = serde_json::from_str(NEW).unwrap();
        let field = |change: &dyn Fn(&mut NewSchedule)| {
            let mut changed = input.clone();
            change(&mut changed);
            let error = add(&history, &path, changed).unwrap_err();
            serde_json::to_value(error).unwrap()["params"]["field"].clone()
        };

        assert_eq!(field(&|_| {}), "connection");
        history
            .add_sqlite_profile(&database_backup_history::SqliteProfile {
                name: input.connection.clone(),
                path: "/srv/app.db".to_owned(),
            })
            .unwrap();
        assert_eq!(field(&|new| new.time = "24:00".to_owned()), "time");
        assert_eq!(field(&|new| new.days.clear()), "days");
        assert_eq!(
            field(&|new| new.remote = Some("outro".to_owned())),
            "remote"
        );
        assert!(list(&history).unwrap().is_empty());

        let next = schedules::create(
            &history,
            schedules::NewSchedule {
                name: input.name.clone(),
                connection: input.connection.clone(),
                minute_of_day: minute_of_day(&input.time).unwrap(),
                weekdays: weekdays(&input.days).unwrap(),
                timezone: Some("UTC".to_owned()),
                window_minutes: DEFAULT_WINDOW_MINUTES,
                runner: settings(&history, &path).unwrap().runner.choice(),
                output_dir: None,
                compress: input.compress,
                recipients: Vec::new(),
                recipients_file: None,
                remote: None,
            },
            OffsetDateTime::now_utc(),
        )
        .unwrap();
        assert_eq!(next.weekdays, 0b001_0001);
        assert_eq!(list(&history).unwrap()[0].time, input.time);
        assert_eq!(field(&|_| {}), "name");

        assert!(remove(&history, &input.name).unwrap().is_empty());
        assert!(remove(&history, &input.name).is_err());
    }
}
