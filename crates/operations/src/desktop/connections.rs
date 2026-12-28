use std::collections::BTreeSet;
use std::fmt;
use std::path::{Path, PathBuf};

use database_backup_adapters::mysql::Flavor;
use database_backup_adapters::postgres::{RunnerChoice, RunnerKind};
use database_backup_core::{
    ConfigError, CredentialStore, DatabaseEngine, MongoConnectionConfig, MysqlConnectionConfig,
    Password, PostgresConnectionConfig, SecretError, TlsMode, read_keyring, read_password_file,
};
use database_backup_history::{
    ConnectionProfile, History, HistoryError, SqliteProfile, is_valid_profile_name,
};
use serde::{Deserialize, Serialize};

use super::{BridgeError, Engine, ToolRunner, settings};
use crate::OperationError;
use crate::connection::{self, ConnectionReport, ServerConfig};
use crate::mongo::DEFAULT_AUTH_DATABASE;

const MAX_PATH_BYTES: usize = 4096;
const POSTGRES_PORT: u16 = 5432;
const MYSQL_PORT: u16 = 3306;
const MONGO_PORT: u16 = 27017;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Tls {
    Auto,
    Disable,
    VerifyFull,
}

impl Tls {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Disable => "disable",
            Self::VerifyFull => "verify-full",
        }
    }

    pub(super) fn parse(value: &str) -> Result<Self, BridgeError> {
        match value {
            "auto" => Ok(Self::Auto),
            "disable" => Ok(Self::Disable),
            "verify-full" => Ok(Self::VerifyFull),
            _ => Err(BridgeError::internal()),
        }
    }

    pub(super) const fn mode(self) -> TlsMode {
        match self {
            Self::Auto => TlsMode::Auto,
            Self::Disable => TlsMode::Disable,
            Self::VerifyFull => TlsMode::VerifyFull,
        }
    }
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ServerConnection {
    pub name: String,
    pub engine: Engine,
    pub host: String,
    pub port: u16,
    pub database: String,
    pub user: String,
    pub tls: Tls,
    pub auth_database: Option<String>,
    pub validated: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct SqliteConnection {
    pub name: String,
    pub engine: Engine,
    pub path: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(untagged)]
pub enum Connection {
    Server(ServerConnection),
    Sqlite(SqliteConnection),
}

impl Connection {
    fn name(&self) -> &str {
        match self {
            Self::Server(connection) => &connection.name,
            Self::Sqlite(connection) => &connection.name,
        }
    }
}

#[derive(Deserialize)]
#[serde(transparent)]
pub struct SecretText(String);

impl SecretText {
    pub(super) fn into_password(self) -> Option<Password> {
        (!self.0.is_empty()).then(|| Password::new(self.0))
    }
}

impl fmt::Debug for SecretText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretText(***)")
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NewConnection {
    pub name: String,
    pub engine: Engine,
    pub host: Option<String>,
    pub port: Option<u16>,
    pub database: Option<String>,
    pub user: Option<String>,
    pub tls: Option<Tls>,
    pub auth_database: Option<String>,
    pub password: Option<SecretText>,
    pub path: Option<String>,
    pub test: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TestReport {
    pub server_version: String,
    pub tools: String,
    pub tool_version: String,
    pub runner: ToolRunner,
}

impl From<ConnectionReport> for TestReport {
    fn from(report: ConnectionReport) -> Self {
        Self {
            server_version: report.server_version,
            tools: report.tools,
            tool_version: report.tool_version,
            runner: match report.runner {
                RunnerKind::Native => ToolRunner::Native,
                RunnerKind::Docker => ToolRunner::Docker,
            },
        }
    }
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct EngineCapabilities {
    pub engine: Engine,
    pub capabilities: Vec<CapabilityItem>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct CapabilityItem {
    pub operation: &'static str,
    pub support: &'static str,
}

struct NewServer {
    profile: ConnectionProfile,
    config: ServerConfig,
    password: Password,
    test: bool,
}

enum Validated {
    Server(Box<NewServer>),
    Sqlite(SqliteProfile),
}

pub fn list(history: &History) -> Result<Vec<Connection>, BridgeError> {
    let validated: BTreeSet<String> = history.validated_profiles()?.into_iter().collect();
    let mut connections = history
        .list_profiles()?
        .into_iter()
        .map(|profile| {
            let is_validated = validated.contains(&profile.name);
            server_connection(profile, is_validated)
        })
        .collect::<Result<Vec<_>, _>>()?;
    connections.extend(
        history
            .list_sqlite_profiles()?
            .into_iter()
            .map(sqlite_connection),
    );
    connections.sort_by(|left, right| left.name().cmp(right.name()));
    Ok(connections)
}

#[must_use]
pub fn capabilities() -> Vec<EngineCapabilities> {
    DatabaseEngine::ALL
        .iter()
        .map(|&engine| EngineCapabilities {
            engine: Engine::from(engine),
            capabilities: engine
                .capabilities()
                .iter()
                .map(|capability| CapabilityItem {
                    operation: capability.operation.as_str(),
                    support: capability.support.as_str(),
                })
                .collect(),
        })
        .collect()
}

pub async fn add<K>(
    history_path: PathBuf,
    keychain: K,
    input: NewConnection,
) -> Result<Connection, BridgeError>
where
    K: CredentialStore + Clone + Send + 'static,
{
    match validate(input)? {
        Validated::Sqlite(profile) => {
            blocking(move || {
                let history = History::open(&history_path)?;
                ensure_free(&history, &profile.name)?;
                history
                    .add_sqlite_profile(&profile)
                    .map_err(|error| profile_error(&error))?;
                Ok(sqlite_connection(profile))
            })
            .await
        }
        Validated::Server(server) => add_server(history_path, keychain, *server).await,
    }
}

pub async fn test_connection<K>(
    history_path: PathBuf,
    keychain: K,
    name: String,
) -> Result<TestReport, BridgeError>
where
    K: CredentialStore + Send + 'static,
{
    if !is_valid_profile_name(&name) {
        return Err(BridgeError::invalid("name"));
    }
    let (config, password, runner) = {
        let history_path = history_path.clone();
        let name = name.clone();
        blocking(move || {
            let history = History::open(&history_path)?;
            let Some(profile) = history.get_profile(&name)? else {
                return Err(if history.get_sqlite_profile(&name)?.is_some() {
                    BridgeError::invalid("engine")
                } else {
                    not_found()
                });
            };
            let config = stored_config(&profile)?;
            let password = stored_password(&profile, &keychain)?;
            let runner = runner_choice(&history, &history_path)?;
            Ok((config, password, runner))
        })
        .await?
    };
    let report = connection::check(&config, &password, runner)
        .await
        .map_err(|error| BridgeError::from(&error))?;
    drop(password);
    blocking(move || {
        History::open(&history_path)?.mark_profile_validated(&name)?;
        Ok(())
    })
    .await?;
    Ok(TestReport::from(report))
}

pub async fn remove<K>(history_path: PathBuf, keychain: K, name: String) -> Result<(), BridgeError>
where
    K: CredentialStore + Send + 'static,
{
    if !is_valid_profile_name(&name) {
        return Err(BridgeError::invalid("name"));
    }
    blocking(move || {
        let history = History::open(&history_path)?;
        if history.remove_sqlite_profile(&name)? {
            return Ok(());
        }
        let Some(profile) = history.get_profile(&name)? else {
            return Err(not_found());
        };
        history.remove_profile(&name)?;
        if profile.keyring {
            secret(keychain.delete(&name))?;
        }
        Ok(())
    })
    .await
}

async fn add_server<K>(
    history_path: PathBuf,
    keychain: K,
    server: NewServer,
) -> Result<Connection, BridgeError>
where
    K: CredentialStore + Clone + Send + 'static,
{
    let NewServer {
        profile,
        config,
        password,
        test,
    } = server;
    let (password, runner) = {
        let history_path = history_path.clone();
        let keychain = keychain.clone();
        let name = profile.name.clone();
        blocking(move || {
            let history = History::open(&history_path)?;
            ensure_free(&history, &name)?;
            let runner = runner_choice(&history, &history_path)?;
            secret(keychain.set(&name, &password))?;
            Ok((password, runner))
        })
        .await?
    };
    if test {
        let checked = connection::check(&config, &password, runner).await;
        if let Err(error) = checked {
            let keychain = keychain.clone();
            let name = profile.name.clone();
            let _ = blocking(move || {
                let _ = keychain.delete(&name);
                Ok(())
            })
            .await;
            return Err(BridgeError::from(&error));
        }
    }
    drop(password);
    blocking(move || {
        let history = History::open(&history_path)?;
        if let Err(error) = history.add_profile(&profile) {
            let _ = keychain.delete(&profile.name);
            return Err(profile_error(&error));
        }
        if test {
            history.mark_profile_validated(&profile.name)?;
        }
        server_connection(profile, test)
    })
    .await
}

pub(super) async fn blocking<T, F>(task: F) -> Result<T, BridgeError>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, BridgeError> + Send + 'static,
{
    tokio::task::spawn_blocking(task)
        .await
        .map_err(|_| BridgeError::internal())?
}

fn validate(input: NewConnection) -> Result<Validated, BridgeError> {
    let NewConnection {
        name,
        engine,
        host,
        port,
        database,
        user,
        tls,
        auth_database,
        password,
        path,
        test,
    } = input;
    if !is_valid_profile_name(&name) {
        return Err(BridgeError::invalid("name"));
    }
    if engine == Engine::Sqlite {
        if host.is_some()
            || port.is_some()
            || database.is_some()
            || user.is_some()
            || tls.is_some()
            || auth_database.is_some()
            || password.is_some()
            || test
        {
            return Err(BridgeError::invalid("engine"));
        }
        let path = path.ok_or_else(|| BridgeError::invalid("path"))?;
        if !is_database_file(&path) {
            return Err(BridgeError::invalid("path"));
        }
        return Ok(Validated::Sqlite(SqliteProfile { name, path }));
    }
    if path.is_some() {
        return Err(BridgeError::invalid("path"));
    }
    if engine != Engine::Mongodb && auth_database.is_some() {
        return Err(BridgeError::invalid("authDatabase"));
    }
    let host = host.ok_or_else(|| BridgeError::invalid("host"))?;
    let host = host.trim().to_owned();
    let port = port.unwrap_or(default_port(engine));
    let database = database.ok_or_else(|| BridgeError::invalid("database"))?;
    let user = user.ok_or_else(|| BridgeError::invalid("user"))?;
    let tls = tls.unwrap_or(Tls::Auto);
    let password = password
        .and_then(SecretText::into_password)
        .ok_or_else(|| BridgeError::invalid("password"))?;
    let config = server_config(
        engine,
        &host,
        port,
        &database,
        &user,
        tls,
        auth_database.as_deref(),
    )?;
    Ok(Validated::Server(Box::new(NewServer {
        profile: ConnectionProfile {
            name,
            engine: engine.as_profile().to_owned(),
            host,
            port,
            database_name: database,
            username: user,
            tls: tls.as_str().to_owned(),
            auth_database,
            password_file: None,
            keyring: true,
        },
        config,
        password,
        test,
    })))
}

fn is_database_file(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= MAX_PATH_BYTES
        && !path.contains('\0')
        && Path::new(path).is_absolute()
        && Path::new(path).is_file()
}

const fn default_port(engine: Engine) -> u16 {
    match engine {
        Engine::Mysql | Engine::Mariadb => MYSQL_PORT,
        Engine::Mongodb => MONGO_PORT,
        Engine::Postgres | Engine::Sqlite => POSTGRES_PORT,
    }
}

fn server_config(
    engine: Engine,
    host: &str,
    port: u16,
    database: &str,
    user: &str,
    tls: Tls,
    auth_database: Option<&str>,
) -> Result<ServerConfig, BridgeError> {
    let mode = tls.mode();
    let config = match engine {
        Engine::Postgres => PostgresConnectionConfig::new(host, port, database, user, mode)
            .map(ServerConfig::Postgres),
        Engine::Mysql => MysqlConnectionConfig::new(host, port, database, user, mode)
            .map(|config| ServerConfig::Mysql(Flavor::Mysql, config)),
        Engine::Mariadb => MysqlConnectionConfig::new(host, port, database, user, mode)
            .map(|config| ServerConfig::Mysql(Flavor::Mariadb, config)),
        Engine::Mongodb => MongoConnectionConfig::new(
            host,
            port,
            database,
            user,
            auth_database.unwrap_or(DEFAULT_AUTH_DATABASE),
            mode,
        )
        .map(ServerConfig::Mongo),
        Engine::Sqlite => return Err(BridgeError::invalid("engine")),
    };
    config.map_err(|error| config_error(&error))
}

fn config_error(error: &ConfigError) -> BridgeError {
    let field = match error {
        ConfigError::EmptyHost | ConfigError::InvalidHost | ConfigError::MultipleHosts => "host",
        ConfigError::InvalidPort => "port",
        ConfigError::PlainTlsForRemoteHost { .. } => "tls",
        ConfigError::ReservedDatabase { .. } => "database",
        ConfigError::EmptyField { field }
        | ConfigError::FieldTooLong { field, .. }
        | ConfigError::InvalidName { field }
        | ConfigError::InvalidMongoName { field } => match *field {
            "usuário" => "user",
            "auth-database" => "authDatabase",
            _ => "database",
        },
    };
    BridgeError::invalid(field)
}

pub(super) fn stored_config(profile: &ConnectionProfile) -> Result<ServerConfig, BridgeError> {
    server_config(
        Engine::parse(&profile.engine)?,
        &profile.host,
        profile.port,
        &profile.database_name,
        &profile.username,
        Tls::parse(&profile.tls)?,
        profile.auth_database.as_deref(),
    )
}

pub(super) fn stored_password(
    profile: &ConnectionProfile,
    keychain: &dyn CredentialStore,
) -> Result<Password, BridgeError> {
    if profile.keyring {
        let (password, _) = secret(read_keyring(keychain, &profile.name))?;
        return Ok(password);
    }
    match &profile.password_file {
        Some(file) => secret(read_password_file(Path::new(file))),
        None => Err(BridgeError::invalid("password")),
    }
}

pub(super) fn runner_choice(
    history: &History,
    history_path: &Path,
) -> Result<RunnerChoice, BridgeError> {
    Ok(settings(history, history_path)?.runner.choice())
}

fn ensure_free(history: &History, name: &str) -> Result<(), BridgeError> {
    if history.get_profile(name)?.is_some() || history.get_sqlite_profile(name)?.is_some() {
        return Err(name_taken());
    }
    Ok(())
}

fn profile_error(error: &HistoryError) -> BridgeError {
    match error {
        HistoryError::ProfileExists(_) => name_taken(),
        _ => BridgeError::internal(),
    }
}

fn name_taken() -> BridgeError {
    BridgeError::invalid("name").with_param("reason", "exists")
}

pub(super) fn not_found() -> BridgeError {
    BridgeError::invalid("name").with_param("reason", "missing")
}

pub(super) fn secret<T>(result: Result<T, SecretError>) -> Result<T, BridgeError> {
    result.map_err(|error| BridgeError::from(&OperationError::secret(&error)))
}

fn server_connection(
    profile: ConnectionProfile,
    validated: bool,
) -> Result<Connection, BridgeError> {
    Ok(Connection::Server(ServerConnection {
        engine: Engine::parse(&profile.engine)?,
        tls: Tls::parse(&profile.tls)?,
        name: profile.name,
        host: profile.host,
        port: profile.port,
        database: profile.database_name,
        user: profile.username,
        auth_database: profile.auth_database,
        validated,
    }))
}

fn sqlite_connection(profile: SqliteProfile) -> Connection {
    Connection::Sqlite(SqliteConnection {
        name: profile.name,
        engine: Engine::Sqlite,
        path: profile.path,
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use database_backup_history::DATABASE_FILE;
    use keyring_core::mock;
    use serde_json::{Value, json};
    use tempfile::TempDir;

    use super::*;
    use crate::keychain::Keychain;

    const CONTRACT: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../apps/desktop/src/app/core/tauri/contract"
    );
    const SECRET: &str = "s3nh@-da-conexao";

    fn fixture(name: &str) -> Value {
        let path = format!("{CONTRACT}/{name}");
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap()
    }

    fn input(value: Value) -> NewConnection {
        serde_json::from_value(value).unwrap()
    }

    fn json_of<T: Serialize>(value: &T) -> Value {
        serde_json::to_value(value).unwrap()
    }

    fn setup() -> (TempDir, PathBuf, Keychain) {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join(DATABASE_FILE);
        History::open(&path).unwrap();
        let store: Arc<keyring_core::CredentialStore> = mock::Store::new().unwrap();
        (dir, path, Keychain::with_store(store))
    }

    fn server_input(name: &str) -> NewConnection {
        input(json!({
            "name": name,
            "engine": "postgresql",
            "host": "localhost",
            "port": 5432,
            "database": "app",
            "user": "backup",
            "tls": "auto",
            "password": SECRET,
            "test": false
        }))
    }

    fn sqlite_input(name: &str, path: &str) -> NewConnection {
        input(json!({
            "name": name,
            "engine": "sqlite",
            "path": path,
            "test": false
        }))
    }

    fn profile(name: &str, engine: &str) -> ConnectionProfile {
        let mongo = engine == "mongodb";
        let (database, user) = if mongo {
            ("eventos", "admin")
        } else {
            ("my_database", "postgres")
        };
        ConnectionProfile {
            name: name.to_owned(),
            engine: engine.to_owned(),
            host: "localhost".to_owned(),
            port: if mongo { 27017 } else { 5432 },
            database_name: database.to_owned(),
            username: user.to_owned(),
            tls: "auto".to_owned(),
            auth_database: mongo.then(|| "admin".to_owned()),
            password_file: None,
            keyring: true,
        }
    }

    #[test]
    fn connections_and_capabilities_match_the_angular_contract() {
        let (_dir, path, _) = setup();
        let history = History::open(&path).unwrap();
        let postgres = profile("development", "postgres");
        history.add_profile(&postgres).unwrap();
        let mongo = profile("eventos", "mongodb");
        history.add_profile(&mongo).unwrap();
        history.mark_profile_validated("development").unwrap();
        let file = SqliteProfile {
            name: "app-local".to_owned(),
            path: "/home/user/dados/app.sqlite3".to_owned(),
        };
        history.add_sqlite_profile(&file).unwrap();

        let connections = list(&history).unwrap();
        assert_eq!(json_of(&connections), fixture("connections.json"));
        assert_eq!(json_of(&capabilities()), fixture("capabilities.json"));
        let report = TestReport {
            server_version: "16.4".to_owned(),
            tools: "pg_dump / pg_restore".to_owned(),
            tool_version: "16.4".to_owned(),
            runner: ToolRunner::Native,
        };
        assert_eq!(json_of(&report), fixture("connection-test.json"));
    }

    #[test]
    fn the_new_connection_sent_by_the_interface_is_accepted() {
        let sent = input(fixture("new-connection.json"));
        assert!(matches!(validate(sent), Ok(Validated::Server(_))));
        assert!(!format!("{:?}", server_input("dev")).contains(SECRET));
    }

    #[tokio::test]
    async fn saving_without_test_keeps_the_password_only_in_the_keychain() {
        let (_dir, path, keychain) = setup();

        let saved = add(path.clone(), keychain.clone(), server_input("prod")).await;

        let Ok(Connection::Server(server)) = saved else {
            panic!("conexão de servidor esperada");
        };
        assert!(!server.validated);
        assert!(!json_of(&server).to_string().contains(SECRET));
        let (password, _) = read_keyring(&keychain, "prod").unwrap();
        assert_eq!(password.expose(), SECRET);
        let history = History::open(&path).unwrap();
        let stored = history.get_profile("prod").unwrap().unwrap();
        assert!(stored.keyring);
        assert_eq!(stored.password_file, None);

        let duplicate = add(path.clone(), keychain.clone(), server_input("prod")).await;
        let expected = json!({
            "code": "invalid_input",
            "params": { "field": "name", "reason": "exists" }
        });
        assert_eq!(json_of(&duplicate.unwrap_err()), expected);

        let name = || "prod".to_owned();
        remove(path.clone(), keychain.clone(), name())
            .await
            .unwrap();
        assert!(keychain.get("prod").unwrap().is_none());
        assert!(history.get_profile("prod").unwrap().is_none());
        let missing = remove(path, keychain, name()).await.unwrap_err();
        assert_eq!(json_of(&missing)["params"]["reason"], "missing");
    }

    #[tokio::test]
    async fn sqlite_connections_point_to_an_existing_absolute_file() {
        let (dir, path, keychain) = setup();
        let file = dir.path().join("app.sqlite3");
        std::fs::write(&file, b"").unwrap();

        for bad in ["app.sqlite3", "/nao/existe.sqlite3", ""] {
            let saved = add(path.clone(), keychain.clone(), sqlite_input("local", bad)).await;
            assert_eq!(json_of(&saved.unwrap_err())["params"]["field"], "path");
        }
        let file = file.to_str().unwrap().to_owned();
        let sent = sqlite_input("local", &file);
        let saved = add(path.clone(), keychain.clone(), sent).await.unwrap();
        let expected = json!({ "name": "local", "engine": "sqlite", "path": file });
        assert_eq!(json_of(&saved), expected);

        let tested = test_connection(path.clone(), keychain.clone(), "local".to_owned()).await;
        assert_eq!(json_of(&tested.unwrap_err())["params"]["field"], "engine");
        remove(path.clone(), keychain, "local".to_owned())
            .await
            .unwrap();
        let history = History::open(&path).unwrap();
        assert!(history.list_sqlite_profiles().unwrap().is_empty());
    }

    #[test]
    fn invalid_fields_are_reported_by_name_without_the_password() {
        let cases = [
            (json!({ "name": "-bad" }), "name"),
            (json!({ "host": "" }), "host"),
            (json!({ "host": "db.example.org", "tls": "disable" }), "tls"),
            (json!({ "database": "" }), "database"),
            (json!({ "user": "" }), "user"),
            (json!({ "password": "" }), "password"),
            (json!({ "authDatabase": "admin" }), "authDatabase"),
            (json!({ "path": "/tmp/app.sqlite3" }), "path"),
        ];
        for (changes, field) in cases {
            let mut sent = json!({
                "name": "dev",
                "engine": "postgresql",
                "host": "localhost",
                "database": "app",
                "user": "backup",
                "password": SECRET,
                "test": true
            });
            for (key, value) in changes.as_object().unwrap() {
                sent[key] = value.clone();
            }
            let Err(error) = validate(input(sent)) else {
                panic!("{field} deveria ser recusado");
            };
            let error = json_of(&error).to_string();
            let expected = format!("\"field\":\"{field}\"");
            assert!(error.contains(&expected), "{error}");
            assert!(!error.contains(SECRET));
        }
    }
}
