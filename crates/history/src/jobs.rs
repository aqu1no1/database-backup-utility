use std::fmt;
use std::str::FromStr;

use rusqlite::{Row, params};
use time::OffsetDateTime;

use crate::{ExecutionStatus, History, HistoryError, new_id, now, parse_time};

const COLUMNS: &str = "id, kind, origin, connection, status, queued_at, started_at, finished_at, error_code, schedule";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobKind {
    Backup,
    Restore,
}

impl JobKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Backup => "backup",
            Self::Restore => "restore",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobStatus {
    Queued,
    Running,
    Succeeded,
    Failed,
    Canceled,
}

impl JobStatus {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Running => "running",
            Self::Succeeded => "succeeded",
            Self::Failed => "failed",
            Self::Canceled => "canceled",
        }
    }
}

impl fmt::Display for JobStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for JobStatus {
    type Err = HistoryError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "queued" => Ok(Self::Queued),
            "running" => Ok(Self::Running),
            "succeeded" => Ok(Self::Succeeded),
            "failed" => Ok(Self::Failed),
            "canceled" => Ok(Self::Canceled),
            other => Err(HistoryError::InvalidStatus(other.to_owned())),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct NewJob<'a> {
    pub kind: JobKind,
    pub connection: &'a str,
    pub schedule: Option<&'a str>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobRecord {
    pub id: String,
    pub kind: String,
    pub origin: String,
    pub connection: String,
    pub status: JobStatus,
    pub queued_at: OffsetDateTime,
    pub started_at: Option<OffsetDateTime>,
    pub finished_at: Option<OffsetDateTime>,
    pub error_code: Option<String>,
    pub schedule: Option<String>,
}

impl History {
    #[must_use]
    pub fn new_job_id() -> String {
        new_id()
    }

    pub fn queue_job(&self, id: &str, job: &NewJob<'_>) -> Result<(), HistoryError> {
        self.conn.execute(
            "INSERT INTO jobs (id, kind, origin, connection, schedule, status, queued_at)
             VALUES (?1, ?2, ?3, ?4, ?5, 'queued', ?6)",
            params![
                id,
                job.kind.as_str(),
                if job.schedule.is_some() {
                    "schedule"
                } else {
                    "desktop"
                },
                job.connection,
                job.schedule,
                now()?
            ],
        )?;
        Ok(())
    }

    pub fn start_job(&self, id: &str) -> Result<(), HistoryError> {
        let updated = self.conn.execute(
            "UPDATE jobs SET status = 'running', started_at = ?2
             WHERE id = ?1 AND status = 'queued'",
            params![id, now()?],
        )?;
        ensure_updated(updated, id)
    }

    pub fn finish_job(
        &self,
        id: &str,
        status: ExecutionStatus,
        error_code: Option<&str>,
    ) -> Result<(), HistoryError> {
        if status == ExecutionStatus::Running {
            return Err(HistoryError::FinishWithRunning);
        }
        let updated = self.conn.execute(
            "UPDATE jobs SET status = ?2, finished_at = ?3, error_code = ?4
             WHERE id = ?1 AND status IN ('queued', 'running')",
            params![id, status.as_str(), now()?, error_code],
        )?;
        ensure_updated(updated, id)
    }

    pub fn active_job_ids(&self) -> Result<Vec<String>, HistoryError> {
        let mut statement = self
            .conn
            .prepare("SELECT id FROM jobs WHERE status IN ('queued', 'running')")?;
        let rows = statement.query_map([], |row| row.get(0))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn list_jobs(&self, limit: u32) -> Result<Vec<JobRecord>, HistoryError> {
        let mut statement = self.conn.prepare(&format!(
            "SELECT {COLUMNS} FROM jobs ORDER BY queued_at DESC, id DESC LIMIT ?1"
        ))?;
        let rows = statement.query_map([limit], RawJob::from_row)?;
        rows.map(|row| row?.try_into()).collect()
    }

    pub fn scheduled_jobs(
        &self,
        schedule: Option<&str>,
        limit: u32,
    ) -> Result<Vec<JobRecord>, HistoryError> {
        let mut statement = self.conn.prepare(&format!(
            "SELECT {COLUMNS} FROM jobs
             WHERE schedule IS NOT NULL AND (?1 IS NULL OR schedule = ?1)
             ORDER BY queued_at DESC, id DESC LIMIT ?2"
        ))?;
        let rows = statement.query_map(params![schedule, limit], RawJob::from_row)?;
        rows.map(|row| row?.try_into()).collect()
    }
}

fn ensure_updated(updated: usize, id: &str) -> Result<(), HistoryError> {
    if updated == 0 {
        return Err(HistoryError::ExecutionNotRunning { id: id.to_owned() });
    }
    Ok(())
}

struct RawJob {
    id: String,
    kind: String,
    origin: String,
    connection: String,
    status: String,
    queued_at: String,
    started_at: Option<String>,
    finished_at: Option<String>,
    error_code: Option<String>,
    schedule: Option<String>,
}

impl RawJob {
    fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get(0)?,
            kind: row.get(1)?,
            origin: row.get(2)?,
            connection: row.get(3)?,
            status: row.get(4)?,
            queued_at: row.get(5)?,
            started_at: row.get(6)?,
            finished_at: row.get(7)?,
            error_code: row.get(8)?,
            schedule: row.get(9)?,
        })
    }
}

impl TryFrom<RawJob> for JobRecord {
    type Error = HistoryError;

    fn try_from(raw: RawJob) -> Result<Self, Self::Error> {
        Ok(Self {
            id: raw.id,
            kind: raw.kind,
            origin: raw.origin,
            connection: raw.connection,
            status: raw.status.parse()?,
            queued_at: parse_time(&raw.queued_at)?,
            started_at: raw.started_at.as_deref().map(parse_time).transpose()?,
            finished_at: raw.finished_at.as_deref().map(parse_time).transpose()?,
            error_code: raw.error_code,
            schedule: raw.schedule,
        })
    }
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;
    use crate::DATABASE_FILE;

    #[test]
    fn a_job_goes_from_queued_to_running_and_finishes_only_once() {
        let dir = TempDir::new().unwrap();
        let history = History::open(&dir.path().join(DATABASE_FILE)).unwrap();
        let id = History::new_job_id();
        history
            .queue_job(
                &id,
                &NewJob {
                    kind: JobKind::Backup,
                    connection: "prod",
                    schedule: Some("noite"),
                },
            )
            .unwrap();
        assert_eq!(history.list_jobs(10).unwrap()[0].status, JobStatus::Queued);
        assert_eq!(history.active_job_ids().unwrap(), std::slice::from_ref(&id));

        history.start_job(&id).unwrap();
        assert!(history.start_job(&id).is_err());
        history
            .finish_job(&id, ExecutionStatus::Failed, Some("unreachable"))
            .unwrap();

        assert!(
            history
                .finish_job(&id, ExecutionStatus::Succeeded, None)
                .is_err()
        );
        let job = &history.list_jobs(10).unwrap()[0];
        assert_eq!(job.origin, "schedule");
        assert_eq!(history.scheduled_jobs(Some("noite"), 10).unwrap().len(), 1);
        assert!(
            history
                .scheduled_jobs(Some("outro"), 10)
                .unwrap()
                .is_empty()
        );
        assert_eq!(job.status, JobStatus::Failed);
        assert_eq!(job.error_code.as_deref(), Some("unreachable"));
        assert!(job.started_at.is_some() && job.finished_at.is_some());
        assert!(history.active_job_ids().unwrap().is_empty());
    }
}
