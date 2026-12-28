use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use database_backup_adapters::postgres::RunnerChoice;
use database_backup_core::{CredentialStore, DatabaseEngine};
use database_backup_history::{History, HistoryError, JobKind, MISSED, Schedule};
use jiff::Timestamp;
use jiff::tz::TimeZone;
use time::OffsetDateTime;
use tokio::task::JoinSet;

use crate::desktop::BridgeError;
use crate::desktop::backups::{self, BackupRequest, Overrides};
use crate::{Cancellation, ErrorCode, OperationError, remotes};

pub const DEFAULT_WINDOW_MINUTES: u16 = 60;
pub const MAX_WINDOW_MINUTES: u16 = 1440;
pub const EVERY_DAY: u8 = 0b111_1111;

const MINUTES_PER_DAY: u16 = 1440;
const RECHECK_INTERVAL: Duration = Duration::from_secs(20);
const MAX_PATH_BYTES: usize = 4096;

#[derive(Debug, Clone)]
pub struct NewSchedule {
    pub name: String,
    pub connection: String,
    pub minute_of_day: u16,
    pub weekdays: u8,
    pub timezone: Option<String>,
    pub window_minutes: u16,
    pub runner: RunnerChoice,
    pub output_dir: Option<String>,
    pub compress: bool,
    pub recipients: Vec<String>,
    pub recipients_file: Option<String>,
    pub remote: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScheduleRun {
    pub schedule: String,
    pub connection: String,
    pub error_code: Option<&'static str>,
}

pub fn create(
    history: &History,
    new: NewSchedule,
    now: OffsetDateTime,
) -> Result<Schedule, OperationError> {
    if !database_backup_history::is_valid_profile_name(&new.name) {
        return Err(invalid(
            "o nome do agendamento deve ter até 64 caracteres, começar com letra ou número e conter apenas letras ASCII, números, -, _ ou .",
        ));
    }
    if new.minute_of_day >= MINUTES_PER_DAY {
        return Err(invalid("o horário deve estar entre 00:00 e 23:59"));
    }
    if new.weekdays == 0 || new.weekdays > EVERY_DAY {
        return Err(invalid("escolha ao menos um dia da semana"));
    }
    if !(1..=MAX_WINDOW_MINUTES).contains(&new.window_minutes) {
        return Err(invalid("a janela deve ter de 1 a 1440 minutos"));
    }
    if let Some(directory) = &new.output_dir
        && (!Path::new(directory).is_absolute() || directory.len() > MAX_PATH_BYTES)
    {
        return Err(invalid("a pasta de destino deve ser um caminho absoluto"));
    }
    if let Some(remote) = &new.remote {
        remotes::find(history, remote)?;
    }
    let engine = unattended_engine(history, &new.connection)?;
    let request = BackupRequest {
        connection: new.connection,
        compress: new.compress,
        recipients: new.recipients,
        recipients_file: new.recipients_file,
    };
    backups::encoding(engine, &request).map_err(|_| {
        invalid("destinatário age inválido; confira as chaves e o arquivo de destinatários")
    })?;
    let timezone = timezone_name(new.timezone)?;
    let schedule = Schedule {
        next_run_at: next_run(&timezone, new.weekdays, new.minute_of_day, now)?,
        name: new.name,
        connection: request.connection,
        minute_of_day: new.minute_of_day,
        weekdays: new.weekdays,
        timezone,
        window_minutes: new.window_minutes,
        runner: runner_name(new.runner).to_owned(),
        output_dir: new.output_dir,
        compress: request.compress,
        recipients: request.recipients,
        recipients_file: request.recipients_file,
        enabled: true,
        last_run_at: None,
        remote: new.remote,
    };
    history
        .add_schedule(&schedule)
        .map_err(|error| match error {
            HistoryError::ScheduleExists(_) => invalid(&error.to_string()),
            _ => OperationError::internal(&error),
        })?;
    Ok(schedule)
}

pub fn set_enabled(
    history: &History,
    name: &str,
    enabled: bool,
    now: OffsetDateTime,
) -> Result<Schedule, OperationError> {
    let schedule = find(history, name)?;
    let next = next_run(
        &schedule.timezone,
        schedule.weekdays,
        schedule.minute_of_day,
        now,
    )?;
    history
        .set_schedule_enabled(name, enabled, next)
        .map_err(|error| OperationError::internal(&error))?;
    find(history, name)
}

pub fn remove(history: &History, name: &str) -> Result<(), OperationError> {
    let removed = history
        .remove_schedule(name)
        .map_err(|error| OperationError::internal(&error))?;
    if removed { Ok(()) } else { Err(missing(name)) }
}

pub async fn run_due<K>(
    history_path: PathBuf,
    keychain: K,
    cancellation: Cancellation,
) -> Result<Vec<ScheduleRun>, OperationError>
where
    K: CredentialStore + Clone + Send + 'static,
{
    let mut running = JoinSet::new();
    let mut runs = Vec::new();
    loop {
        if !cancellation.is_canceled() {
            let path = history_path.clone();
            let due = tokio::task::spawn_blocking(move || claim_due(&path, now()))
                .await
                .map_err(|error| OperationError::internal(&error))??;
            for claim in due {
                match claim {
                    Claim::Missed(run) => runs.push(run),
                    Claim::Run(schedule) => {
                        running.spawn(run_one(
                            history_path.clone(),
                            keychain.clone(),
                            *schedule,
                            cancellation.clone(),
                        ));
                    }
                }
            }
        }
        if running.is_empty() {
            return Ok(runs);
        }
        tokio::select! {
            Some(finished) = running.join_next() => {
                runs.push(finished.map_err(|error| OperationError::internal(&error))?);
            }
            () = tokio::time::sleep(RECHECK_INTERVAL) => {}
        }
    }
}

enum Claim {
    Run(Box<Schedule>),
    Missed(ScheduleRun),
}

fn claim_due(history_path: &Path, now: OffsetDateTime) -> Result<Vec<Claim>, OperationError> {
    let internal = |error: HistoryError| OperationError::internal(&error);
    let history = History::open(history_path).map_err(internal)?;
    let mut claims = Vec::new();
    for schedule in history.list_schedules().map_err(internal)? {
        if !schedule.enabled || schedule.next_run_at > now {
            continue;
        }
        let next = next_run(
            &schedule.timezone,
            schedule.weekdays,
            schedule.minute_of_day,
            now,
        )?;
        let window = time::Duration::minutes(i64::from(schedule.window_minutes));
        let on_time = now - schedule.next_run_at <= window;
        if !history
            .claim_schedule(&schedule, on_time.then_some(now), next)
            .map_err(internal)?
        {
            continue;
        }
        if on_time {
            claims.push(Claim::Run(Box::new(schedule)));
        } else {
            history.record_missed_run(&schedule).map_err(internal)?;
            claims.push(Claim::Missed(ScheduleRun {
                schedule: schedule.name,
                connection: schedule.connection,
                error_code: Some(MISSED),
            }));
        }
    }
    Ok(claims)
}

async fn run_one<K>(
    history_path: PathBuf,
    keychain: K,
    schedule: Schedule,
    cancellation: Cancellation,
) -> ScheduleRun
where
    K: CredentialStore + Send + 'static,
{
    let name = schedule.name.clone();
    let connection = schedule.connection.clone();
    let result = backup(history_path, keychain, schedule, cancellation).await;
    ScheduleRun {
        schedule: name,
        connection,
        error_code: result.err().map(|error| error.code()),
    }
}

async fn backup<K>(
    history_path: PathBuf,
    keychain: K,
    schedule: Schedule,
    cancellation: Cancellation,
) -> Result<(), BridgeError>
where
    K: CredentialStore + Send + 'static,
{
    let job = backups::enqueue(
        history_path,
        JobKind::Backup,
        schedule.connection.clone(),
        Some(schedule.name),
        cancellation,
    )
    .await?;
    let request = BackupRequest {
        connection: schedule.connection,
        compress: schedule.compress,
        recipients: schedule.recipients,
        recipients_file: schedule.recipients_file,
    };
    let overrides = Overrides {
        output_dir: schedule.output_dir.map(PathBuf::from),
        runner: Some(parse_runner(&schedule.runner)),
        remote: schedule.remote,
    };
    backups::start_with(job, keychain, request, overrides, Arc::new(|_| {})).await?;
    Ok(())
}

fn next_run(
    timezone: &str,
    weekdays: u8,
    minute_of_day: u16,
    after: OffsetDateTime,
) -> Result<OffsetDateTime, OperationError> {
    let timezone = find_timezone(timezone)?;
    let start = Timestamp::from_second(after.unix_timestamp()).map_err(|error| date(&error))?;
    let mut day = start.to_zoned(timezone.clone()).date();
    let hour = i8::try_from(minute_of_day / 60).map_err(|error| date(&error))?;
    let minute = i8::try_from(minute_of_day % 60).map_err(|error| date(&error))?;
    for _ in 0..=7 {
        if weekdays & (1 << day.weekday().to_monday_zero_offset()) != 0 {
            let candidate = day
                .at(hour, minute, 0, 0)
                .to_zoned(timezone.clone())
                .map_err(|error| date(&error))?
                .timestamp();
            if candidate > start {
                return OffsetDateTime::from_unix_timestamp(candidate.as_second())
                    .map_err(|error| date(&error));
            }
        }
        day = day.tomorrow().map_err(|error| date(&error))?;
    }
    Err(invalid("o agendamento não tem uma próxima execução"))
}

fn timezone_name(requested: Option<String>) -> Result<String, OperationError> {
    if let Some(name) = requested {
        find_timezone(&name)?;
        return Ok(name);
    }
    TimeZone::system()
        .iana_name()
        .map(str::to_owned)
        .ok_or_else(|| {
            invalid(
                "não foi possível descobrir o fuso do sistema; informe um, como America/Sao_Paulo",
            )
        })
}

fn find_timezone(name: &str) -> Result<TimeZone, OperationError> {
    TimeZone::get(name).map_err(|_| {
        invalid(&format!(
            "fuso horário desconhecido: {}",
            name.escape_debug()
        ))
    })
}

pub(crate) fn unattended_engine(
    history: &History,
    name: &str,
) -> Result<DatabaseEngine, OperationError> {
    let internal = |error: HistoryError| OperationError::internal(&error);
    if history
        .get_sqlite_profile(name)
        .map_err(internal)?
        .is_some()
    {
        return Ok(DatabaseEngine::Sqlite);
    }
    let profile = history
        .get_profile(name)
        .map_err(internal)?
        .ok_or_else(|| invalid(&format!("conexão {} não encontrada", name.escape_debug())))?;
    if !profile.keyring && profile.password_file.is_none() {
        return Err(invalid(
            "a conexão não tem senha salva, e um agendamento não pode perguntar; recrie o perfil com --password-file ou --save-password",
        ));
    }
    match profile.engine.as_str() {
        "postgres" => Ok(DatabaseEngine::Postgres),
        "mysql" => Ok(DatabaseEngine::Mysql),
        "mariadb" => Ok(DatabaseEngine::Mariadb),
        "mongodb" => Ok(DatabaseEngine::Mongodb),
        _ => Err(invalid("a conexão tem um SGBD inválido")),
    }
}

fn find(history: &History, name: &str) -> Result<Schedule, OperationError> {
    history
        .get_schedule(name)
        .map_err(|error| OperationError::internal(&error))?
        .ok_or_else(|| missing(name))
}

const fn runner_name(runner: RunnerChoice) -> &'static str {
    match runner {
        RunnerChoice::Auto => "auto",
        RunnerChoice::Native => "native",
        RunnerChoice::Docker => "docker",
    }
}

fn parse_runner(value: &str) -> RunnerChoice {
    match value {
        "native" => RunnerChoice::Native,
        "docker" => RunnerChoice::Docker,
        _ => RunnerChoice::Auto,
    }
}

fn now() -> OffsetDateTime {
    OffsetDateTime::now_utc()
}

fn invalid(message: &str) -> OperationError {
    OperationError::new(ErrorCode::InvalidInput, message)
}

fn missing(name: &str) -> OperationError {
    invalid(&format!(
        "agendamento {} não encontrado",
        name.escape_debug()
    ))
}

fn date(error: &dyn std::error::Error) -> OperationError {
    OperationError::internal(error)
}

#[cfg(test)]
mod tests {
    use database_backup_history::{ConnectionProfile, DATABASE_FILE, JobStatus, SqliteProfile};
    use tempfile::TempDir;
    use time::macros::datetime;

    use super::*;
    use crate::keychain::Keychain;

    const SAO_PAULO: &str = "America/Sao_Paulo";
    const NEW_YORK: &str = "America/New_York";

    struct Scenario {
        dir: TempDir,
        path: PathBuf,
    }

    impl Scenario {
        fn new() -> Self {
            let dir = TempDir::new().unwrap();
            let path = dir.path().join(DATABASE_FILE);
            let source = dir.path().join("app.db");
            rusqlite::Connection::open(&source)
                .unwrap()
                .execute_batch("CREATE TABLE notes (id INTEGER PRIMARY KEY);")
                .unwrap();
            History::open(&path)
                .unwrap()
                .add_sqlite_profile(&SqliteProfile {
                    name: "local".to_owned(),
                    path: source.to_str().unwrap().to_owned(),
                })
                .unwrap();
            Self { dir, path }
        }

        fn history(&self) -> History {
            History::open(&self.path).unwrap()
        }

        fn new_schedule(&self, connection: &str) -> NewSchedule {
            NewSchedule {
                name: "noite".to_owned(),
                connection: connection.to_owned(),
                minute_of_day: 150,
                weekdays: EVERY_DAY,
                timezone: Some(SAO_PAULO.to_owned()),
                window_minutes: 60,
                runner: RunnerChoice::Auto,
                output_dir: Some(self.dir.path().join("out").to_str().unwrap().to_owned()),
                compress: false,
                recipients: Vec::new(),
                recipients_file: None,
                remote: None,
            }
        }
    }

    #[test]
    fn the_next_run_respects_timezone_weekday_and_daylight_saving() {
        let monday = 0b000_0001;
        assert_eq!(
            next_run(SAO_PAULO, EVERY_DAY, 150, datetime!(2026-12-01 05:29 UTC)).unwrap(),
            datetime!(2026-12-01 05:30 UTC)
        );
        assert_eq!(
            next_run(SAO_PAULO, EVERY_DAY, 150, datetime!(2026-12-01 05:30 UTC)).unwrap(),
            datetime!(2026-12-02 05:30 UTC)
        );
        assert_eq!(
            next_run(SAO_PAULO, monday, 150, datetime!(2026-12-07 05:30 UTC)).unwrap(),
            datetime!(2026-12-14 05:30 UTC)
        );
        assert_eq!(
            next_run(NEW_YORK, EVERY_DAY, 150, datetime!(2026-03-08 06:00 UTC)).unwrap(),
            datetime!(2026-03-08 07:30 UTC)
        );
        assert!(next_run("Marte/Base", EVERY_DAY, 0, datetime!(2026-12-01 0:00 UTC)).is_err());
    }

    #[test]
    fn a_late_run_inside_the_window_starts_and_outside_is_recorded_as_missed() {
        let scenario = Scenario::new();
        let history = scenario.history();
        create(
            &history,
            scenario.new_schedule("local"),
            datetime!(2026-12-01 0:00 UTC),
        )
        .unwrap();

        assert!(
            claim_due(&scenario.path, datetime!(2026-12-01 05:29 UTC))
                .unwrap()
                .is_empty()
        );
        let late = claim_due(&scenario.path, datetime!(2026-12-01 06:30 UTC)).unwrap();
        assert!(matches!(late.as_slice(), [Claim::Run(_)]));
        assert!(
            claim_due(&scenario.path, datetime!(2026-12-01 06:30 UTC))
                .unwrap()
                .is_empty()
        );

        let missed = claim_due(&scenario.path, datetime!(2026-12-02 07:00 UTC)).unwrap();
        assert!(matches!(missed.as_slice(), [Claim::Missed(run)] if run.schedule == "noite"));
        let job = history.last_scheduled_job("noite").unwrap().unwrap();
        assert_eq!(job.status, JobStatus::Failed);
        assert_eq!(job.error_code.as_deref(), Some(MISSED));
        assert_eq!(
            find(&history, "noite").unwrap().next_run_at,
            datetime!(2026-12-03 05:30 UTC)
        );
    }

    #[test]
    fn a_connection_that_would_ask_for_the_password_is_refused() {
        let scenario = Scenario::new();
        let history = scenario.history();
        history
            .add_profile(&ConnectionProfile {
                name: "prod".to_owned(),
                engine: "postgres".to_owned(),
                host: "localhost".to_owned(),
                port: 5432,
                database_name: "app".to_owned(),
                username: "backup".to_owned(),
                tls: "auto".to_owned(),
                auth_database: None,
                password_file: None,
                keyring: false,
            })
            .unwrap();

        for connection in ["prod", "nenhuma"] {
            let error = create(&history, scenario.new_schedule(connection), now()).unwrap_err();
            assert_eq!(error.code(), ErrorCode::InvalidInput);
        }
        assert!(history.list_schedules().unwrap().is_empty());
    }

    #[tokio::test]
    async fn due_schedules_run_through_the_queue_and_paused_ones_do_not() {
        let scenario = Scenario::new();
        let history = scenario.history();
        let past = now() - time::Duration::days(1);
        for (name, connection) in [("a", "local"), ("b", "local"), ("pausado", "local")] {
            let mut new = scenario.new_schedule(connection);
            new.name = name.to_owned();
            let mut schedule = create(&history, new, past).unwrap();
            history.remove_schedule(name).unwrap();
            schedule.next_run_at = now() - time::Duration::minutes(1);
            schedule.enabled = name != "pausado";
            history.add_schedule(&schedule).unwrap();
        }
        history.remove_sqlite_profile("local").unwrap();

        let mut runs = run_due(
            scenario.path.clone(),
            Keychain::system(),
            Cancellation::new(),
        )
        .await
        .unwrap();

        runs.sort_by(|left, right| left.schedule.cmp(&right.schedule));
        let failed = |name: &str| ScheduleRun {
            schedule: name.to_owned(),
            connection: "local".to_owned(),
            error_code: Some("invalid_input"),
        };
        assert_eq!(runs, [failed("a"), failed("b")]);
        let jobs = history.scheduled_jobs(None, 10).unwrap();
        assert_eq!(jobs.len(), 2);
        assert!(jobs.iter().all(|job| job.status == JobStatus::Failed));
    }
}
