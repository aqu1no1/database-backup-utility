use rusqlite::{OptionalExtension, Row, params};
use time::OffsetDateTime;

use crate::{History, HistoryError, JobRecord, format_time, new_id, now, parse_time};

const COLUMNS: &str = "name, connection, minute_of_day, weekdays, timezone, window_minutes, runner,
    output_dir, compress, recipients, recipients_file, enabled, next_run_at, last_run_at, remote";

pub const MISSED: &str = "missed";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Schedule {
    pub name: String,
    pub connection: String,
    pub minute_of_day: u16,
    pub weekdays: u8,
    pub timezone: String,
    pub window_minutes: u16,
    pub runner: String,
    pub output_dir: Option<String>,
    pub compress: bool,
    pub recipients: Vec<String>,
    pub recipients_file: Option<String>,
    pub enabled: bool,
    pub next_run_at: OffsetDateTime,
    pub last_run_at: Option<OffsetDateTime>,
    pub remote: Option<String>,
}

impl History {
    pub fn add_schedule(&self, schedule: &Schedule) -> Result<(), HistoryError> {
        let inserted = self.conn.execute(
            "INSERT INTO schedules (name, connection, minute_of_day, weekdays, timezone,
                window_minutes, runner, output_dir, compress, recipients, recipients_file, enabled,
                next_run_at, created_at, remote)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
             ON CONFLICT(name) DO NOTHING",
            params![
                schedule.name,
                schedule.connection,
                schedule.minute_of_day,
                schedule.weekdays,
                schedule.timezone,
                schedule.window_minutes,
                schedule.runner,
                schedule.output_dir,
                schedule.compress,
                schedule.recipients.join("\n"),
                schedule.recipients_file,
                schedule.enabled,
                format_time(schedule.next_run_at)?,
                now()?,
                schedule.remote
            ],
        )?;
        if inserted == 0 {
            return Err(HistoryError::ScheduleExists(schedule.name.clone()));
        }
        Ok(())
    }

    pub fn get_schedule(&self, name: &str) -> Result<Option<Schedule>, HistoryError> {
        self.conn
            .query_row(
                &format!("SELECT {COLUMNS} FROM schedules WHERE name = ?1"),
                [name],
                RawSchedule::from_row,
            )
            .optional()?
            .map(Schedule::try_from)
            .transpose()
    }

    pub fn list_schedules(&self) -> Result<Vec<Schedule>, HistoryError> {
        let mut statement = self
            .conn
            .prepare(&format!("SELECT {COLUMNS} FROM schedules ORDER BY name"))?;
        let rows = statement.query_map([], RawSchedule::from_row)?;
        rows.map(|row| row?.try_into()).collect()
    }

    pub fn remove_schedule(&self, name: &str) -> Result<bool, HistoryError> {
        Ok(self
            .conn
            .execute("DELETE FROM schedules WHERE name = ?1", [name])?
            != 0)
    }

    pub fn set_schedule_enabled(
        &self,
        name: &str,
        enabled: bool,
        next_run_at: OffsetDateTime,
    ) -> Result<bool, HistoryError> {
        Ok(self.conn.execute(
            "UPDATE schedules SET enabled = ?2, next_run_at = ?3 WHERE name = ?1",
            params![name, enabled, format_time(next_run_at)?],
        )? != 0)
    }

    pub fn claim_schedule(
        &self,
        schedule: &Schedule,
        ran_at: Option<OffsetDateTime>,
        next_run_at: OffsetDateTime,
    ) -> Result<bool, HistoryError> {
        Ok(self.conn.execute(
            "UPDATE schedules SET next_run_at = ?3, last_run_at = coalesce(?4, last_run_at)
             WHERE name = ?1 AND next_run_at = ?2 AND enabled = 1",
            params![
                schedule.name,
                format_time(schedule.next_run_at)?,
                format_time(next_run_at)?,
                ran_at.map(format_time).transpose()?
            ],
        )? != 0)
    }

    pub fn record_missed_run(&self, schedule: &Schedule) -> Result<(), HistoryError> {
        self.conn.execute(
            "INSERT INTO jobs (id, kind, origin, connection, schedule, status, queued_at,
                finished_at, error_code)
             VALUES (?1, 'backup', 'schedule', ?2, ?3, 'failed', ?4, ?4, ?5)",
            params![new_id(), schedule.connection, schedule.name, now()?, MISSED],
        )?;
        Ok(())
    }

    pub fn last_scheduled_job(&self, name: &str) -> Result<Option<JobRecord>, HistoryError> {
        Ok(self.scheduled_jobs(Some(name), 1)?.into_iter().next())
    }
}

struct RawSchedule {
    schedule: Schedule,
    next_run_at: String,
    last_run_at: Option<String>,
}

impl RawSchedule {
    fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        let recipients: String = row.get(9)?;
        Ok(Self {
            schedule: Schedule {
                name: row.get(0)?,
                connection: row.get(1)?,
                minute_of_day: row.get(2)?,
                weekdays: row.get(3)?,
                timezone: row.get(4)?,
                window_minutes: row.get(5)?,
                runner: row.get(6)?,
                output_dir: row.get(7)?,
                compress: row.get(8)?,
                recipients: recipients.lines().map(str::to_owned).collect(),
                recipients_file: row.get(10)?,
                enabled: row.get(11)?,
                next_run_at: OffsetDateTime::UNIX_EPOCH,
                last_run_at: None,
                remote: row.get(14)?,
            },
            next_run_at: row.get(12)?,
            last_run_at: row.get(13)?,
        })
    }
}

impl TryFrom<RawSchedule> for Schedule {
    type Error = HistoryError;

    fn try_from(raw: RawSchedule) -> Result<Self, Self::Error> {
        Ok(Self {
            next_run_at: parse_time(&raw.next_run_at)?,
            last_run_at: raw.last_run_at.as_deref().map(parse_time).transpose()?,
            ..raw.schedule
        })
    }
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;
    use time::macros::datetime;

    use super::*;
    use crate::{DATABASE_FILE, JobStatus};

    fn schedule() -> Schedule {
        Schedule {
            name: "noite".to_owned(),
            connection: "prod".to_owned(),
            minute_of_day: 150,
            weekdays: 0b001_1111,
            timezone: "America/Sao_Paulo".to_owned(),
            window_minutes: 60,
            runner: "auto".to_owned(),
            output_dir: None,
            compress: true,
            recipients: vec!["age1a".to_owned(), "age1b".to_owned()],
            recipients_file: None,
            enabled: true,
            next_run_at: datetime!(2026-12-01 05:30 UTC),
            last_run_at: None,
            remote: Some("nuvem".to_owned()),
        }
    }

    #[test]
    fn a_due_run_is_claimed_only_once_and_never_while_paused() {
        let dir = TempDir::new().unwrap();
        let history = History::open(&dir.path().join(DATABASE_FILE)).unwrap();
        let first = schedule();
        history.add_schedule(&first).unwrap();
        assert!(matches!(
            history.add_schedule(&first),
            Err(HistoryError::ScheduleExists(_))
        ));
        assert_eq!(
            history.list_schedules().unwrap(),
            std::slice::from_ref(&first)
        );

        let ran = datetime!(2026-12-01 05:31 UTC);
        let next = datetime!(2026-12-02 05:30 UTC);
        assert!(history.claim_schedule(&first, Some(ran), next).unwrap());
        assert!(!history.claim_schedule(&first, Some(ran), next).unwrap());

        let claimed = history.get_schedule("noite").unwrap().unwrap();
        assert_eq!(claimed.last_run_at, Some(ran));
        assert_eq!(claimed.next_run_at, next);

        assert!(history.set_schedule_enabled("noite", false, next).unwrap());
        assert!(!history.claim_schedule(&claimed, Some(next), next).unwrap());
        assert!(history.remove_schedule("noite").unwrap());
        assert!(!history.remove_schedule("noite").unwrap());
    }

    #[test]
    fn a_missed_run_stays_in_the_history_after_the_schedule_is_removed() {
        let dir = TempDir::new().unwrap();
        let history = History::open(&dir.path().join(DATABASE_FILE)).unwrap();
        history.add_schedule(&schedule()).unwrap();
        history.record_missed_run(&schedule()).unwrap();
        history.remove_schedule("noite").unwrap();

        let job = history.last_scheduled_job("noite").unwrap().unwrap();
        assert_eq!(job.status, JobStatus::Failed);
        assert_eq!(job.error_code.as_deref(), Some(MISSED));
        assert!(history.last_scheduled_job("outro").unwrap().is_none());
    }
}
