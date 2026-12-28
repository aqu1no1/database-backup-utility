use std::fmt::Write as _;
use std::io::{BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Args, Subcommand, ValueEnum};
use database_backup_history::{History, JobRecord, Schedule};
use database_backup_operations::keychain::Keychain;
use database_backup_operations::schedules::{self, EVERY_DAY, NewSchedule};
use database_backup_operations::{OperationError, notifications, scheduler};
use serde::Serialize;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
use tracing::{error, info, warn};

use crate::output::{fail, success};
use crate::{RunnerArg, describe, exit, fail_with, interrupt};

#[derive(Debug, Subcommand)]
pub enum ScheduleCommand {
    #[command(
        about = "Cria um agendamento diário ou semanal para uma conexão salva.",
        after_help = "Exemplos:
  dbu schedule add noite prod --at 02:30
  dbu schedule add semanal prod --at 03:00 --days mon,thu --timezone America/Sao_Paulo --compress
  dbu schedule add local app --at 12:00 --window 180 -o /srv/backups

A conexão precisa ter a senha em arquivo ou no keychain (dbu connection add), porque ninguém responde a um prompt.
Rode dbu schedule install uma vez para o sistema executar os agendamentos com o app fechado."
    )]
    Add(Box<AddArgs>),
    #[command(about = "Lista os agendamentos, a próxima execução e o último resultado.")]
    List,
    #[command(about = "Pausa um agendamento, sem apagar.")]
    Pause(NameArgs),
    #[command(about = "Reativa um agendamento pausado, a partir do próximo horário.")]
    Resume(NameArgs),
    #[command(about = "Remove um agendamento, sem apagar backups nem histórico.")]
    Remove(RemoveArgs),
    #[command(about = "Lista as execuções agendadas, com o código do erro das que falharam.")]
    Runs(RunsArgs),
    #[command(
        about = "Executa os agendamentos vencidos e sai (chamado pelo agendador do sistema a cada minuto)."
    )]
    Run,
    #[command(
        about = "Instala o timer do systemd do usuário que chama dbu schedule run (Linux).",
        after_help = "Para rodar também sem sessão aberta: loginctl enable-linger.
Cron, launchd e Agendador de Tarefas: ver docs/agendamento.md."
    )]
    Install,
    #[command(about = "Remove o timer do systemd, sem apagar os agendamentos.")]
    Uninstall,
}

#[derive(Debug, Args)]
pub struct AddArgs {
    #[arg(value_name = "NOME")]
    name: String,
    #[arg(value_name = "PERFIL", help = "Conexão salva")]
    connection: String,
    #[arg(long, value_name = "HH:MM", value_parser = parse_time, help = "Horário no fuso do agendamento")]
    at: u16,
    #[arg(
        long,
        value_enum,
        value_delimiter = ',',
        help = "Dias da semana (padrão: todos)"
    )]
    days: Vec<Day>,
    #[arg(
        long,
        value_name = "FUSO",
        help = "Fuso IANA, como America/Sao_Paulo (padrão: o do sistema)"
    )]
    timezone: Option<String>,
    #[arg(
        long,
        value_name = "MINUTOS",
        default_value_t = schedules::DEFAULT_WINDOW_MINUTES,
        value_parser = clap::value_parser!(u16).range(1..=1440),
        help = "Atraso máximo para ainda começar; depois disso a execução é registrada como perdida"
    )]
    window: u16,
    #[arg(short, long, value_name = "PASTA", help = "Pasta dos backups")]
    output_dir: Option<PathBuf>,
    #[arg(
        long,
        value_enum,
        default_value = "auto",
        help = "Onde rodar as ferramentas do banco"
    )]
    runner: RunnerArg,
    #[arg(long, help = "Comprime com zstd")]
    compress: bool,
    #[arg(long, value_name = "CHAVE", help = "Chave pública age (pode repetir)")]
    recipient: Vec<String>,
    #[arg(long, value_name = "ARQUIVO", help = "Arquivo com chaves públicas age")]
    recipients_file: Option<PathBuf>,
    #[arg(
        long,
        value_name = "ARMAZENAMENTO",
        help = "Envia cada backup a um armazenamento salvo (dbu remote add)"
    )]
    remote: Option<String>,
}

#[derive(Debug, Args)]
pub struct NameArgs {
    #[arg(value_name = "NOME")]
    name: String,
}

#[derive(Debug, Args)]
pub struct RemoveArgs {
    #[arg(value_name = "NOME")]
    name: String,
    #[arg(short, long, help = "Confirma sem perguntar")]
    yes: bool,
}

#[derive(Debug, Args)]
pub struct RunsArgs {
    #[arg(value_name = "NOME", help = "Mostra só as execuções deste agendamento")]
    name: Option<String>,
    #[arg(long, default_value_t = 20, value_parser = clap::value_parser!(u32).range(1..=1000), help = "Quantidade máxima de registros")]
    limit: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Day {
    Mon,
    Tue,
    Wed,
    Thu,
    Fri,
    Sat,
    Sun,
}

const DAYS: [(Day, &str); 7] = [
    (Day::Mon, "mon"),
    (Day::Tue, "tue"),
    (Day::Wed, "wed"),
    (Day::Thu, "thu"),
    (Day::Fri, "fri"),
    (Day::Sat, "sat"),
    (Day::Sun, "sun"),
];

#[derive(Serialize)]
struct ScheduleRow {
    name: String,
    connection: String,
    at: String,
    days: Vec<&'static str>,
    timezone: String,
    window_minutes: u16,
    output_dir: Option<String>,
    compress: bool,
    encrypted: bool,
    remote: Option<String>,
    enabled: bool,
    next_run_at: Option<String>,
    last_run_at: Option<String>,
    last_status: Option<&'static str>,
    last_error: Option<String>,
}

#[derive(Serialize)]
struct RunRow {
    job_id: String,
    schedule: String,
    connection: String,
    status: &'static str,
    queued_at: String,
    finished_at: Option<String>,
    error_code: Option<String>,
}

#[derive(Serialize)]
struct Schedules {
    installed: bool,
    schedules: Vec<ScheduleRow>,
}

#[derive(Serialize)]
struct Runs {
    runs: Vec<RunRow>,
}

#[derive(Serialize)]
struct Finished {
    executed: usize,
    failed: usize,
}

#[derive(Serialize)]
struct Name<'a> {
    name: &'a str,
}

#[derive(Serialize)]
struct Installed {
    installed: bool,
}

pub async fn run(command: ScheduleCommand) -> ExitCode {
    let result = match command {
        ScheduleCommand::Add(args) => add(*args),
        ScheduleCommand::List => list(),
        ScheduleCommand::Pause(args) => set_enabled(&args.name, false),
        ScheduleCommand::Resume(args) => set_enabled(&args.name, true),
        ScheduleCommand::Remove(args) => remove(&args),
        ScheduleCommand::Runs(args) => runs(&args),
        ScheduleCommand::Run => run_due().await,
        ScheduleCommand::Install => install(),
        ScheduleCommand::Uninstall => uninstall(),
    };
    result.unwrap_or_else(|code| code)
}

fn add(args: AddArgs) -> Result<ExitCode, ExitCode> {
    let weekdays = if args.days.is_empty() {
        EVERY_DAY
    } else {
        weekday_mask(&args.days)
    };
    let new = NewSchedule {
        name: args.name,
        connection: args.connection,
        minute_of_day: args.at,
        weekdays,
        timezone: args.timezone,
        window_minutes: args.window,
        runner: args.runner.into(),
        output_dir: args.output_dir.as_deref().map(absolute).transpose()?,
        compress: args.compress,
        recipients: args.recipient,
        recipients_file: args.recipients_file.as_deref().map(absolute).transpose()?,
        remote: args.remote,
    };
    let history = history()?;
    let schedule =
        schedules::create(&history, new, OffsetDateTime::now_utc()).map_err(operation)?;
    let mut text = format!(
        "Agendamento {} criado. Próxima execução: {}.",
        schedule.name,
        timestamp(schedule.next_run_at)
    );
    if !scheduler::is_installed() {
        text.push_str(
            "\nO timer do systemd não está instalado: rode dbu schedule install ou configure outro agendador (docs/agendamento.md).",
        );
    }
    let row = row(&history, schedule)?;
    Ok(success(&row, &text))
}

fn list() -> Result<ExitCode, ExitCode> {
    let history = history()?;
    let schedules = history
        .list_schedules()
        .map_err(|error| fail(exit::FAILURE, &describe(&error)))?
        .into_iter()
        .map(|schedule| row(&history, schedule))
        .collect::<Result<Vec<_>, _>>()?;
    let mut text = String::new();
    if schedules.is_empty() {
        text.push_str("Nenhum agendamento.");
    }
    for item in &schedules {
        let state = item.next_run_at.as_deref().unwrap_or("pausado");
        let last = match (item.last_status, item.last_error.as_deref()) {
            (Some(status), Some(code)) => format!("{status} ({code})"),
            (Some(status), None) => status.to_owned(),
            (None, _) => "nunca executado".to_owned(),
        };
        let _ = writeln!(
            text,
            "{:<20}  {:<16}  {} {} {}  próxima: {state}  última: {last}",
            item.name,
            item.connection,
            item.at,
            item.days.join(","),
            item.timezone,
        );
    }
    Ok(success(
        &Schedules {
            installed: scheduler::is_installed(),
            schedules,
        },
        text.trim_end(),
    ))
}

fn set_enabled(name: &str, enabled: bool) -> Result<ExitCode, ExitCode> {
    let history = history()?;
    let schedule = schedules::set_enabled(&history, name, enabled, OffsetDateTime::now_utc())
        .map_err(operation)?;
    let text = if enabled {
        format!(
            "Agendamento {name} ativo. Próxima execução: {}.",
            timestamp(schedule.next_run_at)
        )
    } else {
        format!("Agendamento {name} pausado.")
    };
    let row = row(&history, schedule)?;
    Ok(success(&row, &text))
}

fn remove(args: &RemoveArgs) -> Result<ExitCode, ExitCode> {
    if !args.yes {
        confirm(&args.name)?;
    }
    schedules::remove(&history()?, &args.name).map_err(operation)?;
    Ok(success(
        &Name { name: &args.name },
        &format!("Agendamento {} removido.", args.name),
    ))
}

fn confirm(name: &str) -> Result<(), ExitCode> {
    if !std::io::stdin().is_terminal() {
        return Err(fail(
            exit::CONFIRMATION_REQUIRED,
            "a remoção do agendamento exige confirmação; use -y",
        ));
    }
    eprint!("Para remover o agendamento {name}, repita o nome: ");
    let mut answer = String::new();
    if std::io::stderr().flush().is_err()
        || std::io::stdin().lock().read_line(&mut answer).is_err()
        || answer.trim_end_matches(['\r', '\n']) != name
    {
        return Err(fail(exit::CONFIRMATION_REQUIRED, "remoção não confirmada"));
    }
    Ok(())
}

fn runs(args: &RunsArgs) -> Result<ExitCode, ExitCode> {
    let runs: Vec<RunRow> = history()?
        .scheduled_jobs(args.name.as_deref(), args.limit)
        .map_err(|error| fail(exit::FAILURE, &describe(&error)))?
        .into_iter()
        .map(RunRow::from)
        .collect();
    let mut text = String::new();
    if runs.is_empty() {
        text.push_str("Nenhuma execução agendada.");
    }
    for run in &runs {
        let _ = writeln!(
            text,
            "{}  {:<9}  {:<20}  {:<16}  {}",
            run.queued_at,
            run.status,
            run.schedule,
            run.connection,
            run.error_code.as_deref().unwrap_or_default()
        );
    }
    Ok(success(&Runs { runs }, text.trim_end()))
}

async fn run_due() -> Result<ExitCode, ExitCode> {
    let path = History::default_path().map_err(|error| fail(exit::FAILURE, &describe(&error)))?;
    let runs = schedules::run_due(path.clone(), Keychain::system(), interrupt())
        .await
        .map_err(operation)?;
    if let Err(error) = notifications::notify_failures(path, Keychain::system(), &runs).await {
        warn!(
            operation = "notify.slack",
            status = "failed",
            error_code = error.code().as_str(),
            "aviso de falha não enviado"
        );
    }
    let mut failed = 0;
    for run in &runs {
        match run.error_code {
            None => info!(
                operation = "schedule.run",
                schedule = %run.schedule,
                status = "succeeded",
                "agendamento executado"
            ),
            Some(code) => {
                failed += 1;
                error!(
                    operation = "schedule.run",
                    schedule = %run.schedule,
                    status = "failed",
                    error_code = code,
                    "agendamento falhou"
                );
            }
        }
    }
    if failed > 0 {
        return Err(fail(
            exit::FAILURE,
            &format!("{failed} execução(ões) agendada(s) falharam; veja dbu schedule runs"),
        ));
    }
    let text = if runs.is_empty() {
        String::new()
    } else {
        format!("{} execução(ões) concluída(s).", runs.len())
    };
    Ok(success(
        &Finished {
            executed: runs.len(),
            failed,
        },
        &text,
    ))
}

fn install() -> Result<ExitCode, ExitCode> {
    let executable = std::env::current_exe().map_err(|error| {
        fail(
            exit::FAILURE,
            &format!("executável não encontrado: {error}"),
        )
    })?;
    let timer = scheduler::install(&executable).map_err(operation)?;
    Ok(success(
        &Installed { installed: true },
        &format!(
            "Timer instalado em {}. Para rodar sem sessão aberta: loginctl enable-linger.",
            timer.display()
        ),
    ))
}

fn uninstall() -> Result<ExitCode, ExitCode> {
    let removed = scheduler::uninstall().map_err(operation)?;
    let text = if removed {
        "Timer removido. Os agendamentos continuam salvos, mas não rodam sozinhos."
    } else {
        "O timer não estava instalado."
    };
    Ok(success(&Installed { installed: false }, text))
}

fn row(history: &History, schedule: Schedule) -> Result<ScheduleRow, ExitCode> {
    let last = history
        .last_scheduled_job(&schedule.name)
        .map_err(|error| fail(exit::FAILURE, &describe(&error)))?;
    Ok(ScheduleRow {
        name: schedule.name,
        connection: schedule.connection,
        at: format!(
            "{:02}:{:02}",
            schedule.minute_of_day / 60,
            schedule.minute_of_day % 60
        ),
        days: day_names(schedule.weekdays),
        timezone: schedule.timezone,
        window_minutes: schedule.window_minutes,
        output_dir: schedule.output_dir,
        compress: schedule.compress,
        encrypted: !schedule.recipients.is_empty() || schedule.recipients_file.is_some(),
        remote: schedule.remote,
        enabled: schedule.enabled,
        next_run_at: schedule.enabled.then(|| timestamp(schedule.next_run_at)),
        last_run_at: schedule.last_run_at.map(timestamp),
        last_status: last.as_ref().map(|job| job.status.as_str()),
        last_error: last.and_then(|job| job.error_code),
    })
}

impl From<JobRecord> for RunRow {
    fn from(job: JobRecord) -> Self {
        Self {
            job_id: job.id,
            schedule: job.schedule.unwrap_or_default(),
            connection: job.connection,
            status: job.status.as_str(),
            queued_at: timestamp(job.queued_at),
            finished_at: job.finished_at.map(timestamp),
            error_code: job.error_code,
        }
    }
}

fn weekday_mask(days: &[Day]) -> u8 {
    DAYS.iter()
        .enumerate()
        .filter(|(_, (day, _))| days.contains(day))
        .fold(0, |mask, (index, _)| mask | (1 << index))
}

fn day_names(mask: u8) -> Vec<&'static str> {
    DAYS.iter()
        .enumerate()
        .filter(|(index, _)| mask & (1 << index) != 0)
        .map(|(_, (_, name))| *name)
        .collect()
}

fn parse_time(value: &str) -> Result<u16, String> {
    let invalid = || "use HH:MM, de 00:00 a 23:59".to_owned();
    let (hour, minute) = value.split_once(':').ok_or_else(invalid)?;
    let part = |text: &str, limit: u16| {
        (text.len() == 2 && text.bytes().all(|byte| byte.is_ascii_digit()))
            .then(|| text.parse::<u16>().ok())
            .flatten()
            .filter(|number| *number < limit)
            .ok_or_else(invalid)
    };
    Ok(part(hour, 24)? * 60 + part(minute, 60)?)
}

fn absolute(path: &Path) -> Result<String, ExitCode> {
    std::path::absolute(path)
        .ok()
        .and_then(|path| path.to_str().map(str::to_owned))
        .ok_or_else(|| {
            fail(
                exit::INVALID_INPUT,
                &format!("caminho inválido: {}", path.display()),
            )
        })
}

fn history() -> Result<History, ExitCode> {
    History::default_path()
        .and_then(|path| History::open(&path))
        .map_err(|error| fail(exit::FAILURE, &describe(&error)))
}

fn operation(error: OperationError) -> ExitCode {
    fail_with(&error)
}

fn timestamp(value: OffsetDateTime) -> String {
    value.format(&Rfc3339).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_and_days_are_parsed_strictly() {
        assert_eq!(parse_time("02:30"), Ok(150));
        assert_eq!(parse_time("23:59"), Ok(1439));
        for invalid in ["2:30", "24:00", "12:60", "12", "+1:00", "12:00:00"] {
            assert!(parse_time(invalid).is_err(), "{invalid}");
        }
        assert_eq!(weekday_mask(&[Day::Sun, Day::Mon, Day::Mon]), 0b100_0001);
        assert_eq!(day_names(0b100_0001), ["mon", "sun"]);
    }
}
