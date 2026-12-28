use std::fs::{File, OpenOptions, TryLockError};
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::time::Duration;

use database_backup_history::{ExecutionStatus, History, HistoryError, NewJob};
use database_backup_storage::sha256_text;

use crate::{Cancellation, ErrorCode, OperationError};

pub const MAX_RUNNING_JOBS: usize = 2;
pub const INTERRUPTED: &str = "interrupted";

const LOCK_DIR: &str = "locks";
const POLL_INTERVAL: Duration = Duration::from_millis(250);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobState {
    Queued,
    Running,
}

impl JobState {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Running => "running",
        }
    }
}

#[derive(Debug)]
struct Admission {
    _database: File,
    _slot: File,
}

#[derive(Debug)]
pub struct Job {
    id: String,
    history_path: PathBuf,
    owner: File,
    admission: Option<Admission>,
    cancellation: Cancellation,
}

impl Job {
    pub fn enqueue(
        history_path: &Path,
        new: &NewJob<'_>,
        cancellation: Cancellation,
    ) -> Result<Self, OperationError> {
        let history = open(history_path)?;
        std::fs::create_dir_all(lock_dir(history_path)).map_err(|error| lock_error(&error))?;
        fail_abandoned(&history, history_path)?;
        let id = History::new_job_id();
        let path = owner_path(history_path, &id);
        let owner = try_lock(&path)?.ok_or_else(|| {
            OperationError::new(ErrorCode::Internal, "o lock do job já está em uso")
        })?;
        if let Err(error) = history.queue_job(&id, new) {
            let _ = std::fs::remove_file(&path);
            return Err(OperationError::internal(&error));
        }
        Ok(Self {
            id,
            history_path: history_path.to_owned(),
            owner,
            admission: None,
            cancellation,
        })
    }

    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    #[must_use]
    pub fn history_path(&self) -> &Path {
        &self.history_path
    }

    #[must_use]
    pub fn cancellation(&self) -> Cancellation {
        self.cancellation.clone()
    }

    pub async fn admit(&mut self, database: &str) -> Result<(), OperationError> {
        let directory = lock_dir(&self.history_path);
        let admission = loop {
            if self.cancellation.is_canceled() {
                return Err(canceled());
            }
            if let Some(admission) = try_admit(&directory, database)? {
                break admission;
            }
            tokio::select! {
                () = self.cancellation.canceled() => return Err(canceled()),
                () = tokio::time::sleep(POLL_INTERVAL) => {}
            }
        };
        open(&self.history_path)?
            .start_job(&self.id)
            .map_err(|error| OperationError::internal(&error))?;
        self.admission = Some(admission);
        Ok(())
    }

    pub fn finish(self, error_code: Option<&str>) -> Result<(), OperationError> {
        let status = match error_code {
            None => ExecutionStatus::Succeeded,
            Some(code) if code == ErrorCode::Canceled.as_str() => ExecutionStatus::Canceled,
            Some(_) => ExecutionStatus::Failed,
        };
        open(&self.history_path)?
            .finish_job(&self.id, status, error_code)
            .map_err(|error| OperationError::internal(&error))?;
        let path = owner_path(&self.history_path, &self.id);
        drop(self.owner);
        let _ = std::fs::remove_file(path);
        Ok(())
    }
}

#[must_use]
pub fn server_key(host: &str, port: u16, database: &str) -> String {
    let host = host.to_ascii_lowercase();
    let loopback = host == "localhost"
        || host
            .trim_matches(['[', ']'])
            .parse::<IpAddr>()
            .is_ok_and(|address| address.is_loopback());
    let host = if loopback { "localhost" } else { host.as_str() };
    format!("server:{host}:{port}/{database}")
}

#[must_use]
pub fn file_key(path: &Path) -> String {
    let resolved = path.canonicalize().ok().or_else(|| {
        let parent = path.parent()?.canonicalize().ok()?;
        Some(parent.join(path.file_name()?))
    });
    format!("file:{}", resolved.as_deref().unwrap_or(path).display())
}

fn try_admit(directory: &Path, database: &str) -> Result<Option<Admission>, OperationError> {
    let name = format!("database-{}.lock", sha256_text(database));
    let Some(database) = try_lock(&directory.join(name))? else {
        return Ok(None);
    };
    for index in 0..MAX_RUNNING_JOBS {
        if let Some(slot) = try_lock(&directory.join(format!("slot-{index}.lock")))? {
            return Ok(Some(Admission {
                _database: database,
                _slot: slot,
            }));
        }
    }
    Ok(None)
}

fn fail_abandoned(history: &History, history_path: &Path) -> Result<(), OperationError> {
    let ids = history
        .active_job_ids()
        .map_err(|error| OperationError::internal(&error))?;
    for id in ids {
        let path = owner_path(history_path, &id);
        let Some(owner) = try_lock(&path)? else {
            continue;
        };
        match history.finish_job(&id, ExecutionStatus::Failed, Some(INTERRUPTED)) {
            Ok(()) | Err(HistoryError::ExecutionNotRunning { .. }) => {}
            Err(error) => return Err(OperationError::internal(&error)),
        }
        drop(owner);
        let _ = std::fs::remove_file(path);
    }
    Ok(())
}

fn try_lock(path: &Path) -> Result<Option<File>, OperationError> {
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)
        .map_err(|error| lock_error(&error))?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(error)) => Err(lock_error(&error)),
    }
}

fn open(history_path: &Path) -> Result<History, OperationError> {
    History::open(history_path).map_err(|error| OperationError::internal(&error))
}

fn lock_dir(history_path: &Path) -> PathBuf {
    history_path.with_file_name(LOCK_DIR)
}

fn owner_path(history_path: &Path, id: &str) -> PathBuf {
    lock_dir(history_path).join(format!("job-{id}.lock"))
}

fn canceled() -> OperationError {
    OperationError::new(ErrorCode::Canceled, "operação cancelada na fila")
}

fn lock_error(error: &std::io::Error) -> OperationError {
    OperationError::new(
        ErrorCode::Internal,
        format!("falha ao controlar a fila de jobs: {error}"),
    )
}

#[cfg(test)]
mod tests {
    use database_backup_history::{DATABASE_FILE, JobKind, JobOrigin, JobRecord, JobStatus};
    use tempfile::TempDir;

    use super::*;

    const SHORT: Duration = Duration::from_millis(600);
    const LONG: Duration = Duration::from_secs(10);

    struct Queue {
        _dir: TempDir,
        path: PathBuf,
    }

    impl Queue {
        fn new() -> Self {
            let dir = TempDir::new().unwrap();
            let path = dir.path().join(DATABASE_FILE);
            Self { _dir: dir, path }
        }

        fn enqueue(&self) -> Job {
            let new = NewJob {
                kind: JobKind::Backup,
                origin: JobOrigin::Desktop,
                connection: "prod",
            };
            Job::enqueue(&self.path, &new, Cancellation::new()).unwrap()
        }

        async fn running(&self, database: &str) -> Job {
            let mut job = self.enqueue();
            job.admit(database).await.unwrap();
            job
        }

        fn record(&self, id: &str) -> JobRecord {
            let history = History::open(&self.path).unwrap();
            let jobs = history.list_jobs(50).unwrap();
            jobs.into_iter().find(|job| job.id == id).unwrap()
        }
    }

    async fn still_waiting(job: &mut Job, database: &str) -> bool {
        tokio::time::timeout(SHORT, job.admit(database))
            .await
            .is_err()
    }

    #[tokio::test]
    async fn a_third_job_waits_until_one_of_the_two_slots_is_free() {
        let queue = Queue::new();
        let first = queue.running("a").await;
        let _second = queue.running("b").await;
        let mut third = queue.enqueue();

        assert!(still_waiting(&mut third, "c").await);
        assert_eq!(queue.record(third.id()).status, JobStatus::Queued);

        first.finish(None).unwrap();
        tokio::time::timeout(LONG, third.admit("c"))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(queue.record(third.id()).status, JobStatus::Running);
    }

    #[tokio::test]
    async fn jobs_of_the_same_database_never_overlap_and_do_not_block_others() {
        let queue = Queue::new();
        let first = queue.running("a").await;
        let mut same = queue.enqueue();

        assert!(still_waiting(&mut same, "a").await);
        let other = queue.running("b").await;
        other.finish(None).unwrap();

        first.finish(Some("backup_failed")).unwrap();
        tokio::time::timeout(LONG, same.admit("a"))
            .await
            .unwrap()
            .unwrap();
    }

    #[tokio::test]
    async fn canceling_in_the_queue_ends_the_wait_without_taking_a_slot() {
        let queue = Queue::new();
        let first = queue.running("a").await;
        let mut waiting = queue.enqueue();
        let cancellation = waiting.cancellation();
        let id = waiting.id().to_owned();

        let (result, ()) = tokio::join!(waiting.admit("a"), async {
            tokio::time::sleep(Duration::from_millis(50)).await;
            cancellation.cancel();
        });
        let error = result.unwrap_err();
        assert_eq!(error.code(), ErrorCode::Canceled);
        waiting.finish(Some(error.code().as_str())).unwrap();

        let record = queue.record(&id);
        assert_eq!(record.status, JobStatus::Canceled);
        assert!(record.started_at.is_none());
        first.finish(None).unwrap();
        queue.running("a").await.finish(None).unwrap();
    }

    #[tokio::test]
    async fn jobs_of_a_dead_process_are_failed_and_release_the_database() {
        let queue = Queue::new();
        let alive = queue.running("b").await;
        let dead = queue.running("a").await;
        let dead_id = dead.id().to_owned();
        drop(dead);

        queue.running("a").await.finish(None).unwrap();

        let record = queue.record(&dead_id);
        assert_eq!(record.status, JobStatus::Failed);
        assert_eq!(record.error_code.as_deref(), Some(INTERRUPTED));
        assert_eq!(queue.record(alive.id()).status, JobStatus::Running);
    }

    #[test]
    fn different_names_of_the_same_database_share_the_key() {
        assert_eq!(
            server_key("LOCALHOST", 5432, "app"),
            server_key("127.0.0.1", 5432, "app")
        );
        assert_ne!(
            server_key("localhost", 5432, "app"),
            server_key("localhost", 5433, "app")
        );

        let dir = TempDir::new().unwrap();
        let file = dir.path().join("app.sqlite3");
        let before = file_key(&file);
        std::fs::write(&file, b"").unwrap();
        assert_eq!(before, file_key(&dir.path().join(".").join("app.sqlite3")));
    }
}
