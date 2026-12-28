use database_backup_history::{History, is_valid_profile_name};
use serde::Serialize;
use time::OffsetDateTime;

use super::{BridgeError, started_at};
use crate::schedules;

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
    pub enabled: bool,
    pub next_run_at: String,
    pub last_run: Option<LastRun>,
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
}
