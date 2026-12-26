use std::path::Path;

use database_backup_adapters::postgres::{PgTools, RunnerChoice};
use database_backup_core::DatabaseEngine;

use crate::archive::{VerifiedSource, read_archive};
use crate::{ErrorCode, OperationError, mongo, mysql, sqlite};

const UNKNOWN_SOURCE_VERSION: &str = "versão do PostgreSQL de origem desconhecida (sem .meta.json nem registro no histórico); não é possível escolher o pg_restore";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Structure {
    pub database: Option<String>,
    pub objects: usize,
    pub tables: usize,
    pub dumped_from: Option<String>,
    pub dumped_by: Option<String>,
}

pub async fn structure(
    engine: DatabaseEngine,
    file: &Path,
    verified: &VerifiedSource,
    runner: RunnerChoice,
) -> Result<Structure, OperationError> {
    match engine {
        DatabaseEngine::Sqlite => sqlite_structure(file).await,
        DatabaseEngine::Mysql | DatabaseEngine::Mariadb => mysql_structure(file, engine).await,
        DatabaseEngine::Mongodb => mongo_structure(file).await,
        DatabaseEngine::Postgres => postgres_structure(file, verified, runner).await,
    }
}

fn corrupted(error: &OperationError) -> OperationError {
    OperationError::new(ErrorCode::BackupCorrupted, error.message())
}

async fn sqlite_structure(file: &Path) -> Result<Structure, OperationError> {
    let info = sqlite::inspect(file)
        .await
        .map_err(|error| corrupted(&error))?;
    Ok(Structure {
        database: None,
        objects: info.objects,
        tables: info.tables,
        dumped_from: None,
        dumped_by: None,
    })
}

async fn mysql_structure(file: &Path, engine: DatabaseEngine) -> Result<Structure, OperationError> {
    let dump = mysql::inspect(file)
        .await
        .map_err(|error| corrupted(&error))?;
    if mysql::engine(dump.flavor) != engine {
        return Err(OperationError::new(
            ErrorCode::EngineMismatch,
            format!(
                "o arquivo é um dump do {}, mas o manifesto diz {}",
                dump.flavor,
                engine.display_name()
            ),
        ));
    }
    Ok(Structure {
        objects: dump.objects(),
        tables: dump.tables,
        dumped_from: dump.dumped_from.map(|v| v.to_string()),
        dumped_by: dump.dumped_by.map(|v| v.to_string()),
        database: dump.database,
    })
}

async fn mongo_structure(file: &Path) -> Result<Structure, OperationError> {
    let archive = mongo::inspect(file)
        .await
        .map_err(|error| corrupted(&error))?;
    Ok(Structure {
        objects: archive.objects(),
        tables: archive.collections(),
        dumped_from: archive.server_version,
        dumped_by: archive.tool_version,
        database: Some(archive.database),
    })
}

async fn postgres_structure(
    file: &Path,
    verified: &VerifiedSource,
    runner: RunnerChoice,
) -> Result<Structure, OperationError> {
    let Some(source_version) = verified.source_version else {
        return Err(OperationError::new(
            ErrorCode::BackupIncompatible,
            UNKNOWN_SOURCE_VERSION,
        ));
    };
    let tools = PgTools::detect(runner, source_version)
        .await
        .map_err(|error| OperationError::new(ErrorCode::ToolUnavailable, error.to_string()))?;
    let archive = read_archive(&tools, file)
        .await
        .map_err(|error| corrupted(&error))?;
    Ok(Structure {
        database: archive.database,
        objects: archive.entries,
        tables: archive.tables,
        dumped_from: archive.dumped_from.map(|v| v.to_string()),
        dumped_by: archive.dumped_by.map(|v| v.to_string()),
    })
}
