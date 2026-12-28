use std::fmt::Write as _;
use std::io::{BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Args, Subcommand};
use database_backup_core::{Password, read_env, read_password_file};
use database_backup_history::{History, Remote};
use database_backup_operations::keychain::Keychain;
use database_backup_operations::{OperationError, default_output_dir, remotes};
use database_backup_storage::{RemoteBackup, RemoteStore, Retention};
use serde::Serialize;
use time::format_description::well_known::Rfc3339;

use crate::backup::human_size;
use crate::output::{fail, success};
use crate::{describe, exit, fail_with, interrupt};

const SECRET_ENV: &str = "DBU_S3_SECRET_ACCESS_KEY";

#[derive(Debug, Subcommand)]
pub enum RemoteCommand {
    #[command(
        about = "Salva um armazenamento S3 compatível, sem gravar a chave secreta em texto.",
        after_help = "Exemplos:
  dbu remote add nuvem --bucket meus-backups --region us-east-1 --access-key AKIA... --secret-file ~/.config/dbu/s3.pass
  dbu remote add r2 --bucket backups --region auto --endpoint https://<conta>.r2.cloudflarestorage.com --access-key ... --save-secret

--save-secret pede a chave secreta (ou lê DBU_S3_SECRET_ACCESS_KEY) e a guarda no keychain do sistema."
    )]
    Add(Box<AddArgs>),
    #[command(about = "Lista os armazenamentos salvos.")]
    List,
    #[command(about = "Remove um armazenamento salvo, sem apagar nada do bucket.")]
    Remove(RemoveArgs),
    #[command(about = "Testa o acesso ao bucket.")]
    Test(NameArgs),
    #[command(
        about = "Envia um backup local, em partes, e confere tamanho e checksum.",
        after_help = "Exemplos:\n  dbu remote upload nuvem app-20261021T120000Z.dump"
    )]
    Upload(UploadArgs),
    #[command(about = "Lista os backups que estão no armazenamento.")]
    Backups(NameArgs),
    #[command(
        about = "Baixa um backup e confere o SHA-256 antes de publicar o arquivo.",
        after_help = "Exemplos:\n  dbu remote download nuvem app-20261021T120000Z.dump -o /srv/restaurar"
    )]
    Download(DownloadArgs),
    #[command(
        about = "Mostra os backups antigos do armazenamento; só apaga com --apply.",
        after_help = "Exemplos:
  dbu remote prune nuvem --keep-last 7                         (só mostra)
  dbu remote prune nuvem --keep-last 7 --older-than 30 --apply

Mantém sempre os --keep-last mais recentes de cada banco. Só considera backups com manifesto, direto no
prefixo configurado; qualquer outro objeto do bucket é ignorado."
    )]
    Prune(PruneArgs),
}

#[derive(Debug, Args)]
pub struct AddArgs {
    #[arg(value_name = "NOME")]
    name: String,
    #[arg(long)]
    bucket: String,
    #[arg(long, value_name = "REGIÃO", help = "Região do bucket (auto no R2)")]
    region: String,
    #[arg(long, default_value = remotes::DEFAULT_PREFIX, help = "Pasta dentro do bucket")]
    prefix: String,
    #[arg(
        long,
        value_name = "URL",
        help = "Endpoint de um serviço compatível (padrão: AWS)"
    )]
    endpoint: Option<String>,
    #[arg(
        long,
        value_name = "ID",
        help = "Access key ID (não é a chave secreta)"
    )]
    access_key: String,
    #[arg(
        long,
        value_name = "ARQUIVO",
        conflicts_with = "save_secret",
        required_unless_present = "save_secret",
        help = "Arquivo com a chave secreta (permissão 600 ou 400)"
    )]
    secret_file: Option<PathBuf>,
    #[arg(long, help = "Pede a chave secreta e a guarda no keychain do sistema")]
    save_secret: bool,
    #[arg(long, help = "Salva sem testar o acesso ao bucket")]
    no_test: bool,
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
pub struct UploadArgs {
    #[arg(value_name = "NOME")]
    name: String,
    #[arg(value_name = "ARQUIVO")]
    file: PathBuf,
}

#[derive(Debug, Args)]
pub struct DownloadArgs {
    #[arg(value_name = "NOME")]
    name: String,
    #[arg(value_name = "BACKUP")]
    backup: String,
    #[arg(
        short,
        long,
        value_name = "PASTA",
        help = "Pasta de destino (padrão: backups/ na pasta de dados)"
    )]
    output_dir: Option<PathBuf>,
}

#[derive(Debug, Args)]
pub struct PruneArgs {
    #[arg(value_name = "NOME")]
    name: String,
    #[arg(
        long,
        value_name = "N",
        value_parser = clap::value_parser!(u32).range(1..),
        help = "Quantos backups recentes manter por banco"
    )]
    keep_last: u32,
    #[arg(
        long,
        value_name = "DIAS",
        help = "Só apaga os que passaram desta idade"
    )]
    older_than: Option<u32>,
    #[arg(long, help = "Apaga de verdade; sem isto, só mostra")]
    apply: bool,
    #[arg(
        short,
        long,
        requires = "apply",
        help = "Confirma a remoção sem perguntar"
    )]
    yes: bool,
}

#[derive(Serialize)]
struct RemoteRow {
    name: String,
    bucket: String,
    region: String,
    prefix: String,
    endpoint: Option<String>,
    access_key_id: String,
}

#[derive(Serialize)]
struct Remotes {
    remotes: Vec<RemoteRow>,
}

#[derive(Serialize)]
struct Name<'a> {
    name: &'a str,
}

#[derive(Serialize)]
struct BackupRow {
    file: String,
    engine: String,
    database: String,
    host: Option<String>,
    created_at: String,
    size_bytes: u64,
    sha256: String,
}

#[derive(Serialize)]
struct Backups {
    ignored_objects: usize,
    backups: Vec<BackupRow>,
}

#[derive(Serialize)]
struct Downloaded {
    file: String,
}

#[derive(Serialize)]
struct Prune {
    applied: bool,
    kept: usize,
    ignored_objects: usize,
    selected: Vec<BackupRow>,
}

pub async fn run(command: RemoteCommand) -> ExitCode {
    let result = match command {
        RemoteCommand::Add(args) => add(*args).await,
        RemoteCommand::List => list(),
        RemoteCommand::Remove(args) => remove(&args),
        RemoteCommand::Test(args) => test(&args).await,
        RemoteCommand::Upload(args) => upload(&args).await,
        RemoteCommand::Backups(args) => backups(&args).await,
        RemoteCommand::Download(args) => download(&args).await,
        RemoteCommand::Prune(args) => prune(&args).await,
    };
    result.unwrap_or_else(|code| code)
}

async fn add(args: AddArgs) -> Result<ExitCode, ExitCode> {
    let credential_file = args.secret_file.as_deref().map(absolute).transpose()?;
    let remote = Remote {
        name: args.name,
        bucket: args.bucket,
        region: args.region,
        prefix: args.prefix,
        endpoint: args.endpoint,
        access_key_id: args.access_key,
        credential_file,
        keyring: args.save_secret,
    };
    remotes::check_new(&history()?, &remote).map_err(operation)?;
    let secret = match &remote.credential_file {
        Some(file) => read_password_file(Path::new(file))
            .map_err(|error| fail(exit::INVALID_INPUT, &describe(&error)))?,
        None => ask_secret(&remote.name)?,
    };
    if !args.no_test {
        let store = remotes::connect(&remote, &secret).map_err(operation)?;
        remotes::check(&store).await.map_err(operation)?;
    }
    remotes::save(&history()?, &Keychain::system(), &remote, &secret).map_err(operation)?;
    Ok(success(
        &Name { name: &remote.name },
        &format!("Armazenamento {} salvo.", remote.name),
    ))
}

fn ask_secret(name: &str) -> Result<Password, ExitCode> {
    if let Some(secret) = read_env(SECRET_ENV) {
        return Ok(secret);
    }
    if !std::io::stdin().is_terminal() {
        return Err(fail(
            exit::INVALID_INPUT,
            &format!("defina {SECRET_ENV} ou execute em um terminal interativo"),
        ));
    }
    rpassword::prompt_password(format!("Chave secreta para {name}: "))
        .ok()
        .filter(|value| !value.is_empty())
        .map(Password::new)
        .ok_or_else(|| fail(exit::INVALID_INPUT, "a chave secreta não foi informada"))
}

fn list() -> Result<ExitCode, ExitCode> {
    let remotes: Vec<RemoteRow> = history()?
        .list_remotes()
        .map_err(|error| fail(exit::FAILURE, &describe(&error)))?
        .into_iter()
        .map(|remote| RemoteRow {
            name: remote.name,
            bucket: remote.bucket,
            region: remote.region,
            prefix: remote.prefix,
            endpoint: remote.endpoint,
            access_key_id: remote.access_key_id,
        })
        .collect();
    let mut text = String::new();
    if remotes.is_empty() {
        text.push_str("Nenhum armazenamento salvo.");
    }
    for remote in &remotes {
        let _ = writeln!(
            text,
            "{:<20}  {}/{}  {}  {}",
            remote.name,
            remote.bucket,
            remote.prefix,
            remote.region,
            remote.endpoint.as_deref().unwrap_or("AWS")
        );
    }
    Ok(success(&Remotes { remotes }, text.trim_end()))
}

fn remove(args: &RemoveArgs) -> Result<ExitCode, ExitCode> {
    if !args.yes {
        confirm(
            &args.name,
            "remover o armazenamento",
            "a remoção do armazenamento",
        )?;
    }
    remotes::remove(&history()?, &Keychain::system(), &args.name).map_err(operation)?;
    Ok(success(
        &Name { name: &args.name },
        &format!(
            "Armazenamento {} removido. Os backups continuam no bucket.",
            args.name
        ),
    ))
}

async fn test(args: &NameArgs) -> Result<ExitCode, ExitCode> {
    remotes::check(&open(&args.name)?)
        .await
        .map_err(operation)?;
    Ok(success(
        &Name { name: &args.name },
        &format!("Acesso OK ao armazenamento {}.", args.name),
    ))
}

async fn upload(args: &UploadArgs) -> Result<ExitCode, ExitCode> {
    let store = open(&args.name)?;
    let sent = remotes::upload(&store, &args.file, &interrupt())
        .await
        .map_err(operation)?;
    let text = format!(
        "Backup enviado: {} ({}, sha256 {}…)",
        sent.name,
        human_size(sent.size_bytes),
        sent.sha256.get(..12).unwrap_or(&sent.sha256)
    );
    Ok(success(&BackupRow::from(sent), &text))
}

async fn backups(args: &NameArgs) -> Result<ExitCode, ExitCode> {
    let listing = remotes::list(&open(&args.name)?).await.map_err(operation)?;
    let backups: Vec<BackupRow> = listing.backups.into_iter().map(BackupRow::from).collect();
    let mut text = lines(&backups);
    if backups.is_empty() {
        text.push_str("Nenhum backup no armazenamento.");
    }
    Ok(success(
        &Backups {
            ignored_objects: listing.ignored,
            backups,
        },
        text.trim_end(),
    ))
}

async fn download(args: &DownloadArgs) -> Result<ExitCode, ExitCode> {
    let store = open(&args.name)?;
    let directory = match &args.output_dir {
        Some(directory) => directory.clone(),
        None => History::default_path()
            .map(|path| default_output_dir(&path))
            .map_err(|error| fail(exit::FAILURE, &describe(&error)))?,
    };
    let path = remotes::download(&store, &args.backup, &directory, &interrupt())
        .await
        .map_err(operation)?;
    Ok(success(
        &Downloaded {
            file: path.display().to_string(),
        },
        &format!("Backup baixado e conferido: {}", path.display()),
    ))
}

async fn prune(args: &PruneArgs) -> Result<ExitCode, ExitCode> {
    let store = open(&args.name)?;
    let retention = Retention {
        keep_last: usize::try_from(args.keep_last).unwrap_or(usize::MAX),
        older_than_days: args.older_than,
    };
    let mut result = remotes::plan_prune(&store, retention)
        .await
        .map_err(operation)?;
    if args.apply && !result.selected.is_empty() {
        if !args.yes {
            let selected: Vec<BackupRow> = result
                .selected
                .iter()
                .cloned()
                .map(BackupRow::from)
                .collect();
            eprint!("{}", lines(&selected));
            confirm(
                &args.name,
                &format!("apagar {} backup(s) do armazenamento", selected.len()),
                "a remoção dos backups",
            )?;
        }
        remotes::apply_prune(&store, &mut result)
            .await
            .map_err(operation)?;
    }
    let selected: Vec<BackupRow> = result.selected.into_iter().map(BackupRow::from).collect();
    let mut text = lines(&selected);
    let _ = write!(
        text,
        "{}: {} | mantidos: {} | objetos ignorados: {}",
        if result.applied {
            "Apagados"
        } else {
            "Seriam apagados"
        },
        selected.len(),
        result.kept,
        result.ignored
    );
    Ok(success(
        &Prune {
            applied: result.applied,
            kept: result.kept,
            ignored_objects: result.ignored,
            selected,
        },
        &text,
    ))
}

fn lines(backups: &[BackupRow]) -> String {
    let mut text = String::new();
    for backup in backups {
        let _ = writeln!(
            text,
            "{}  {:<20}  {:>9}  {}",
            backup.created_at,
            backup.database.escape_debug().to_string(),
            human_size(backup.size_bytes),
            backup.file.escape_debug()
        );
    }
    text
}

fn confirm(name: &str, action: &str, subject: &str) -> Result<(), ExitCode> {
    if !std::io::stdin().is_terminal() {
        return Err(fail(
            exit::CONFIRMATION_REQUIRED,
            &format!("{subject} exige confirmação; use -y"),
        ));
    }
    eprint!("Para {action} {name}, repita o nome: ");
    let mut answer = String::new();
    if std::io::stderr().flush().is_err()
        || std::io::stdin().lock().read_line(&mut answer).is_err()
        || answer.trim_end_matches(['\r', '\n']) != name
    {
        return Err(fail(exit::CONFIRMATION_REQUIRED, "remoção não confirmada"));
    }
    Ok(())
}

fn open(name: &str) -> Result<RemoteStore, ExitCode> {
    remotes::open(&history()?, &Keychain::system(), name).map_err(operation)
}

fn absolute(path: &Path) -> Result<String, ExitCode> {
    std::path::absolute(path)
        .ok()
        .and_then(|path| path.to_str().map(str::to_owned))
        .ok_or_else(|| {
            fail(
                exit::INVALID_INPUT,
                "o caminho do arquivo da chave secreta é inválido",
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

impl From<RemoteBackup> for BackupRow {
    fn from(backup: RemoteBackup) -> Self {
        Self {
            file: backup.name,
            engine: backup.engine,
            database: backup.database,
            host: backup.host,
            created_at: backup.created_at.format(&Rfc3339).unwrap_or_default(),
            size_bytes: backup.size_bytes,
            sha256: backup.sha256,
        }
    }
}
