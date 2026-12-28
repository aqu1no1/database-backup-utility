use std::io::{BufRead, IsTerminal, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Args, ValueEnum};
use database_backup_core::{
    CredentialStore, DatabaseEngine, MongoConnectionConfig, MysqlConnectionConfig, SecretError,
    read_password_file,
};
use database_backup_history::{
    ConnectionProfile, History, HistoryError, SqliteProfile, is_valid_profile_name,
};
use database_backup_operations::keychain::Keychain;
use serde::Serialize;

use crate::output::{fail, success};
use crate::{ConnectionArgs, EngineArg, TlsArg, describe, exit};

pub const SQLITE_UNSUPPORTED: &str =
    "perfis de servidor não suportam SQLite; informe o arquivo com --source, --to ou --target";

#[derive(Debug, Default, Args)]
pub struct ConnectionOptions {
    #[arg(short = 'H', long, help = "Host do servidor (padrão: localhost)")]
    pub host: Option<String>,
    #[arg(short, long, help = crate::PORT_HELP)]
    pub port: Option<u16>,
    #[arg(short, long, help = "Nome do banco")]
    pub database: Option<String>,
    #[arg(short, long, help = "Usuário")]
    pub user: Option<String>,
    #[arg(
        long,
        value_enum,
        help = "auto (padrão): sem TLS só em localhost; verify-full: TLS com certificado validado"
    )]
    pub tls: Option<TlsArg>,
    #[arg(
        long,
        value_name = "NOME",
        help = "Banco de autenticação do MongoDB (padrão: admin)"
    )]
    pub auth_database: Option<String>,
    #[arg(
        long,
        value_name = "ARQUIVO",
        help = "Arquivo com a senha (permissão 600 ou 400); substitui o caminho do perfil"
    )]
    pub password_file: Option<PathBuf>,
}

impl ConnectionOptions {
    pub fn is_empty(&self) -> bool {
        self.host.is_none()
            && self.port.is_none()
            && self.database.is_none()
            && self.user.is_none()
            && self.tls.is_none()
            && self.auth_database.is_none()
            && self.password_file.is_none()
    }

    pub fn resolve(
        self,
        engine: Option<EngineArg>,
        profile: Option<&ConnectionProfile>,
    ) -> Result<(EngineArg, ConnectionArgs), ExitCode> {
        let profile_engine = profile.map(profile_engine).transpose()?;
        let engine = engine.or(profile_engine).unwrap_or(EngineArg::Postgres);
        let same_engine_profile = profile.filter(|_| profile_engine == Some(engine));
        if engine != EngineArg::Mongodb && self.auth_database.is_some() {
            return Err(fail(exit::INVALID_INPUT, crate::AUTH_DATABASE_ONLY_MONGODB));
        }
        let database = self
            .database
            .or_else(|| profile.map(|p| p.database_name.clone()))
            .ok_or_else(|| fail(exit::INVALID_INPUT, "--database é obrigatório"))?;
        let user = self
            .user
            .or_else(|| profile.map(|p| p.username.clone()))
            .ok_or_else(|| fail(exit::INVALID_INPUT, "--user é obrigatório"))?;
        let tls = self
            .tls
            .or(profile.map(profile_tls).transpose()?)
            .unwrap_or(TlsArg::Auto);
        let keyring = match (&self.password_file, profile) {
            (None, Some(profile)) if profile.keyring => Some(profile.name.clone()),
            _ => None,
        };
        let connection = ConnectionArgs {
            host: self
                .host
                .or_else(|| profile.map(|p| p.host.clone()))
                .unwrap_or_else(|| "localhost".to_owned()),
            port: self.port.or_else(|| same_engine_profile.map(|p| p.port)),
            database,
            user,
            tls,
            auth_database: self
                .auth_database
                .or_else(|| same_engine_profile.and_then(|p| p.auth_database.clone())),
            password_file: self
                .password_file
                .or_else(|| profile.and_then(|p| p.password_file.as_ref().map(PathBuf::from))),
            keyring,
        };
        validate(engine, &connection)?;
        Ok((engine, connection))
    }
}

pub fn profile_engine(profile: &ConnectionProfile) -> Result<EngineArg, ExitCode> {
    EngineArg::from_str(&profile.engine, false)
        .map_err(|_| fail(exit::INVALID_INPUT, "o perfil contém um SGBD inválido"))
}

pub fn profile_tls(profile: &ConnectionProfile) -> Result<TlsArg, ExitCode> {
    TlsArg::from_str(&profile.tls, false).map_err(|_| {
        fail(
            exit::INVALID_INPUT,
            "o perfil contém uma configuração TLS inválida",
        )
    })
}

fn validate(engine: EngineArg, connection: &ConnectionArgs) -> Result<(), ExitCode> {
    let result = match engine {
        EngineArg::Postgres => return connection.config().map(|_| ()),
        EngineArg::Mysql | EngineArg::Mariadb => MysqlConnectionConfig::new(
            &connection.host,
            connection.port.unwrap_or(crate::MYSQL_PORT),
            &connection.database,
            &connection.user,
            connection.tls.into(),
        )
        .map(|_| ()),
        EngineArg::Mongodb => MongoConnectionConfig::new(
            &connection.host,
            connection.port.unwrap_or(crate::MONGO_PORT),
            &connection.database,
            &connection.user,
            connection.auth_database.as_deref().unwrap_or("admin"),
            connection.tls.into(),
        )
        .map(|_| ()),
        EngineArg::Sqlite => {
            return Err(fail(exit::INVALID_INPUT, SQLITE_UNSUPPORTED));
        }
    };
    result.map_err(|error| fail(exit::INVALID_INPUT, &error.to_string()))
}

fn valid_name(name: &str) -> Result<(), ExitCode> {
    if !is_valid_profile_name(name) {
        return Err(fail(
            exit::INVALID_INPUT,
            "o nome do perfil deve ter até 64 caracteres, começar com letra ou número e conter apenas letras ASCII, números, -, _ ou .",
        ));
    }
    Ok(())
}

fn history() -> Result<History, ExitCode> {
    History::default_path()
        .and_then(|path| History::open(&path))
        .map_err(|error| fail(exit::FAILURE, &describe(&error)))
}

pub struct SavedProfile {
    pub name: String,
    pub description: String,
}

pub fn list_all() -> Result<Vec<SavedProfile>, ExitCode> {
    let history = history()?;
    let servers = history.list_profiles().map_err(history_failure)?;
    let files = history.list_sqlite_profiles().map_err(history_failure)?;
    let mut saved: Vec<SavedProfile> = servers
        .into_iter()
        .map(|profile| SavedProfile {
            description: format!(
                "{} {} em {}",
                profile.engine, profile.database_name, profile.host
            ),
            name: profile.name,
        })
        .chain(files.into_iter().map(|profile| SavedProfile {
            description: format!("sqlite {}", profile.path),
            name: profile.name,
        }))
        .collect();
    saved.sort_by(|left, right| left.name.cmp(&right.name));
    Ok(saved)
}

pub fn sqlite_source(name: &str) -> Result<Option<PathBuf>, ExitCode> {
    if !is_valid_profile_name(name) {
        return Ok(None);
    }
    history()?
        .get_sqlite_profile(name)
        .map(|profile| profile.map(|profile| PathBuf::from(profile.path)))
        .map_err(history_failure)
}

fn history_failure(error: HistoryError) -> ExitCode {
    fail(exit::FAILURE, &describe(&error))
}

pub fn exists(name: &str) -> Result<bool, ExitCode> {
    if !is_valid_profile_name(name) {
        return Ok(false);
    }
    let history = history()?;
    Ok(history
        .get_profile(name)
        .map_err(history_failure)?
        .is_some()
        || history
            .get_sqlite_profile(name)
            .map_err(history_failure)?
            .is_some())
}

pub fn load(name: Option<&str>) -> Result<Option<ConnectionProfile>, ExitCode> {
    let Some(name) = name else {
        return Ok(None);
    };
    valid_name(name)?;
    let profile = history()?.get_profile(name).map_err(history_failure)?;
    if profile.is_none() && sqlite_source(name)?.is_some() {
        return Err(fail(
            exit::INVALID_INPUT,
            &format!(
                "o perfil {name} é de um arquivo SQLite e não define um servidor; no restore, use só --to com o arquivo de destino"
            ),
        ));
    }
    profile.map(Some).ok_or_else(|| not_found(name))
}

#[derive(Debug, Args)]
pub struct AddArgs {
    #[arg(value_name = "NOME")]
    name: String,
    #[arg(short, long, value_enum)]
    engine: Option<EngineArg>,
    #[arg(
        long,
        value_name = "ARQUIVO",
        conflicts_with_all = ["host", "port", "database", "user", "tls", "auth_database", "password_file", "save_password"],
        help = "Arquivo do banco SQLite; o caminho é salvo como absoluto"
    )]
    source: Option<PathBuf>,
    #[command(flatten)]
    connection: ConnectionOptions,
    #[arg(long, help = "Salva sem testar a conexão; mantém a validação local")]
    no_test: bool,
    #[arg(
        long,
        conflicts_with = "password_file",
        help = "Pede a senha e a guarda no keychain do sistema, nunca em arquivo"
    )]
    save_password: bool,
    #[arg(long, default_value_t = 10, value_parser = clap::value_parser!(u64).range(1..=300))]
    timeout: u64,
}

#[derive(Serialize)]
struct ProfileName<'a> {
    name: &'a str,
}

pub async fn add(args: AddArgs) -> ExitCode {
    if let Err(code) = valid_name(&args.name) {
        return code;
    }
    let history = match history() {
        Ok(history) => history,
        Err(code) => return code,
    };
    match exists(&args.name) {
        Ok(true) => {
            return fail(
                exit::INVALID_INPUT,
                &format!("o perfil {} já existe", args.name),
            );
        }
        Ok(false) => {}
        Err(code) => return code,
    }
    if args.source.is_some() || args.engine == Some(EngineArg::Sqlite) {
        return add_sqlite(&history, args).unwrap_or_else(|code| code);
    }
    let (engine, mut connection) = match args.connection.resolve(args.engine, None) {
        Ok(value) => value,
        Err(code) => return code,
    };
    let password_file = match connection.password_file.as_deref() {
        Some(path) => {
            let path = match std::path::absolute(path) {
                Ok(path) => path,
                Err(error) => return fail(exit::INVALID_INPUT, &error.to_string()),
            };
            if let Err(error) = read_password_file(&path) {
                return fail(exit::INVALID_INPUT, &describe(&error));
            }
            let Some(value) = path.to_str() else {
                return fail(
                    exit::INVALID_INPUT,
                    "o caminho do arquivo de senha deve ser UTF-8",
                );
            };
            Some(value.to_owned())
        }
        None => None,
    };
    connection.password_file = password_file.as_ref().map(PathBuf::from);
    let keychain = Keychain::system();
    if args.save_password {
        if let Err(message) = save_password(&keychain, engine.into(), &args.name) {
            return fail(exit::INVALID_INPUT, &message);
        }
        connection.keyring = Some(args.name.clone());
    }
    let profile = ConnectionProfile {
        name: args.name,
        engine: match engine {
            EngineArg::Postgres => "postgres",
            EngineArg::Mysql => "mysql",
            EngineArg::Mariadb => "mariadb",
            EngineArg::Mongodb => "mongodb",
            EngineArg::Sqlite => "sqlite",
        }
        .to_owned(),
        host: connection.host.clone(),
        port: connection.port.unwrap_or(match engine {
            EngineArg::Postgres => crate::POSTGRES_PORT,
            EngineArg::Mysql | EngineArg::Mariadb => crate::MYSQL_PORT,
            EngineArg::Mongodb => crate::MONGO_PORT,
            EngineArg::Sqlite => 0,
        }),
        database_name: connection.database.clone(),
        username: connection.user.clone(),
        tls: match connection.tls {
            TlsArg::Auto => "auto",
            TlsArg::Disable => "disable",
            TlsArg::VerifyFull => "verify-full",
        }
        .to_owned(),
        auth_database: connection.auth_database.clone(),
        password_file,
        keyring: args.save_password,
    };
    if !args.no_test {
        let code = crate::test_resolved(engine, connection, args.timeout, false).await;
        if code != ExitCode::SUCCESS {
            discard_password(&keychain, &profile);
            return code;
        }
    }
    if let Err(error) = history.add_profile(&profile) {
        discard_password(&keychain, &profile);
        let code = if matches!(error, HistoryError::ProfileExists(_)) {
            exit::INVALID_INPUT
        } else {
            exit::FAILURE
        };
        return fail(code, &describe(&error));
    }
    success(
        &ProfileName {
            name: &profile.name,
        },
        &format!("Perfil {} salvo.", profile.name),
    )
}

fn add_sqlite(history: &History, args: AddArgs) -> Result<ExitCode, ExitCode> {
    if args
        .engine
        .is_some_and(|engine| engine != EngineArg::Sqlite)
    {
        return Err(fail(
            exit::INVALID_INPUT,
            "--source só vale com --engine sqlite",
        ));
    }
    if !args.connection.is_empty() || args.save_password {
        return Err(fail(
            exit::INVALID_INPUT,
            "uma conexão SQLite usa só --source, sem opções de servidor nem senha",
        ));
    }
    let source = args.source.ok_or_else(|| {
        fail(
            exit::INVALID_INPUT,
            "--source é obrigatório com --engine sqlite",
        )
    })?;
    let path = std::path::absolute(&source)
        .ok()
        .filter(|path| path.is_file())
        .and_then(|path| path.to_str().map(str::to_owned))
        .ok_or_else(|| {
            fail(
                exit::INVALID_INPUT,
                &format!(
                    "{} não é um arquivo existente com caminho em UTF-8",
                    source.display()
                ),
            )
        })?;
    let profile = SqliteProfile {
        name: args.name,
        path,
    };
    history.add_sqlite_profile(&profile).map_err(|error| {
        let code = if matches!(error, HistoryError::ProfileExists(_)) {
            exit::INVALID_INPUT
        } else {
            exit::FAILURE
        };
        fail(code, &describe(&error))
    })?;
    Ok(success(
        &ProfileName {
            name: &profile.name,
        },
        &format!("Perfil {} salvo.", profile.name),
    ))
}

fn save_password(
    keychain: &dyn CredentialStore,
    engine: DatabaseEngine,
    name: &str,
) -> Result<(), String> {
    let (password, _) = crate::read_password(engine, &format!("o perfil {name}"), None, None)?;
    keychain
        .set(name, &password)
        .map_err(|error| describe(&error))
}

fn discard_password(keychain: &dyn CredentialStore, profile: &ConnectionProfile) {
    let _ = forget_password(keychain, profile);
}

fn forget_password(
    keychain: &dyn CredentialStore,
    profile: &ConnectionProfile,
) -> Result<(), SecretError> {
    if profile.keyring {
        keychain.delete(&profile.name)?;
    }
    Ok(())
}

#[derive(Serialize)]
struct ProfileView<'a> {
    name: &'a str,
    engine: &'a str,
    host: &'a str,
    port: u16,
    database_name: &'a str,
    username: &'a str,
    tls: &'a str,
    auth_database: Option<&'a str>,
    password_file: Option<&'a str>,
    keyring: bool,
}

#[derive(Serialize)]
struct SqliteView<'a> {
    name: &'a str,
    engine: &'static str,
    path: &'a str,
}

#[derive(Serialize)]
#[serde(untagged)]
enum View<'a> {
    Server(ProfileView<'a>),
    Sqlite(SqliteView<'a>),
}

impl View<'_> {
    fn name(&self) -> &str {
        match self {
            Self::Server(view) => view.name,
            Self::Sqlite(view) => view.name,
        }
    }

    fn line(&self) -> String {
        match self {
            Self::Server(p) => format!(
                "{}\t{}\t{}@{}:{}/{}\t{}",
                p.name, p.engine, p.username, p.host, p.port, p.database_name, p.tls
            ),
            Self::Sqlite(p) => format!("{}\t{}\t{}", p.name, p.engine, p.path),
        }
    }
}

#[derive(Serialize)]
struct ProfileList<'a> {
    profiles: Vec<View<'a>>,
}

pub fn list() -> ExitCode {
    let saved = history().and_then(|history| {
        Ok((
            history.list_profiles().map_err(history_failure)?,
            history.list_sqlite_profiles().map_err(history_failure)?,
        ))
    });
    let (servers, files) = match saved {
        Ok(saved) => saved,
        Err(code) => return code,
    };
    let mut views: Vec<View<'_>> = servers
        .iter()
        .map(|p| {
            View::Server(ProfileView {
                name: &p.name,
                engine: &p.engine,
                host: &p.host,
                port: p.port,
                database_name: &p.database_name,
                username: &p.username,
                tls: &p.tls,
                auth_database: p.auth_database.as_deref(),
                password_file: p.password_file.as_deref(),
                keyring: p.keyring,
            })
        })
        .chain(files.iter().map(|p| {
            View::Sqlite(SqliteView {
                name: &p.name,
                engine: "sqlite",
                path: &p.path,
            })
        }))
        .collect();
    views.sort_by(|left, right| left.name().cmp(right.name()));
    let text = if views.is_empty() {
        "Nenhum perfil salvo.".to_owned()
    } else {
        views.iter().map(View::line).collect::<Vec<_>>().join("\n")
    };
    success(&ProfileList { profiles: views }, &text)
}

#[derive(Debug, Args)]
pub struct RemoveArgs {
    #[arg(value_name = "NOME")]
    name: String,
    #[arg(short = 'y', long, help = "Confirma a remoção do perfil sem perguntar")]
    yes: bool,
}

pub fn remove(args: RemoveArgs) -> ExitCode {
    if let Err(code) = valid_name(&args.name) {
        return code;
    }
    let history = match history() {
        Ok(history) => history,
        Err(code) => return code,
    };
    let profile = match history.get_profile(&args.name) {
        Ok(profile) => profile,
        Err(error) => return history_failure(error),
    };
    if profile.is_none() {
        match sqlite_source(&args.name) {
            Ok(Some(_)) => {}
            Ok(None) => return not_found(&args.name),
            Err(code) => return code,
        }
    }
    if !args.yes {
        if !std::io::stdin().is_terminal() {
            return fail(
                exit::CONFIRMATION_REQUIRED,
                "a remoção do perfil exige confirmação; use -y",
            );
        }
        eprint!("Para remover o perfil {}, repita o nome: ", args.name);
        if std::io::stderr().flush().is_err() {
            return fail(exit::FAILURE, "não foi possível solicitar confirmação");
        }
        let mut answer = String::new();
        if std::io::stdin().lock().read_line(&mut answer).is_err()
            || answer.trim_end_matches(['\r', '\n']) != args.name
        {
            return fail(exit::CONFIRMATION_REQUIRED, "remoção não confirmada");
        }
    }
    let Some(profile) = profile else {
        return match history.remove_sqlite_profile(&args.name) {
            Ok(true) => success(
                &ProfileName { name: &args.name },
                &format!("Perfil {} removido.", args.name),
            ),
            Ok(false) => not_found(&args.name),
            Err(error) => history_failure(error),
        };
    };
    match history.remove_profile(&args.name) {
        Ok(true) => match forget_password(&Keychain::system(), &profile) {
            Ok(()) => success(
                &ProfileName { name: &args.name },
                &format!("Perfil {} removido.", args.name),
            ),
            Err(error) => fail(
                exit::FAILURE,
                &format!(
                    "perfil {} removido, mas a senha continua no keychain: {}",
                    args.name,
                    describe(&error)
                ),
            ),
        },
        Ok(false) => not_found(&args.name),
        Err(error) => fail(exit::FAILURE, &describe(&error)),
    }
}

fn not_found(name: &str) -> ExitCode {
    fail(exit::INVALID_INPUT, &format!("o perfil {name} não existe"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile() -> ConnectionProfile {
        ConnectionProfile {
            name: "dev".to_owned(),
            engine: "mysql".to_owned(),
            host: "db.example.org".to_owned(),
            port: 3307,
            database_name: "app".to_owned(),
            username: "backup".to_owned(),
            tls: "verify-full".to_owned(),
            auth_database: None,
            password_file: Some("/secrets/profile.pass".to_owned()),
            keyring: false,
        }
    }

    fn keyring_profile() -> ConnectionProfile {
        ConnectionProfile {
            password_file: None,
            keyring: true,
            ..profile()
        }
    }

    #[derive(Default)]
    struct DeletedAccounts(std::cell::RefCell<Vec<String>>);

    impl CredentialStore for DeletedAccounts {
        fn get(&self, _: &str) -> Result<Option<database_backup_core::Password>, SecretError> {
            Ok(None)
        }

        fn set(&self, _: &str, _: &database_backup_core::Password) -> Result<(), SecretError> {
            Ok(())
        }

        fn delete(&self, account: &str) -> Result<bool, SecretError> {
            self.0.borrow_mut().push(account.to_owned());
            Ok(true)
        }
    }

    #[test]
    fn keyring_profile_uses_the_keychain_unless_a_password_file_is_given() {
        let saved = keyring_profile();
        let (_, inherited) = ConnectionOptions::default()
            .resolve(None, Some(&saved))
            .unwrap();
        assert_eq!(inherited.keyring.as_deref(), Some("dev"));
        assert_eq!(inherited.password_file, None);

        let options = ConnectionOptions {
            password_file: Some(PathBuf::from("/secrets/override.pass")),
            ..Default::default()
        };
        let (_, explicit) = options.resolve(None, Some(&saved)).unwrap();
        assert_eq!(explicit.keyring, None);
        assert_eq!(
            explicit.password_file,
            Some(PathBuf::from("/secrets/override.pass"))
        );

        let (_, file_profile) = ConnectionOptions::default()
            .resolve(None, Some(&profile()))
            .unwrap();
        assert_eq!(file_profile.keyring, None);
    }

    #[test]
    fn removing_a_profile_deletes_only_passwords_it_saved_in_the_keychain() {
        let keychain = DeletedAccounts::default();
        forget_password(&keychain, &profile()).unwrap();
        assert!(keychain.0.borrow().is_empty());

        forget_password(&keychain, &keyring_profile()).unwrap();
        assert_eq!(*keychain.0.borrow(), ["dev"]);
    }

    #[test]
    fn omitted_flags_keep_profile_values_and_explicit_flags_replace_them() {
        let profile = profile();
        let (engine, inherited) = ConnectionOptions::default()
            .resolve(None, Some(&profile))
            .unwrap();
        assert_eq!(engine, EngineArg::Mysql);
        assert_eq!(inherited.host, profile.host);
        assert_eq!(inherited.port, Some(3307));
        assert!(matches!(inherited.tls, TlsArg::VerifyFull));
        assert_eq!(
            inherited.password_file,
            Some(PathBuf::from("/secrets/profile.pass"))
        );

        let options = ConnectionOptions {
            host: Some("localhost".to_owned()),
            port: Some(5432),
            database: Some("copy".to_owned()),
            user: Some("other".to_owned()),
            tls: Some(TlsArg::Auto),
            password_file: Some(PathBuf::from("/secrets/override.pass")),
            ..Default::default()
        };
        let (engine, explicit) = options
            .resolve(Some(EngineArg::Postgres), Some(&profile))
            .unwrap();
        assert_eq!(engine, EngineArg::Postgres);
        assert_eq!(explicit.host, "localhost");
        assert_eq!(explicit.port, Some(5432));
        assert_eq!(explicit.database, "copy");
        assert_eq!(explicit.user, "other");
        assert!(matches!(explicit.tls, TlsArg::Auto));
        assert_eq!(
            explicit.password_file,
            Some(PathBuf::from("/secrets/override.pass"))
        );
    }

    #[test]
    fn switching_engine_drops_profile_settings_specific_to_the_profile_engine() {
        let (engine, switched) = ConnectionOptions::default()
            .resolve(Some(EngineArg::Postgres), Some(&profile()))
            .unwrap();
        assert_eq!(engine, EngineArg::Postgres);
        assert_eq!(switched.port, None);
        assert_eq!(switched.host, "db.example.org");
        assert_eq!(switched.database, "app");

        let mongo = ConnectionProfile {
            engine: "mongodb".to_owned(),
            port: 27018,
            auth_database: Some("users".to_owned()),
            ..profile()
        };
        let (_, switched) = ConnectionOptions::default()
            .resolve(Some(EngineArg::Mysql), Some(&mongo))
            .unwrap();
        assert_eq!(switched.port, None);
        assert_eq!(switched.auth_database, None);

        let (_, same) = ConnectionOptions::default()
            .resolve(Some(EngineArg::Mongodb), Some(&mongo))
            .unwrap();
        assert_eq!(same.port, Some(27018));
        assert_eq!(same.auth_database.as_deref(), Some("users"));
    }

    #[test]
    fn effective_configuration_is_revalidated_after_overrides() {
        let profile = profile();
        let options = ConnectionOptions {
            tls: Some(TlsArg::Disable),
            ..Default::default()
        };
        assert!(options.resolve(None, Some(&profile)).is_err());
        let options = ConnectionOptions {
            database: Some("bad/name".to_owned()),
            ..Default::default()
        };
        assert!(options.resolve(None, Some(&profile)).is_err());
    }
}
