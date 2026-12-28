mod jobs;
mod remotes;
mod schedules;

use std::fmt;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use directories::ProjectDirs;
use rusqlite::{Connection, OptionalExtension, Row, params};
use rusqlite_migration::{M, Migrations};
use thiserror::Error;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
use uuid::Uuid;

pub use jobs::{JobKind, JobRecord, JobStatus, NewJob};
pub use remotes::Remote;
pub use schedules::{MISSED, Schedule};

pub const DATA_DIR_ENV: &str = "DBU_DATA_DIR";
pub const DATABASE_FILE: &str = "history.sqlite3";

const MIGRATIONS: &[M<'static>] = &[
    M::up(include_str!("../migrations/0001_initial.sql")),
    M::up(include_str!("../migrations/0002_restores.sql")),
    M::up(include_str!(
        "../migrations/0003_restore_checksum_verified.sql"
    )),
    M::up(include_str!("../migrations/0004_restore_targets.sql")),
    M::up(include_str!("../migrations/0005_profiles.sql")),
    M::up(include_str!("../migrations/0006_mariadb.sql")).foreign_key_check(),
    M::up(include_str!("../migrations/0007_profile_keyring.sql")),
    M::up(include_str!("../migrations/0008_settings.sql")),
    M::up(include_str!("../migrations/0009_desktop_profiles.sql")),
    M::up(include_str!("../migrations/0010_jobs.sql")),
    M::up(include_str!("../migrations/0011_schedules.sql")),
    M::up(include_str!("../migrations/0012_remotes.sql")),
    M::up(include_str!("../migrations/0013_notifications.sql")),
];

pub const MAX_PROFILE_NAME_BYTES: usize = 64;

#[derive(Debug, Error)]
pub enum HistoryError {
    #[error("não foi possível determinar o diretório de dados do usuário; defina {DATA_DIR_ENV}")]
    NoDataDir,
    #[error("falha ao criar o diretório do histórico {path}")]
    CreateDir {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("falha no banco do histórico")]
    Sqlite(#[from] rusqlite::Error),
    #[error("falha ao aplicar as migrations do histórico")]
    Migration(#[from] rusqlite_migration::Error),
    #[error("data inválida no histórico")]
    Timestamp,
    #[error("status inválido no histórico: {0}")]
    InvalidStatus(String),
    #[error("a execução {id} não existe ou já foi finalizada")]
    ExecutionNotRunning { id: String },
    #[error("uma execução não pode ser finalizada com o status running")]
    FinishWithRunning,
    #[error("o perfil {0} já existe")]
    ProfileExists(String),
    #[error("o agendamento {0} já existe")]
    ScheduleExists(String),
    #[error("o armazenamento {0} já existe")]
    RemoteExists(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectionProfile {
    pub name: String,
    pub engine: String,
    pub host: String,
    pub port: u16,
    pub database_name: String,
    pub username: String,
    pub tls: String,
    pub auth_database: Option<String>,
    pub password_file: Option<String>,
    pub keyring: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlackWebhook {
    pub credential_file: Option<String>,
    pub keyring: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SqliteProfile {
    pub name: String,
    pub path: String,
}

#[must_use]
pub fn is_valid_profile_name(name: &str) -> bool {
    name.len() <= MAX_PROFILE_NAME_BYTES
        && name
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphanumeric)
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecutionStatus {
    Running,
    Succeeded,
    Failed,
    Canceled,
}

impl ExecutionStatus {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Succeeded => "succeeded",
            Self::Failed => "failed",
            Self::Canceled => "canceled",
        }
    }
}

impl fmt::Display for ExecutionStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for ExecutionStatus {
    type Err = HistoryError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "running" => Ok(Self::Running),
            "succeeded" => Ok(Self::Succeeded),
            "failed" => Ok(Self::Failed),
            "canceled" => Ok(Self::Canceled),
            other => Err(HistoryError::InvalidStatus(other.to_owned())),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct NewConnection<'a> {
    pub display_name: &'a str,
    pub engine: &'a str,
    pub host: Option<&'a str>,
    pub port: Option<u16>,
    pub database_name: &'a str,
    pub username: Option<&'a str>,
    pub secret_ref: Option<&'a str>,
}

#[derive(Debug, Clone, Copy)]
pub struct NewArtifact<'a> {
    pub location: &'a str,
    pub format: &'a str,
    pub size_bytes: u64,
    pub checksum_sha256: Option<&'a str>,
    pub tool_version: Option<&'a str>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RestoreMode {
    Create,
    Overwrite,
}

impl RestoreMode {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Create => "create",
            Self::Overwrite => "overwrite",
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct NewRestore<'a> {
    pub artifact_id: Option<&'a str>,
    pub source_location: &'a str,
    pub source_sha256: Option<&'a str>,
    /// `false` quando o checksum foi aceito sem referência (`--allow-unverified`).
    pub checksum_verified: bool,
    pub engine: &'a str,
    pub target_host: Option<&'a str>,
    pub target_port: Option<u16>,
    pub target_database: &'a str,
    pub mode: RestoreMode,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestoreRecord {
    pub id: String,
    pub engine: String,
    pub artifact_id: Option<String>,
    pub source_location: String,
    pub checksum_verified: bool,
    pub target_database: String,
    pub mode: String,
    pub previous_database: Option<String>,
    pub status: ExecutionStatus,
    pub started_at: OffsetDateTime,
    pub duration_ms: Option<i64>,
    pub error_message: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupSummary {
    pub execution_id: String,
    pub engine: String,
    pub database: String,
    pub host: Option<String>,
    pub port: Option<u16>,
    pub status: ExecutionStatus,
    pub started_at: OffsetDateTime,
    pub duration_ms: Option<i64>,
    pub error_message: Option<String>,
    pub location: Option<String>,
    pub size_bytes: Option<u64>,
    pub checksum_sha256: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecutionRecord {
    pub id: String,
    pub job_id: String,
    pub status: ExecutionStatus,
    pub started_at: OffsetDateTime,
    pub finished_at: Option<OffsetDateTime>,
    pub duration_ms: Option<i64>,
    pub error_message: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtifactRecord {
    pub id: String,
    pub execution_id: String,
    pub location: String,
    pub format: String,
    pub size_bytes: u64,
    pub checksum_sha256: Option<String>,
    pub tool_version: Option<String>,
    pub created_at: OffsetDateTime,
}

pub struct History {
    conn: Connection,
}

impl History {
    pub fn default_path() -> Result<PathBuf, HistoryError> {
        if let Some(dir) = std::env::var_os(DATA_DIR_ENV).filter(|value| !value.is_empty()) {
            return Ok(PathBuf::from(dir).join(DATABASE_FILE));
        }
        ProjectDirs::from("dev", "aqu1no1", "database-backup-utility")
            .map(|dirs| dirs.data_dir().join(DATABASE_FILE))
            .ok_or(HistoryError::NoDataDir)
    }

    pub fn open(path: &Path) -> Result<Self, HistoryError> {
        Self::open_with(path, &Migrations::from_slice(MIGRATIONS))
    }

    fn open_with(path: &Path, migrations: &Migrations<'_>) -> Result<Self, HistoryError> {
        if let Some(parent) = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            std::fs::create_dir_all(parent).map_err(|source| HistoryError::CreateDir {
                path: parent.to_owned(),
                source,
            })?;
        }
        let mut conn = Connection::open(path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "foreign_keys", false)?;
        migrations.to_latest(&mut conn)?;
        conn.pragma_update(None, "foreign_keys", true)?;
        Ok(Self { conn })
    }

    pub fn schema_version(&self) -> Result<i64, HistoryError> {
        Ok(self
            .conn
            .pragma_query_value(None, "user_version", |row| row.get(0))?)
    }

    pub fn add_profile(&self, profile: &ConnectionProfile) -> Result<(), HistoryError> {
        let inserted = self.conn.execute(
            "INSERT INTO profiles
             (name, engine, host, port, database_name, username, tls, auth_database, password_file,
              keyring)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT(name) DO NOTHING",
            params![
                profile.name,
                profile.engine,
                profile.host,
                profile.port,
                profile.database_name,
                profile.username,
                profile.tls,
                profile.auth_database,
                profile.password_file,
                profile.keyring
            ],
        )?;
        if inserted == 0 {
            return Err(HistoryError::ProfileExists(profile.name.clone()));
        }
        Ok(())
    }

    pub fn get_profile(&self, name: &str) -> Result<Option<ConnectionProfile>, HistoryError> {
        Ok(self.conn.query_row(
            "SELECT name, engine, host, port, database_name, username, tls, auth_database, password_file,
                    keyring
             FROM profiles WHERE name = ?1", [name], profile_from_row,
        ).optional()?)
    }

    pub fn list_profiles(&self) -> Result<Vec<ConnectionProfile>, HistoryError> {
        let mut statement = self.conn.prepare(
            "SELECT name, engine, host, port, database_name, username, tls, auth_database, password_file,
                    keyring
             FROM profiles ORDER BY name",
        )?;
        let rows = statement.query_map([], profile_from_row)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn remove_profile(&self, name: &str) -> Result<bool, HistoryError> {
        Ok(self
            .conn
            .execute("DELETE FROM profiles WHERE name = ?1", [name])?
            != 0)
    }

    pub fn add_sqlite_profile(&self, profile: &SqliteProfile) -> Result<(), HistoryError> {
        let inserted = self.conn.execute(
            "INSERT INTO file_profiles (name, path) VALUES (?1, ?2)
             ON CONFLICT(name) DO NOTHING",
            params![profile.name, profile.path],
        )?;
        if inserted == 0 {
            return Err(HistoryError::ProfileExists(profile.name.clone()));
        }
        Ok(())
    }

    pub fn get_sqlite_profile(&self, name: &str) -> Result<Option<SqliteProfile>, HistoryError> {
        Ok(self
            .conn
            .query_row(
                "SELECT name, path FROM file_profiles WHERE name = ?1",
                [name],
                sqlite_profile_from_row,
            )
            .optional()?)
    }

    pub fn list_sqlite_profiles(&self) -> Result<Vec<SqliteProfile>, HistoryError> {
        let mut statement = self
            .conn
            .prepare("SELECT name, path FROM file_profiles ORDER BY name")?;
        let rows = statement.query_map([], sqlite_profile_from_row)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn remove_sqlite_profile(&self, name: &str) -> Result<bool, HistoryError> {
        Ok(self
            .conn
            .execute("DELETE FROM file_profiles WHERE name = ?1", [name])?
            != 0)
    }

    pub fn mark_profile_validated(&self, name: &str) -> Result<(), HistoryError> {
        self.conn.execute(
            "INSERT INTO profile_validations (name, validated_at) VALUES (?1, ?2)
             ON CONFLICT(name) DO UPDATE SET validated_at = excluded.validated_at",
            params![name, now()?],
        )?;
        Ok(())
    }

    pub fn validated_profiles(&self) -> Result<Vec<String>, HistoryError> {
        let mut statement = self
            .conn
            .prepare("SELECT name FROM profile_validations ORDER BY name")?;
        let rows = statement.query_map([], |row| row.get(0))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn slack_webhook(&self) -> Result<Option<SlackWebhook>, HistoryError> {
        Ok(self
            .conn
            .query_row(
                "SELECT credential_file, keyring FROM notifications WHERE channel = 'slack'",
                [],
                |row| {
                    Ok(SlackWebhook {
                        credential_file: row.get(0)?,
                        keyring: row.get(1)?,
                    })
                },
            )
            .optional()?)
    }

    pub fn save_slack_webhook(&self, webhook: &SlackWebhook) -> Result<(), HistoryError> {
        self.conn.execute(
            "INSERT INTO notifications (channel, credential_file, keyring) VALUES ('slack', ?1, ?2)
             ON CONFLICT(channel) DO UPDATE
             SET credential_file = excluded.credential_file, keyring = excluded.keyring",
            params![webhook.credential_file, webhook.keyring],
        )?;
        Ok(())
    }

    pub fn remove_slack_webhook(&self) -> Result<bool, HistoryError> {
        Ok(self.conn.execute("DELETE FROM notifications", [])? != 0)
    }

    pub fn settings(&self) -> Result<Vec<(String, String)>, HistoryError> {
        let mut statement = self
            .conn
            .prepare("SELECT key, value FROM settings ORDER BY key")?;
        let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn save_settings(&self, entries: &[(&str, &str)]) -> Result<(), HistoryError> {
        let transaction = self.conn.unchecked_transaction()?;
        for (key, value) in entries {
            transaction.execute(
                "INSERT INTO settings (key, value) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                params![key, value],
            )?;
        }
        transaction.commit()?;
        Ok(())
    }

    pub fn upsert_connection(
        &self,
        connection: &NewConnection<'_>,
    ) -> Result<String, HistoryError> {
        let now = now()?;
        let id = self.conn.query_row(
            "INSERT INTO connections
                 (id, display_name, engine, host, port, database_name, username, secret_ref, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?9)
             ON CONFLICT (display_name) DO UPDATE SET
                 engine = excluded.engine,
                 host = excluded.host,
                 port = excluded.port,
                 database_name = excluded.database_name,
                 username = excluded.username,
                 secret_ref = excluded.secret_ref,
                 updated_at = excluded.updated_at
             RETURNING id",
            params![
                new_id(),
                connection.display_name,
                connection.engine,
                connection.host,
                connection.port,
                connection.database_name,
                connection.username,
                connection.secret_ref,
                now,
            ],
            |row| row.get(0),
        )?;
        Ok(id)
    }

    pub fn create_job(&self, connection_id: &str, name: &str) -> Result<String, HistoryError> {
        let id = self.conn.query_row(
            "INSERT INTO backup_jobs (id, connection_id, name, backup_type, created_at)
             VALUES (?1, ?2, ?3, 'full', ?4)
             ON CONFLICT (connection_id, name) DO UPDATE SET name = excluded.name
             RETURNING id",
            params![new_id(), connection_id, name, now()?],
            |row| row.get(0),
        )?;
        Ok(id)
    }

    pub fn start_execution(&self, job_id: &str) -> Result<String, HistoryError> {
        let id = new_id();
        self.conn.execute(
            "INSERT INTO backup_executions (id, job_id, status, started_at) VALUES (?1, ?2, 'running', ?3)",
            params![id, job_id, now()?],
        )?;
        Ok(id)
    }

    pub fn finish_execution(
        &self,
        id: &str,
        status: ExecutionStatus,
        error_message: Option<&str>,
    ) -> Result<(), HistoryError> {
        if status == ExecutionStatus::Running {
            return Err(HistoryError::FinishWithRunning);
        }
        let started_at: Option<String> = self
            .conn
            .query_row(
                "SELECT started_at FROM backup_executions WHERE id = ?1 AND status = 'running'",
                [id],
                |row| row.get(0),
            )
            .optional()?;
        let Some(started_at) = started_at else {
            return Err(HistoryError::ExecutionNotRunning { id: id.to_owned() });
        };

        let finished_at = OffsetDateTime::now_utc();
        let duration_ms = elapsed_ms(&started_at, finished_at)?;
        self.conn.execute(
            "UPDATE backup_executions
             SET status = ?2, finished_at = ?3, duration_ms = ?4, error_message = ?5
             WHERE id = ?1",
            params![
                id,
                status.as_str(),
                format_time(finished_at)?,
                duration_ms,
                error_message
            ],
        )?;
        Ok(())
    }

    pub fn add_artifact(
        &self,
        execution_id: &str,
        artifact: &NewArtifact<'_>,
    ) -> Result<String, HistoryError> {
        let id = new_id();
        let size_bytes = i64::try_from(artifact.size_bytes).unwrap_or(i64::MAX);
        self.conn.execute(
            "INSERT INTO backup_artifacts
                 (id, execution_id, location, format, size_bytes, checksum_sha256, tool_version, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                id,
                execution_id,
                artifact.location,
                artifact.format,
                size_bytes,
                artifact.checksum_sha256,
                artifact.tool_version,
                now()?,
            ],
        )?;
        Ok(id)
    }

    pub fn list_executions(
        &self,
        job_id: &str,
        limit: u32,
    ) -> Result<Vec<ExecutionRecord>, HistoryError> {
        let mut statement = self.conn.prepare(
            "SELECT id, job_id, status, started_at, finished_at, duration_ms, error_message
             FROM backup_executions WHERE job_id = ?1
             ORDER BY started_at DESC, id DESC LIMIT ?2",
        )?;
        let rows = statement.query_map(params![job_id, limit], raw_execution)?;
        rows.map(|row| row?.try_into()).collect()
    }

    pub fn get_artifacts(&self, execution_id: &str) -> Result<Vec<ArtifactRecord>, HistoryError> {
        let mut statement = self.conn.prepare(
            "SELECT id, execution_id, location, format, size_bytes, checksum_sha256, tool_version, created_at
             FROM backup_artifacts WHERE execution_id = ?1 ORDER BY created_at, id",
        )?;
        let rows = statement.query_map([execution_id], raw_artifact)?;
        rows.map(|row| row?.try_into()).collect()
    }

    pub fn find_artifact_by_location(
        &self,
        location: &str,
    ) -> Result<Option<ArtifactRecord>, HistoryError> {
        let raw = self
            .conn
            .query_row(
                "SELECT id, execution_id, location, format, size_bytes, checksum_sha256, tool_version, created_at
                 FROM backup_artifacts WHERE location = ?1 ORDER BY created_at DESC LIMIT 1",
                [location],
                raw_artifact,
            )
            .optional()?;
        raw.map(TryInto::try_into).transpose()
    }

    pub fn start_restore(&self, restore: &NewRestore<'_>) -> Result<String, HistoryError> {
        let id = new_id();
        self.conn.execute(
            "INSERT INTO restore_executions
                 (id, artifact_id, source_location, source_sha256, checksum_verified, engine,
                  target_host, target_port, target_database, mode, status, started_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 'running', ?11)",
            params![
                id,
                restore.artifact_id,
                restore.source_location,
                restore.source_sha256,
                restore.checksum_verified,
                restore.engine,
                restore.target_host,
                restore.target_port,
                restore.target_database,
                restore.mode.as_str(),
                now()?,
            ],
        )?;
        Ok(id)
    }

    pub fn finish_restore(
        &self,
        id: &str,
        status: ExecutionStatus,
        previous_database: Option<&str>,
        error_message: Option<&str>,
    ) -> Result<(), HistoryError> {
        if status == ExecutionStatus::Running {
            return Err(HistoryError::FinishWithRunning);
        }
        let started_at: Option<String> = self
            .conn
            .query_row(
                "SELECT started_at FROM restore_executions WHERE id = ?1 AND status = 'running'",
                [id],
                |row| row.get(0),
            )
            .optional()?;
        let Some(started_at) = started_at else {
            return Err(HistoryError::ExecutionNotRunning { id: id.to_owned() });
        };
        let finished_at = OffsetDateTime::now_utc();
        self.conn.execute(
            "UPDATE restore_executions
             SET status = ?2, finished_at = ?3, duration_ms = ?4, previous_database = ?5,
                 error_message = ?6
             WHERE id = ?1",
            params![
                id,
                status.as_str(),
                format_time(finished_at)?,
                elapsed_ms(&started_at, finished_at)?,
                previous_database,
                error_message
            ],
        )?;
        Ok(())
    }

    pub fn list_restores(&self, limit: u32) -> Result<Vec<RestoreRecord>, HistoryError> {
        let mut statement = self.conn.prepare(
            "SELECT id, artifact_id, source_location, checksum_verified, target_database, mode,
                    previous_database, status, started_at, duration_ms, error_message, engine
             FROM restore_executions ORDER BY started_at DESC, id DESC LIMIT ?1",
        )?;
        let rows = statement.query_map([limit], |row| {
            Ok(RawRestore {
                id: row.get(0)?,
                artifact_id: row.get(1)?,
                source_location: row.get(2)?,
                checksum_verified: row.get(3)?,
                target_database: row.get(4)?,
                mode: row.get(5)?,
                previous_database: row.get(6)?,
                status: row.get(7)?,
                started_at: row.get(8)?,
                duration_ms: row.get(9)?,
                error_message: row.get(10)?,
                engine: row.get(11)?,
            })
        })?;
        rows.map(|row| {
            let raw = row?;
            Ok(RestoreRecord {
                id: raw.id,
                engine: raw.engine,
                artifact_id: raw.artifact_id,
                source_location: raw.source_location,
                checksum_verified: raw.checksum_verified,
                target_database: raw.target_database,
                mode: raw.mode,
                previous_database: raw.previous_database,
                status: raw.status.parse()?,
                started_at: parse_time(&raw.started_at)?,
                duration_ms: raw.duration_ms,
                error_message: raw.error_message,
            })
        })
        .collect()
    }

    pub fn list_backups(
        &self,
        limit: u32,
        database: Option<&str>,
    ) -> Result<Vec<BackupSummary>, HistoryError> {
        let mut statement = self.conn.prepare(
            "SELECT e.id, c.database_name, c.host, c.port, e.status, e.started_at, e.duration_ms,
                    e.error_message, a.location, a.size_bytes, a.checksum_sha256, c.engine
             FROM backup_executions e
             JOIN backup_jobs j ON j.id = e.job_id
             JOIN connections c ON c.id = j.connection_id
             LEFT JOIN backup_artifacts a ON a.execution_id = e.id
             WHERE ?1 IS NULL OR c.database_name = ?1
             ORDER BY e.started_at DESC, e.id DESC LIMIT ?2",
        )?;
        let rows = statement.query_map(params![database, limit], |row| {
            Ok(RawBackupSummary {
                execution_id: row.get(0)?,
                database: row.get(1)?,
                host: row.get(2)?,
                port: row.get(3)?,
                status: row.get(4)?,
                started_at: row.get(5)?,
                duration_ms: row.get(6)?,
                error_message: row.get(7)?,
                location: row.get(8)?,
                size_bytes: row.get(9)?,
                checksum_sha256: row.get(10)?,
                engine: row.get(11)?,
            })
        })?;
        rows.map(|row| {
            let raw = row?;
            Ok(BackupSummary {
                execution_id: raw.execution_id,
                engine: raw.engine,
                database: raw.database,
                host: raw.host,
                port: raw.port,
                status: raw.status.parse()?,
                started_at: parse_time(&raw.started_at)?,
                duration_ms: raw.duration_ms,
                error_message: raw.error_message,
                location: raw.location,
                size_bytes: raw.size_bytes.map(|size| u64::try_from(size).unwrap_or(0)),
                checksum_sha256: raw.checksum_sha256,
            })
        })
        .collect()
    }
}

fn profile_from_row(row: &Row<'_>) -> rusqlite::Result<ConnectionProfile> {
    Ok(ConnectionProfile {
        name: row.get(0)?,
        engine: row.get(1)?,
        host: row.get(2)?,
        port: row.get(3)?,
        database_name: row.get(4)?,
        username: row.get(5)?,
        tls: row.get(6)?,
        auth_database: row.get(7)?,
        password_file: row.get(8)?,
        keyring: row.get(9)?,
    })
}

fn sqlite_profile_from_row(row: &Row<'_>) -> rusqlite::Result<SqliteProfile> {
    Ok(SqliteProfile {
        name: row.get(0)?,
        path: row.get(1)?,
    })
}

struct RawRestore {
    id: String,
    engine: String,
    artifact_id: Option<String>,
    source_location: String,
    checksum_verified: bool,
    target_database: String,
    mode: String,
    previous_database: Option<String>,
    status: String,
    started_at: String,
    duration_ms: Option<i64>,
    error_message: Option<String>,
}

struct RawBackupSummary {
    execution_id: String,
    engine: String,
    database: String,
    host: Option<String>,
    port: Option<u16>,
    status: String,
    started_at: String,
    duration_ms: Option<i64>,
    error_message: Option<String>,
    location: Option<String>,
    size_bytes: Option<i64>,
    checksum_sha256: Option<String>,
}

struct RawExecution {
    id: String,
    job_id: String,
    status: String,
    started_at: String,
    finished_at: Option<String>,
    duration_ms: Option<i64>,
    error_message: Option<String>,
}

fn raw_execution(row: &Row<'_>) -> rusqlite::Result<RawExecution> {
    Ok(RawExecution {
        id: row.get(0)?,
        job_id: row.get(1)?,
        status: row.get(2)?,
        started_at: row.get(3)?,
        finished_at: row.get(4)?,
        duration_ms: row.get(5)?,
        error_message: row.get(6)?,
    })
}

impl TryFrom<RawExecution> for ExecutionRecord {
    type Error = HistoryError;

    fn try_from(raw: RawExecution) -> Result<Self, Self::Error> {
        Ok(Self {
            id: raw.id,
            job_id: raw.job_id,
            status: raw.status.parse()?,
            started_at: parse_time(&raw.started_at)?,
            finished_at: raw.finished_at.as_deref().map(parse_time).transpose()?,
            duration_ms: raw.duration_ms,
            error_message: raw.error_message,
        })
    }
}

struct RawArtifact {
    id: String,
    execution_id: String,
    location: String,
    format: String,
    size_bytes: i64,
    checksum_sha256: Option<String>,
    tool_version: Option<String>,
    created_at: String,
}

fn raw_artifact(row: &Row<'_>) -> rusqlite::Result<RawArtifact> {
    Ok(RawArtifact {
        id: row.get(0)?,
        execution_id: row.get(1)?,
        location: row.get(2)?,
        format: row.get(3)?,
        size_bytes: row.get(4)?,
        checksum_sha256: row.get(5)?,
        tool_version: row.get(6)?,
        created_at: row.get(7)?,
    })
}

impl TryFrom<RawArtifact> for ArtifactRecord {
    type Error = HistoryError;

    fn try_from(raw: RawArtifact) -> Result<Self, Self::Error> {
        Ok(Self {
            id: raw.id,
            execution_id: raw.execution_id,
            location: raw.location,
            format: raw.format,
            size_bytes: u64::try_from(raw.size_bytes).unwrap_or(0),
            checksum_sha256: raw.checksum_sha256,
            tool_version: raw.tool_version,
            created_at: parse_time(&raw.created_at)?,
        })
    }
}

fn elapsed_ms(started_at: &str, finished_at: OffsetDateTime) -> Result<i64, HistoryError> {
    let elapsed = finished_at - parse_time(started_at)?;
    Ok(i64::try_from(elapsed.whole_milliseconds().max(0)).unwrap_or(i64::MAX))
}

fn new_id() -> String {
    Uuid::now_v7().to_string()
}

fn now() -> Result<String, HistoryError> {
    format_time(OffsetDateTime::now_utc())
}

fn format_time(value: OffsetDateTime) -> Result<String, HistoryError> {
    value.format(&Rfc3339).map_err(|_| HistoryError::Timestamp)
}

fn parse_time(value: &str) -> Result<OffsetDateTime, HistoryError> {
    OffsetDateTime::parse(value, &Rfc3339).map_err(|_| HistoryError::Timestamp)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn temp_history() -> (TempDir, PathBuf, History) {
        let dir = TempDir::new().expect("diretório temporário");
        let path = dir.path().join("dados").join(DATABASE_FILE);
        let history = History::open(&path).expect("abrir histórico");
        (dir, path, history)
    }

    fn sample_connection() -> NewConnection<'static> {
        NewConnection {
            display_name: "dev-local",
            engine: "postgres",
            host: Some("localhost"),
            port: Some(5432),
            database_name: "my_database",
            username: Some("postgres"),
            secret_ref: Some("env:DBU_PG_PASSWORD"),
        }
    }

    #[test]
    fn reopening_is_idempotent() {
        let (_dir, path, history) = temp_history();
        let connection_id = history
            .upsert_connection(&sample_connection())
            .expect("conexão");
        drop(history);

        let reopened = History::open(&path).expect("reabrir");
        let again = reopened
            .upsert_connection(&sample_connection())
            .expect("conexão");

        assert_eq!(
            reopened.schema_version().expect("versão"),
            MIGRATIONS.len() as i64
        );
        assert_eq!(connection_id, again);
    }

    #[test]
    fn records_and_queries_a_full_execution() {
        let (_dir, _path, history) = temp_history();
        let connection_id = history
            .upsert_connection(&sample_connection())
            .expect("conexão");
        let job_id = history.create_job(&connection_id, "diario").expect("job");
        let execution_id = history.start_execution(&job_id).expect("início");
        let checksum = "a".repeat(64);
        let artifact = NewArtifact {
            location: "/backups/my_database.dump",
            format: "pg_dump-custom",
            size_bytes: 2048,
            checksum_sha256: Some(&checksum),
            tool_version: Some("pg_dump 17.11"),
        };
        history
            .add_artifact(&execution_id, &artifact)
            .expect("artefato");
        history
            .finish_execution(&execution_id, ExecutionStatus::Succeeded, None)
            .expect("fim");

        let executions = history.list_executions(&job_id, 10).expect("execuções");
        let artifacts = history.get_artifacts(&execution_id).expect("artefatos");

        assert_eq!(executions.len(), 1);
        let execution = &executions[0];
        assert_eq!(execution.status, ExecutionStatus::Succeeded);
        assert!(
            execution
                .finished_at
                .is_some_and(|end| end >= execution.started_at)
        );
        assert!(execution.duration_ms.is_some_and(|ms| ms >= 0));
        assert_eq!(artifacts.len(), 1);
        assert_eq!(artifacts[0].size_bytes, 2048);
        assert_eq!(
            artifacts[0].checksum_sha256.as_deref(),
            Some(checksum.as_str())
        );
    }

    #[test]
    fn failed_execution_keeps_sanitized_error() {
        let (_dir, _path, history) = temp_history();
        let connection_id = history
            .upsert_connection(&sample_connection())
            .expect("conexão");
        let job_id = history.create_job(&connection_id, "diario").expect("job");
        let execution_id = history.start_execution(&job_id).expect("início");

        history
            .finish_execution(
                &execution_id,
                ExecutionStatus::Failed,
                Some("pg_dump saiu com código 1"),
            )
            .expect("fim");
        let error = history
            .finish_execution(&execution_id, ExecutionStatus::Succeeded, None)
            .expect_err("não pode finalizar duas vezes");

        let execution = &history.list_executions(&job_id, 1).expect("execuções")[0];
        assert_eq!(execution.status, ExecutionStatus::Failed);
        assert_eq!(
            execution.error_message.as_deref(),
            Some("pg_dump saiu com código 1")
        );
        assert!(matches!(error, HistoryError::ExecutionNotRunning { .. }));
    }

    #[test]
    fn upgrading_from_first_schema_keeps_backups_and_adds_restores() {
        let dir = TempDir::new().expect("diretório temporário");
        let path = dir.path().join(DATABASE_FILE);
        let first = History::open_with(&path, &Migrations::from_slice(&MIGRATIONS[..1]))
            .expect("schema 0001");
        let connection_id = first
            .upsert_connection(&sample_connection())
            .expect("conexão");
        assert_eq!(first.schema_version().expect("versão"), 1);
        drop(first);

        let upgraded = History::open(&path).expect("schema atual");
        let again = upgraded
            .upsert_connection(&sample_connection())
            .expect("conexão");

        assert_eq!(
            upgraded.schema_version().expect("versão"),
            MIGRATIONS.len() as i64
        );
        assert_eq!(again, connection_id);
        assert!(upgraded.list_restores(10).expect("restores").is_empty());
    }

    #[test]
    fn upgrading_keeps_postgres_restores_and_accepts_file_targets() {
        let dir = TempDir::new().expect("diretório temporário");
        let path = dir.path().join(DATABASE_FILE);
        let before = History::open_with(&path, &Migrations::from_slice(&MIGRATIONS[..3]))
            .expect("schema 0003");
        before
            .conn
            .execute(
                "INSERT INTO restore_executions
                     (id, source_location, target_host, target_port, target_database, mode,
                      status, started_at, checksum_verified)
                 VALUES ('r1', '/backups/db.dump', 'localhost', 5432, 'db', 'create',
                         'succeeded', '2026-10-21T12:00:00Z', 0)",
                [],
            )
            .expect("restore antigo");
        drop(before);

        let upgraded = History::open(&path).expect("schema atual");
        let engine: String = upgraded
            .conn
            .query_row(
                "SELECT engine FROM restore_executions WHERE id = 'r1'",
                [],
                |row| row.get(0),
            )
            .expect("restore preservado");
        let sqlite_restore = upgraded
            .start_restore(&NewRestore {
                artifact_id: None,
                source_location: "/backups/app.sqlite3",
                source_sha256: None,
                checksum_verified: true,
                engine: "sqlite",
                target_host: None,
                target_port: None,
                target_database: "/dados/app_copia.db",
                mode: RestoreMode::Create,
            })
            .expect("restore SQLite sem host");
        let half_target = upgraded.start_restore(&NewRestore {
            artifact_id: None,
            source_location: "/backups/db.dump",
            source_sha256: None,
            checksum_verified: true,
            engine: "postgres",
            target_host: Some("localhost"),
            target_port: None,
            target_database: "db",
            mode: RestoreMode::Create,
        });

        let restores = upgraded.list_restores(10).expect("restores");
        assert_eq!(engine, "postgres");
        assert_eq!(restores.len(), 2);
        assert!(
            restores
                .iter()
                .any(|r| r.id == "r1" && !r.checksum_verified)
        );
        assert!(restores.iter().any(|r| r.id == sqlite_restore));
        assert!(half_target.is_err(), "host sem porta deveria ser recusado");
    }

    #[test]
    fn lists_backups_with_artifacts_and_filters_by_database() {
        let (_dir, _path, history) = temp_history();
        let connection_id = history
            .upsert_connection(&sample_connection())
            .expect("conexão");
        let job_id = history.create_job(&connection_id, "diario").expect("job");
        let failed = history.start_execution(&job_id).expect("início");
        history
            .finish_execution(&failed, ExecutionStatus::Failed, Some("pg_dump falhou"))
            .expect("fim");
        let succeeded = history.start_execution(&job_id).expect("início");
        let checksum = "c".repeat(64);
        history
            .add_artifact(
                &succeeded,
                &NewArtifact {
                    location: "/backups/db.dump",
                    format: "pg_dump-custom",
                    size_bytes: 42,
                    checksum_sha256: Some(&checksum),
                    tool_version: None,
                },
            )
            .expect("artefato");
        history
            .finish_execution(&succeeded, ExecutionStatus::Succeeded, None)
            .expect("fim");

        let all = history.list_backups(10, None).expect("lista");
        let other = history.list_backups(10, Some("outro")).expect("lista");
        let limited = history.list_backups(1, Some("my_database")).expect("lista");

        assert_eq!(all.len(), 2);
        let ok = all
            .iter()
            .find(|backup| backup.execution_id == succeeded)
            .expect("backup concluído");
        assert_eq!(ok.status, ExecutionStatus::Succeeded);
        assert_eq!(ok.database, "my_database");
        assert_eq!(ok.location.as_deref(), Some("/backups/db.dump"));
        assert_eq!(ok.size_bytes, Some(42));
        assert_eq!(ok.checksum_sha256.as_deref(), Some(checksum.as_str()));
        let ko = all
            .iter()
            .find(|backup| backup.execution_id == failed)
            .expect("backup com falha");
        assert_eq!(ko.location, None);
        assert_eq!(ko.error_message.as_deref(), Some("pg_dump falhou"));
        assert!(other.is_empty());
        assert_eq!(limited.len(), 1);
    }

    #[test]
    fn records_restore_linked_to_artifact() {
        let (_dir, _path, history) = temp_history();
        let connection_id = history
            .upsert_connection(&sample_connection())
            .expect("conexão");
        let job_id = history.create_job(&connection_id, "diario").expect("job");
        let execution_id = history.start_execution(&job_id).expect("início");
        let checksum = "b".repeat(64);
        let artifact_id = history
            .add_artifact(
                &execution_id,
                &NewArtifact {
                    location: "/backups/db.dump",
                    format: "pg_dump-custom",
                    size_bytes: 10,
                    checksum_sha256: Some(&checksum),
                    tool_version: None,
                },
            )
            .expect("artefato");

        let found = history
            .find_artifact_by_location("/backups/db.dump")
            .expect("busca")
            .expect("artefato encontrado");
        let restore_id = history
            .start_restore(&NewRestore {
                artifact_id: Some(&found.id),
                source_location: &found.location,
                source_sha256: found.checksum_sha256.as_deref(),
                checksum_verified: true,
                engine: "postgres",
                target_host: Some("localhost"),
                target_port: Some(5432),
                target_database: "db",
                mode: RestoreMode::Overwrite,
            })
            .expect("início do restore");
        history
            .finish_restore(
                &restore_id,
                ExecutionStatus::Succeeded,
                Some("db__previous_20261020T190000Z"),
                None,
            )
            .expect("fim do restore");

        let restores = history.list_restores(10).expect("restores");
        assert_eq!(found.id, artifact_id);
        assert_eq!(restores.len(), 1);
        assert_eq!(restores[0].status, ExecutionStatus::Succeeded);
        assert_eq!(restores[0].mode, "overwrite");
        assert!(restores[0].checksum_verified);
        assert_eq!(
            restores[0].previous_database.as_deref(),
            Some("db__previous_20261020T190000Z")
        );
        assert!(restores[0].duration_ms.is_some());
        assert!(
            history
                .find_artifact_by_location("/outro.dump")
                .expect("busca")
                .is_none()
        );
    }

    #[test]
    fn migrating_existing_database_keeps_data() {
        let (_dir, path, history) = temp_history();
        let connection_id = history
            .upsert_connection(&sample_connection())
            .expect("conexão");
        drop(history);

        let mut evolved = MIGRATIONS.to_vec();
        evolved.push(M::up("ALTER TABLE connections ADD COLUMN notes TEXT;"));
        let upgraded = History::open_with(&path, &Migrations::new(evolved)).expect("migrar");

        let (name, notes): (String, Option<String>) = upgraded
            .conn
            .query_row(
                "SELECT display_name, notes FROM connections WHERE id = ?1",
                [&connection_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("conexão preservada");
        assert_eq!(
            upgraded.schema_version().expect("versão"),
            MIGRATIONS.len() as i64 + 1
        );
        assert_eq!(name, "dev-local");
        assert_eq!(notes, None);
    }

    #[test]
    fn mariadb_migration_keeps_every_row_and_its_links() {
        let dir = TempDir::new().expect("diretório temporário");
        let path = dir.path().join(DATABASE_FILE);
        let before = History::open_with(&path, &Migrations::from_slice(&MIGRATIONS[..5]))
            .expect("histórico v5");
        let connection_id = before
            .upsert_connection(&sample_connection())
            .expect("conexão");
        let job_id = before.create_job(&connection_id, "dev-full").expect("job");
        let execution_id = before.start_execution(&job_id).expect("execução");
        let artifact_id = before
            .add_artifact(
                &execution_id,
                &NewArtifact {
                    location: "/backups/app.dump",
                    format: "pg_dump-custom",
                    size_bytes: 10,
                    checksum_sha256: None,
                    tool_version: None,
                },
            )
            .expect("artefato");
        before
            .start_restore(&NewRestore {
                artifact_id: Some(&artifact_id),
                source_location: "/backups/app.dump",
                source_sha256: None,
                checksum_verified: true,
                engine: "postgres",
                target_host: Some("localhost"),
                target_port: Some(5432),
                target_database: "copia",
                mode: RestoreMode::Create,
            })
            .expect("restore");
        let profile = ConnectionProfile {
            name: "prod".to_owned(),
            engine: "mysql".to_owned(),
            host: "localhost".to_owned(),
            port: 3306,
            database_name: "app".to_owned(),
            username: "backup".to_owned(),
            tls: "auto".to_owned(),
            auth_database: None,
            password_file: None,
            keyring: false,
        };
        before
            .conn
            .execute(
                "INSERT INTO profiles
                 (name, engine, host, port, database_name, username, tls, auth_database, password_file)
                 VALUES ('prod', 'mysql', 'localhost', 3306, 'app', 'backup', 'auto', NULL, NULL)",
                [],
            )
            .expect("perfil");
        drop(before);

        let after = History::open(&path).expect("migrar para v6");
        let count = |table: &str| -> i64 {
            after
                .conn
                .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
                    row.get(0)
                })
                .expect("contagem")
        };
        for table in [
            "connections",
            "backup_jobs",
            "backup_executions",
            "backup_artifacts",
            "restore_executions",
            "profiles",
        ] {
            assert_eq!(count(table), 1, "{table}");
        }
        let restored_artifact: Option<String> = after
            .conn
            .query_row("SELECT artifact_id FROM restore_executions", [], |row| {
                row.get(0)
            })
            .expect("restore");
        assert_eq!(restored_artifact.as_deref(), Some(artifact_id.as_str()));
        assert_eq!(after.get_profile("prod").expect("perfil"), Some(profile));

        after
            .upsert_connection(&NewConnection {
                display_name: "maria",
                engine: "mariadb",
                ..sample_connection()
            })
            .expect("conexão MariaDB");
        after
            .add_profile(&ConnectionProfile {
                name: "maria".to_owned(),
                engine: "mariadb".to_owned(),
                host: "localhost".to_owned(),
                port: 3306,
                database_name: "app".to_owned(),
                username: "backup".to_owned(),
                tls: "auto".to_owned(),
                auth_database: None,
                password_file: None,
                keyring: false,
            })
            .expect("perfil MariaDB");

        after
            .conn
            .execute("DELETE FROM connections", [])
            .expect("apagar conexões");
        assert_eq!(count("backup_jobs"), 0, "a FK em cascata continua ativa");
    }

    fn server_profile(name: &str) -> ConnectionProfile {
        ConnectionProfile {
            name: name.to_owned(),
            engine: "postgres".to_owned(),
            host: "localhost".to_owned(),
            port: 5432,
            database_name: "app".to_owned(),
            username: "backup".to_owned(),
            tls: "auto".to_owned(),
            auth_database: None,
            password_file: None,
            keyring: true,
        }
    }

    #[test]
    fn sqlite_and_server_profiles_never_share_a_name() {
        let (_dir, _path, history) = temp_history();
        let file = SqliteProfile {
            name: "local".to_owned(),
            path: "/data/app.sqlite3".to_owned(),
        };
        history.add_sqlite_profile(&file).unwrap();
        assert!(matches!(
            history.add_profile(&server_profile("local")),
            Err(HistoryError::ProfileExists(_))
        ));
        assert!(history.get_profile("local").unwrap().is_none());

        history.add_profile(&server_profile("prod")).unwrap();
        let clash = SqliteProfile {
            name: "prod".to_owned(),
            path: "/data/other.sqlite3".to_owned(),
        };
        assert!(matches!(
            history.add_sqlite_profile(&clash),
            Err(HistoryError::ProfileExists(_))
        ));
        assert_eq!(history.list_sqlite_profiles().unwrap(), [file]);
        assert!(history.remove_sqlite_profile("local").unwrap());
        assert!(!history.remove_sqlite_profile("local").unwrap());
    }

    #[test]
    fn validation_is_kept_per_profile_and_removed_with_it() {
        let (_dir, _path, history) = temp_history();
        history.add_profile(&server_profile("prod")).unwrap();
        history.add_profile(&server_profile("staging")).unwrap();
        history.mark_profile_validated("prod").unwrap();
        history.mark_profile_validated("prod").unwrap();
        assert_eq!(history.validated_profiles().unwrap(), ["prod"]);
        assert!(matches!(
            history.mark_profile_validated("missing"),
            Err(HistoryError::Sqlite(_))
        ));

        assert!(history.remove_profile("prod").unwrap());
        assert!(history.validated_profiles().unwrap().is_empty());
    }

    #[test]
    fn profile_names_follow_the_cli_rules() {
        assert!(is_valid_profile_name("prod-db_1.local"));
        assert!(!is_valid_profile_name(""));
        assert!(!is_valid_profile_name("-prod"));
        assert!(!is_valid_profile_name("prod db"));
        assert!(!is_valid_profile_name(
            &"a".repeat(MAX_PROFILE_NAME_BYTES + 1)
        ));
    }

    #[test]
    fn schema_has_no_password_columns() {
        let (_dir, _path, history) = temp_history();
        let mut statement = history
            .conn
            .prepare(
                "SELECT m.name, p.name FROM sqlite_schema m
                 JOIN pragma_table_info(m.name) p
                 WHERE m.type = 'table'",
            )
            .expect("consulta do schema");
        let columns: Vec<(String, String)> = statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .expect("colunas")
            .collect::<Result<_, _>>()
            .expect("colunas");

        assert!(!columns.is_empty());
        for (table, column) in columns {
            let lowered = column.to_lowercase();
            assert!(
                (!lowered.contains("password")
                    || (table == "profiles" && column == "password_file"))
                    && !lowered.contains("token"),
                "{table}.{column}"
            );
        }
    }

    #[test]
    fn profiles_upgrade_without_changing_history_and_duplicate_names_never_replace_data() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join(DATABASE_FILE);
        let old = History::open_with(&path, &Migrations::from_slice(&MIGRATIONS[..4])).unwrap();
        let connection_id = old.upsert_connection(&sample_connection()).unwrap();
        let job = old.create_job(&connection_id, "daily").unwrap();
        let execution = old.start_execution(&job).unwrap();
        old.finish_execution(&execution, ExecutionStatus::Succeeded, None)
            .unwrap();
        drop(old);
        let history = History::open(&path).unwrap();
        let profile = ConnectionProfile {
            name: "prod".to_owned(),
            engine: "postgres".to_owned(),
            host: "localhost".to_owned(),
            port: 5432,
            database_name: "app".to_owned(),
            username: "backup".to_owned(),
            tls: "auto".to_owned(),
            auth_database: None,
            password_file: Some("/secrets/pg.pass".to_owned()),
            keyring: false,
        };
        history.add_profile(&profile).unwrap();
        let duplicate = ConnectionProfile {
            host: "other.example.org".to_owned(),
            ..profile.clone()
        };
        assert!(matches!(
            history.add_profile(&duplicate),
            Err(HistoryError::ProfileExists(_))
        ));
        assert_eq!(history.get_profile("prod").unwrap(), Some(profile.clone()));
        assert_eq!(history.list_profiles().unwrap(), vec![profile]);
        assert!(history.remove_profile("prod").unwrap());
        assert!(!history.remove_profile("prod").unwrap());
        assert!(history.get_profile("prod").unwrap().is_none());
        assert_eq!(history.list_executions(&job, 10).unwrap()[0].id, execution);
        drop(history);
        let reopened = History::open(&path).unwrap();
        assert!(reopened.list_profiles().unwrap().is_empty());
        assert_eq!(reopened.list_backups(10, None).unwrap().len(), 1);
    }

    #[test]
    fn settings_are_saved_together_and_unknown_keys_change_nothing() {
        let (_dir, path, history) = temp_history();
        assert!(history.settings().unwrap().is_empty());
        history
            .save_settings(&[("runner", "docker"), ("backup_directory", "/srv/backups")])
            .unwrap();
        history.save_settings(&[("runner", "native")]).unwrap();

        let invalid = history.save_settings(&[("backup_directory", "/tmp"), ("token", "x")]);
        assert!(matches!(invalid, Err(HistoryError::Sqlite(_))));
        drop(history);

        let reopened = History::open(&path).unwrap();
        assert_eq!(
            reopened.settings().unwrap(),
            [
                ("backup_directory".to_owned(), "/srv/backups".to_owned()),
                ("runner".to_owned(), "native".to_owned()),
            ]
        );
    }

    #[test]
    fn keyring_profiles_store_only_the_flag_and_never_mix_with_a_password_file() {
        let (_dir, _path, history) = temp_history();
        let profile = ConnectionProfile {
            name: "prod".to_owned(),
            engine: "postgres".to_owned(),
            host: "db.example.org".to_owned(),
            port: 5432,
            database_name: "app".to_owned(),
            username: "backup".to_owned(),
            tls: "verify-full".to_owned(),
            auth_database: None,
            password_file: None,
            keyring: true,
        };
        history.add_profile(&profile).unwrap();
        assert_eq!(history.get_profile("prod").unwrap(), Some(profile.clone()));

        let both = ConnectionProfile {
            name: "both".to_owned(),
            password_file: Some("/secrets/pg.pass".to_owned()),
            ..profile
        };
        assert!(matches!(
            history.add_profile(&both),
            Err(HistoryError::Sqlite(_))
        ));
        assert!(history.get_profile("both").unwrap().is_none());
    }

    #[test]
    fn artifact_requires_existing_execution() {
        let (_dir, _path, history) = temp_history();
        let artifact = NewArtifact {
            location: "/tmp/x.dump",
            format: "pg_dump-custom",
            size_bytes: 1,
            checksum_sha256: None,
            tool_version: None,
        };

        let result = history.add_artifact("execucao-inexistente", &artifact);

        assert!(matches!(result, Err(HistoryError::Sqlite(_))));
    }
}
