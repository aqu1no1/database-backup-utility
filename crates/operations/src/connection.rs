use database_backup_adapters::mongo::MongoTools;
use database_backup_adapters::mysql::{Flavor, MysqlTools};
use database_backup_adapters::postgres::{RunnerChoice, RunnerKind, Timeouts, test_connection};
use database_backup_core::{
    DatabaseEngine, MongoConnectionConfig, MysqlConnectionConfig, Password,
    PostgresConnectionConfig,
};

use crate::{ErrorCode, OperationError, mongo, mysql, postgres};

#[derive(Debug, Clone)]
pub enum ServerConfig {
    Postgres(PostgresConnectionConfig),
    Mysql(Flavor, MysqlConnectionConfig),
    Mongo(MongoConnectionConfig),
}

impl ServerConfig {
    #[must_use]
    pub fn engine(&self) -> DatabaseEngine {
        match self {
            Self::Postgres(_) => DatabaseEngine::Postgres,
            Self::Mysql(flavor, _) => mysql::engine(*flavor),
            Self::Mongo(_) => DatabaseEngine::Mongodb,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectionReport {
    pub engine: DatabaseEngine,
    pub server_version: String,
    pub tools: String,
    pub tool_version: String,
    pub runner: RunnerKind,
}

pub async fn check(
    server: &ServerConfig,
    password: &Password,
    runner: RunnerChoice,
) -> Result<ConnectionReport, OperationError> {
    match server {
        ServerConfig::Postgres(config) => {
            let info = test_connection(config, password, Timeouts::default())
                .await
                .map_err(|error| OperationError::connection(&error))?;
            let tools = postgres::detect_tools(runner, &info.server_version).await?;
            Ok(ConnectionReport {
                engine: DatabaseEngine::Postgres,
                server_version: info.server_version,
                tools: "pg_dump / pg_restore".to_owned(),
                tool_version: tools.version().to_string(),
                runner: tools.kind(),
            })
        }
        ServerConfig::Mysql(flavor, config) => {
            let server = mysql::connect_server(*flavor, config, password).await?;
            let tools = MysqlTools::detect_flavor(*flavor, runner, server.version)
                .await
                .map_err(|error| {
                    OperationError::new(ErrorCode::ToolUnavailable, error.to_string())
                })?;
            Ok(ConnectionReport {
                engine: mysql::engine(*flavor),
                server_version: server.info.server_version,
                tools: format!("{} / {}", flavor.dump_tool(), flavor.client_tool()),
                tool_version: tools.version().to_string(),
                runner: tools.kind(),
            })
        }
        ServerConfig::Mongo(config) => {
            let server = mongo::connect_server(config, password, true).await?;
            let tools = MongoTools::detect(runner, server.version)
                .await
                .map_err(|error| {
                    OperationError::new(ErrorCode::ToolUnavailable, error.to_string())
                })?;
            Ok(ConnectionReport {
                engine: DatabaseEngine::Mongodb,
                server_version: server.server_version,
                tools: "mongodump / mongorestore".to_owned(),
                tool_version: tools.version().to_string(),
                runner: tools.kind(),
            })
        }
    }
}
