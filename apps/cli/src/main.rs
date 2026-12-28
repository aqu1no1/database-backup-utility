mod backup;
mod credentials;
mod engines;
mod guided;
mod keys;
mod listing;
mod mongo;
mod mysql;
mod notify;
mod output;
mod profiles;
mod remote;
mod restore;
mod schedule;
mod sealing;
mod sqlite;
mod verify;

use std::fmt;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use clap::{Args, Parser, Subcommand, ValueEnum};
use database_backup_adapters::mysql::Flavor;
use database_backup_adapters::postgres::{
    ConnectionError, RunnerChoice, Timeouts, test_connection,
};
use database_backup_core::{
    DatabaseEngine, Operation, Password, PostgresConnectionConfig, SecretProvider, SecretSource,
    TlsMode,
};
use database_backup_operations::{Cancellation, ErrorCode, OperationError, describe};
use serde::Serialize;
use tracing::info;

use output::{LogLevel, fail, success};

macro_rules! password_note {
    () => {
        "A senha vem de --password-file, DBU_PG_PASSWORD_FILE ou DBU_PG_PASSWORD (MySQL: DBU_MYSQL_PASSWORD_FILE ou\nDBU_MYSQL_PASSWORD; MariaDB: DBU_MARIADB_PASSWORD_FILE ou DBU_MARIADB_PASSWORD; MongoDB: DBU_MONGO_PASSWORD_FILE ou DBU_MONGO_PASSWORD), só uma delas (mais de uma é erro),\nou, sem nenhuma, de um prompt sem eco. O arquivo de senha precisa ter permissão 600 ou 400."
    };
}

#[derive(Debug, Parser)]
#[command(
    name = "dbu",
    version,
    about = "Ferramenta de backup e restauração de bancos de dados.",
    after_help = "Exemplos:
  dbu backup -d app -u postgres
  dbu backup -e mysql -d app -u backup
  dbu backup ./app.db
  dbu verify app-20261021T120000Z.dump
  dbu restore app-20261021T120000Z.dump --to app_copia -u postgres
  dbu restore app-20261021T120000Z.sqlite3 --to ./app_copia.db
  dbu list
  dbu list restores
  dbu test -e mysql -d app -u backup
  dbu engines
  dbu key generate -o ~/.config/dbu/backup.key
  dbu backup -e mysql -d app -u backup --compress --recipient age1...
  dbu restore app-20261021T120000Z.sql.zst.age --to app_copia -u backup --identity ~/.config/dbu/backup.key

Os comandos longos continuam válidos (backup run, backup verify, restore run, connection test...).

Exit codes: 0 ok, 1 falha geral, 2 parâmetro inválido, 3 autenticação, 4 banco inexistente,
5 inacessível/timeout, 6 TLS, 7 ferramentas ausentes, 8 backup falhou, 9 cancelado,
10 arquivo inválido, 11 restore falhou, 12 confirmação necessária, 13 armazenamento S3 falhou.

Logs vão para o stderr; ajuste com --log-level ou RUST_LOG."
)]
struct Cli {
    #[arg(
        long,
        global = true,
        help = "Imprime o resultado em JSON (uma linha) no stdout"
    )]
    json: bool,
    #[arg(
        long,
        global = true,
        help = "Nunca abre o modo guiado: argumento faltando sai com código 2, como sem terminal"
    )]
    no_input: bool,
    #[arg(
        long,
        global = true,
        value_enum,
        help = "Nível dos logs no stderr (padrão: warn, ou RUST_LOG)"
    )]
    log_level: Option<LogLevel>,
    #[command(subcommand)]
    command: Commands,
}

#[derive(Debug, Subcommand)]
enum Commands {
    #[command(
        args_conflicts_with_subcommands = true,
        subcommand_negates_reqs = true,
        about = "Gera um backup completo de PostgreSQL, MySQL, MongoDB ou SQLite (também lista e verifica backups).",
        long_about = "Gera um backup completo de um PostgreSQL (pg_dump, formato custom), de um MySQL (mysqldump, SQL), de um MongoDB (mongodump, archive) ou de um SQLite (Online Backup API).",
        after_help = BACKUP_HELP
    )]
    Backup(Box<BackupGroup>),
    #[command(
        about = "Verifica checksum e estrutura de um arquivo de backup, sem restaurar.",
        after_help = VERIFY_EXAMPLES
    )]
    Verify(verify::VerifyArgs),
    #[command(
        args_conflicts_with_subcommands = true,
        subcommand_negates_reqs = true,
        about = "Restaura um backup validado de PostgreSQL, MySQL, MongoDB ou SQLite em um destino.",
        after_help = RESTORE_HELP
    )]
    Restore(RestoreGroup),
    #[command(
        args_conflicts_with_subcommands = true,
        about = "Lista os backups (padrão) ou as restaurações registradas no histórico.",
        after_help = "Exemplos:
  dbu list
  dbu list -d app --limit 5 --json
  dbu list restores"
    )]
    List(ListGroup),
    #[command(
        about = "Valida a configuração e testa a conexão com um PostgreSQL, MySQL ou MongoDB.",
        after_help = TEST_HELP
    )]
    Test(TestConnectionArgs),
    #[command(subcommand, about = "Operações sobre conexões.")]
    Connection(ConnectionCommand),
    #[command(
        about = "Mostra o que cada SGBD suporta: operações disponíveis, planejadas e não suportadas.",
        after_help = "Exemplos:
  dbu engines
  dbu engines --json

A mesma matriz está em docs/capacidades.md."
    )]
    Engines,
    #[command(
        subcommand,
        about = "Gera chaves age e mostra a chave pública, para backups criptografados."
    )]
    Key(keys::KeyCommand),
    #[command(
        subcommand,
        about = "Agenda backups para rodar com o app fechado, pelo agendador do sistema."
    )]
    Schedule(schedule::ScheduleCommand),
    #[command(
        subcommand,
        about = "Envia, baixa e limpa backups em um armazenamento S3 compatível."
    )]
    Remote(remote::RemoteCommand),
    #[command(subcommand, about = "Avisa no Slack quando um backup agendado falha.")]
    Notify(notify::NotifyCommand),
}

const BACKUP_HELP: &str = concat!(
    "Exemplos:\n",
    "  dbu backup -d app -u postgres\n",
    "  dbu backup -d app -u postgres -o /srv/backups --runner docker\n",
    "  dbu backup -e mysql -d app -u backup\n",
    "  dbu backup -e mongodb -d app -u backup --auth-database admin\n",
    "  dbu backup ./app.db\n",
    "  dbu backup ./app.db --compress --recipient age1... --recipient age1...\n",
    "  dbu backup list\n",
    "  dbu backup            (num terminal: modo guiado, pergunta o que falta)\n\n",
    "Sem os argumentos necessários, num terminal, o backup pergunta o que falta e mostra o comando equivalente.\n",
    "Sem terminal, com --json ou com --no-input, argumento faltando sai com código 2.\n\n",
    "Com --engine sqlite não há servidor, usuário nem senha: o arquivo de origem é aberto só para leitura.\n",
    "No MongoDB o backup é de um banco, sem snapshot de um único instante: escritas durante o backup podem deixar\n",
    "coleções inconsistentes entre si. Só standalone e o primário de um replica set são aceitos.\n\n",
    "--compress aplica zstd no SQL do MySQL/MariaDB, no archive do MongoDB e na cópia do SQLite; o formato custom do\n",
    "pg_dump já é comprimido e não é comprimido de novo. --recipient/--recipients-file criptografam com age: guarde a\n",
    "chave privada (dbu key generate) fora da máquina dos backups, porque sem ela o backup não pode ser recuperado.\n",
    "Use mais de um destinatário (por exemplo uma chave de recuperação offline) para não depender de uma só chave.\n\n",
    password_note!()
);

const VERIFY_EXAMPLES: &str = "Exemplos:
  dbu verify app-20261021T120000Z.dump
  dbu verify app-20261021T120000Z.sqlite3
  dbu verify app-20261021T120000Z.sql
  dbu verify app-20261021T120000Z.archive
  dbu verify externo.dump --allow-unverified --json
  dbu verify app-20261021T120000Z.sql.zst.age --identity ~/.config/dbu/backup.key";

const RESTORE_HELP: &str = concat!(
    "Por padrão só cria um banco novo. Sobrescrever um banco com dados exige --overwrite e confirmação;\n",
    "o anterior é mantido como <destino>__previous_<data> (PostgreSQL) ou <arquivo>.previous-<data> (SQLite).\n",
    "No MySQL, no MariaDB e no MongoDB o banco é apagado e recriado, depois de salvo em um backup e de um teste em banco temporário.\n",
    "O SGBD vem do manifesto ou do cabeçalho do arquivo; um --engine (ou perfil) de outro SGBD é recusado (código 10).\n",
    "--to é o banco de destino (ou o arquivo de destino, num backup SQLite).\n\n",
    "Exemplos:\n",
    "  dbu restore app-20261021T120000Z.dump --to app_copia -u postgres\n",
    "  dbu restore app-20261021T120000Z.dump --to app -u postgres --overwrite --confirm app\n",
    "  dbu restore app-20261021T120000Z.sql --to app_copia -u backup\n",
    "  dbu restore app-20261021T120000Z.archive --to app_copia -u backup\n",
    "  dbu restore app-20261021T120000Z.sqlite3 --to ./app_copia.db\n",
    "  dbu restore app-20261021T120000Z.dump.age --to app_copia -u postgres --identity backup.key\n",
    "  dbu restore list\n\n",
    password_note!()
);

const TEST_HELP: &str = concat!(
    "Exemplos:\n",
    "  dbu test -d app -u postgres\n",
    "  dbu test -e mysql -d app -u backup\n",
    "  dbu test -e mongodb -d app -u backup --auth-database admin\n",
    "  dbu test -H db.interno --tls verify-full -d app -u backup\n\n",
    password_note!()
);

#[derive(Debug, Args)]
struct BackupGroup {
    #[command(subcommand)]
    command: Option<BackupCommand>,
    #[command(flatten)]
    run: backup::BackupArgs,
}

#[derive(Debug, Args)]
struct RestoreGroup {
    #[command(subcommand)]
    command: Option<RestoreCommand>,
    #[command(flatten)]
    run: Box<restore::RestoreArgs>,
}

#[derive(Debug, Args)]
struct ListGroup {
    #[command(subcommand)]
    command: Option<ListCommand>,
    #[command(flatten)]
    backups: listing::BackupListArgs,
}

#[derive(Debug, Subcommand)]
enum ListCommand {
    #[command(about = "Lista os backups registrados no histórico.")]
    Backups(listing::BackupListArgs),
    #[command(about = "Lista as restaurações registradas no histórico.")]
    Restores(listing::RestoreListArgs),
}

#[derive(Debug, Subcommand)]
enum ConnectionCommand {
    #[command(
        about = "Salva um perfil sem armazenar a senha.",
        after_help = "Exemplos:\n  dbu connection add dev -d app -u backup\n  dbu connection add dev -e mysql -d app -u backup --no-test\n  dbu connection add local --source ./app.db"
    )]
    Add(profiles::AddArgs),
    #[command(
        about = "Lista os perfis de conexão.",
        after_help = "Exemplos:\n  dbu connection list --json"
    )]
    List,
    #[command(
        about = "Remove um perfil, sem apagar backups ou credenciais.",
        after_help = "Exemplos:\n  dbu connection remove dev -y"
    )]
    Remove(profiles::RemoveArgs),
    #[command(
        about = "Valida a configuração e testa a conexão com um PostgreSQL, MySQL ou MongoDB.",
        after_help = TEST_HELP
    )]
    Test(TestConnectionArgs),
}

#[derive(Debug, Subcommand)]
enum BackupCommand {
    #[command(
        about = "Gera um backup completo (o mesmo que dbu backup).",
        after_help = BACKUP_HELP
    )]
    Run(Box<backup::BackupArgs>),
    #[command(
        about = "Lista os backups registrados no histórico.",
        after_help = "Exemplos:
  dbu backup list
  dbu backup list -d app --limit 5 --json"
    )]
    List(listing::BackupListArgs),
    #[command(
        about = "Verifica checksum e estrutura de um arquivo de backup, sem restaurar (o mesmo que dbu verify).",
        after_help = VERIFY_EXAMPLES
    )]
    Verify(verify::VerifyArgs),
}

#[derive(Debug, Subcommand)]
enum RestoreCommand {
    #[command(
        about = "Restaura um backup validado (o mesmo que dbu restore).",
        after_help = RESTORE_HELP
    )]
    Run(Box<restore::RestoreArgs>),
    #[command(
        about = "Lista as restaurações registradas no histórico.",
        after_help = "Exemplos:
  dbu restore list
  dbu restore list --limit 5 --json"
    )]
    List(listing::RestoreListArgs),
}

#[derive(Debug)]
struct ConnectionArgs {
    host: String,
    port: Option<u16>,
    database: String,
    user: String,
    tls: TlsArg,
    auth_database: Option<String>,
    password_file: Option<PathBuf>,
    keyring: Option<String>,
}

impl ConnectionArgs {
    fn config(&self) -> Result<PostgresConnectionConfig, ExitCode> {
        PostgresConnectionConfig::new(
            &self.host,
            self.port.unwrap_or(POSTGRES_PORT),
            &self.database,
            &self.user,
            self.tls.into(),
        )
        .map_err(|error| fail(exit::INVALID_INPUT, &error.to_string()))
    }
}

const POSTGRES_PORT: u16 = 5432;
const MYSQL_PORT: u16 = 3306;
const MONGO_PORT: u16 = 27017;
const PORT_HELP: &str =
    "Porta do servidor (padrão: 5432 no PostgreSQL, 3306 no MySQL e no MariaDB, 27017 no MongoDB)";
const AUTH_DATABASE_ONLY_MONGODB: &str = "--auth-database só vale com --engine mongodb";

#[derive(Debug, Args)]
struct TestConnectionArgs {
    #[arg(
        short,
        long,
        value_enum,
        help = "SGBD do servidor (postgres, mysql, mariadb ou mongodb)"
    )]
    engine: Option<EngineArg>,
    #[arg(
        value_name = "PERFIL",
        conflicts_with = "profile",
        help = "Perfil de conexão salvo"
    )]
    name: Option<String>,
    #[arg(long, value_name = "NOME", help = "Perfil de conexão salvo")]
    profile: Option<String>,
    #[command(flatten)]
    connection: profiles::ConnectionOptions,
    #[arg(long, default_value_t = 10, value_parser = clap::value_parser!(u64).range(1..=300), help = "Timeout em segundos para conexão e consulta")]
    timeout: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum EngineArg {
    Postgres,
    Mysql,
    Mariadb,
    Mongodb,
    Sqlite,
}

impl From<DatabaseEngine> for EngineArg {
    fn from(engine: DatabaseEngine) -> Self {
        match engine {
            DatabaseEngine::Postgres => Self::Postgres,
            DatabaseEngine::Mysql => Self::Mysql,
            DatabaseEngine::Mariadb => Self::Mariadb,
            DatabaseEngine::Mongodb => Self::Mongodb,
            DatabaseEngine::Sqlite => Self::Sqlite,
        }
    }
}

impl From<EngineArg> for DatabaseEngine {
    fn from(engine: EngineArg) -> Self {
        match engine {
            EngineArg::Postgres => Self::Postgres,
            EngineArg::Mysql => Self::Mysql,
            EngineArg::Mariadb => Self::Mariadb,
            EngineArg::Mongodb => Self::Mongodb,
            EngineArg::Sqlite => Self::Sqlite,
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum RunnerArg {
    Auto,
    Native,
    Docker,
}

impl From<RunnerArg> for RunnerChoice {
    fn from(value: RunnerArg) -> Self {
        match value {
            RunnerArg::Auto => Self::Auto,
            RunnerArg::Native => Self::Native,
            RunnerArg::Docker => Self::Docker,
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum TlsArg {
    Auto,
    Disable,
    VerifyFull,
}

impl From<TlsArg> for TlsMode {
    fn from(value: TlsArg) -> Self {
        match value {
            TlsArg::Auto => Self::Auto,
            TlsArg::Disable => Self::Disable,
            TlsArg::VerifyFull => Self::VerifyFull,
        }
    }
}

mod exit {
    pub const FAILURE: u8 = 1;
    pub const INVALID_INPUT: u8 = 2;
    pub const AUTHENTICATION: u8 = 3;
    pub const DATABASE_NOT_FOUND: u8 = 4;
    pub const UNREACHABLE: u8 = 5;
    pub const TLS: u8 = 6;
    pub const TOOLS: u8 = 7;
    pub const BACKUP_FAILED: u8 = 8;
    pub const CANCELED: u8 = 9;
    pub const INVALID_ARCHIVE: u8 = 10;
    pub const RESTORE_FAILED: u8 = 11;
    pub const CONFIRMATION_REQUIRED: u8 = 12;
    pub const REMOTE_FAILED: u8 = 13;
}

#[derive(Serialize)]
struct ConnectionResult<'a> {
    server_version: &'a str,
    connection: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    topology: Option<&'a str>,
}

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    output::init(cli.json, cli.log_level);
    match cli.command {
        Commands::Backup(group) => match group.command {
            None => run_backup(group.run, cli.json, cli.no_input).await,
            Some(BackupCommand::Run(args)) => run_backup(*args, cli.json, cli.no_input).await,
            Some(BackupCommand::List(args)) => listing::backups(&args),
            Some(BackupCommand::Verify(args)) => verify::run(args).await,
        },
        Commands::Verify(args) => verify::run(args).await,
        Commands::Restore(group) => match group.command {
            None => restore::run(*group.run).await,
            Some(RestoreCommand::Run(args)) => restore::run(*args).await,
            Some(RestoreCommand::List(args)) => listing::restores(&args),
        },
        Commands::List(group) => match group.command {
            None => listing::backups(&group.backups),
            Some(ListCommand::Backups(args)) => listing::backups(&args),
            Some(ListCommand::Restores(args)) => listing::restores(&args),
        },
        Commands::Test(args) | Commands::Connection(ConnectionCommand::Test(args)) => {
            run_test_connection(args).await
        }
        Commands::Connection(ConnectionCommand::Add(args)) => profiles::add(args).await,
        Commands::Connection(ConnectionCommand::List) => profiles::list(),
        Commands::Connection(ConnectionCommand::Remove(args)) => profiles::remove(args),
        Commands::Engines => engines::run(),
        Commands::Key(command) => keys::run(command),
        Commands::Schedule(command) => schedule::run(command).await,
        Commands::Remote(command) => remote::run(command).await,
        Commands::Notify(command) => notify::run(command).await,
    }
}

async fn run_backup(args: backup::BackupArgs, json: bool, no_input: bool) -> ExitCode {
    match tokio::task::spawn_blocking(move || guided::fill(args, json, no_input)).await {
        Ok(Ok(args)) => backup::run(args).await,
        Ok(Err(code)) => code,
        Err(error) => fail(exit::FAILURE, &error.to_string()),
    }
}

async fn run_test_connection(args: TestConnectionArgs) -> ExitCode {
    let name = args.profile.as_deref().or(args.name.as_deref());
    match name.map(profiles::sqlite_source) {
        Some(Ok(Some(_))) => {
            return unsupported(DatabaseEngine::Sqlite, Operation::ConnectionTest, "");
        }
        Some(Err(code)) => return code,
        Some(Ok(None)) | None => {}
    }
    let profile = match profiles::load(name) {
        Ok(profile) => profile,
        Err(code) => return code,
    };
    if args.engine == Some(EngineArg::Sqlite) {
        return unsupported(DatabaseEngine::Sqlite, Operation::ConnectionTest, "");
    }
    let (engine, connection) = match args.connection.resolve(args.engine, profile.as_ref()) {
        Ok(value) => value,
        Err(code) => return code,
    };
    test_resolved(engine, connection, args.timeout, true).await
}

async fn test_resolved(
    engine: EngineArg,
    connection: ConnectionArgs,
    timeout: u64,
    report: bool,
) -> ExitCode {
    match engine {
        EngineArg::Postgres => {}
        EngineArg::Mysql => return mysql::test(Flavor::Mysql, &connection, timeout, report).await,
        EngineArg::Mariadb => {
            return mysql::test(Flavor::Mariadb, &connection, timeout, report).await;
        }
        EngineArg::Mongodb => return mongo::test(&connection, timeout, report).await,
        EngineArg::Sqlite => {
            return unsupported(DatabaseEngine::Sqlite, Operation::ConnectionTest, "");
        }
    }
    let config = match connection.config() {
        Ok(config) => config,
        Err(code) => return code,
    };
    let password = match read_password(
        DatabaseEngine::Postgres,
        &config,
        connection.password_file.clone(),
        connection.keyring.clone(),
    ) {
        Ok((password, _)) => password,
        Err(message) => return fail(exit::INVALID_INPUT, &message),
    };

    let timeout = Duration::from_secs(timeout);
    let timeouts = Timeouts {
        connect: timeout,
        query: timeout,
    };

    match test_connection(&config, &password, timeouts).await {
        Ok(_) if !report => ExitCode::SUCCESS,
        Ok(info) => {
            info!(
                operation = "connection.test",
                connection = %config,
                status = "succeeded",
                "conexão testada"
            );
            success(
                &ConnectionResult {
                    server_version: &info.server_version,
                    connection: config.to_string(),
                    topology: None,
                },
                &format!(
                    "Conexão OK: PostgreSQL {} em {}",
                    info.server_version, config
                ),
            )
        }
        Err(error) => {
            info!(operation = "connection.test", connection = %config, status = "failed", "falha ao testar conexão");
            fail(exit_code_for(&error), &error.to_string())
        }
    }
}

fn unsupported(engine: DatabaseEngine, operation: Operation, hint: &str) -> ExitCode {
    let mut message = engine
        .unsupported_message(operation)
        .unwrap_or_else(|| operation.description().to_owned());
    if !hint.is_empty() {
        message.push_str("; ");
        message.push_str(hint);
    }
    fail(exit::INVALID_INPUT, &message)
}

fn read_password(
    engine: DatabaseEngine,
    target: &dyn fmt::Display,
    password_file: Option<PathBuf>,
    keyring: Option<String>,
) -> Result<(Password, SecretSource), String> {
    credentials::CliSecrets {
        password_file,
        keyring,
        engine,
    }
    .password(target)
    .map_err(|error| describe(&error))
}

fn exit_code_for(error: &ConnectionError) -> u8 {
    match error {
        ConnectionError::AuthenticationFailed { .. } => exit::AUTHENTICATION,
        ConnectionError::DatabaseNotFound { .. } => exit::DATABASE_NOT_FOUND,
        ConnectionError::Unreachable { .. } | ConnectionError::Timeout { .. } => exit::UNREACHABLE,
        ConnectionError::Tls { .. } => exit::TLS,
        ConnectionError::Other { .. } => exit::FAILURE,
    }
}

fn interrupt() -> Cancellation {
    let cancellation = Cancellation::new();
    let trigger = cancellation.clone();
    tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            trigger.cancel();
        }
    });
    cancellation
}

fn fail_with(error: &OperationError) -> ExitCode {
    fail(exit_code(error.code()), error.message())
}

fn exit_code(code: ErrorCode) -> u8 {
    match code {
        ErrorCode::Internal => exit::FAILURE,
        ErrorCode::InvalidInput | ErrorCode::ServerMismatch | ErrorCode::KeychainUnavailable => {
            exit::INVALID_INPUT
        }
        ErrorCode::AuthFailed => exit::AUTHENTICATION,
        ErrorCode::DatabaseNotFound => exit::DATABASE_NOT_FOUND,
        ErrorCode::Unreachable => exit::UNREACHABLE,
        ErrorCode::TlsFailed => exit::TLS,
        ErrorCode::ToolUnavailable => exit::TOOLS,
        ErrorCode::BackupFailed => exit::BACKUP_FAILED,
        ErrorCode::Canceled => exit::CANCELED,
        ErrorCode::EngineMismatch
        | ErrorCode::BackupMissing
        | ErrorCode::BackupCorrupted
        | ErrorCode::ChecksumMissing
        | ErrorCode::BackupIncompatible
        | ErrorCode::AgeKeyMismatch => exit::INVALID_ARCHIVE,
        ErrorCode::RestoreFailed => exit::RESTORE_FAILED,
        ErrorCode::ConfirmationRequired => exit::CONFIRMATION_REQUIRED,
        ErrorCode::RemoteFailed => exit::REMOTE_FAILED,
    }
}
