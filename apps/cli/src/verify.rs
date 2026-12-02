use std::path::PathBuf;
use std::process::ExitCode;

use clap::Args;
use database_backup_core::{DatabaseEngine, Operation};
use database_backup_history::History;
use database_backup_operations::archive::{detect_engine, verify_checksum};
use database_backup_operations::verification::structure;
use database_backup_storage::{Compression, check_restore_source};
use serde::Serialize;
use tracing::{info, warn};

use crate::output::{fail, success};
use crate::{RunnerArg, describe, exit, fail_with};

#[derive(Debug, Args)]
pub struct VerifyArgs {
    #[arg(
        value_name = "ARQUIVO",
        required_unless_present = "file",
        conflicts_with = "file",
        help = "Arquivo gerado pelo backup (.dump, .sql, .archive ou .sqlite3)"
    )]
    path: Option<PathBuf>,
    #[arg(
        short,
        long,
        value_name = "ARQUIVO",
        help = "O mesmo que o ARQUIVO posicional"
    )]
    file: Option<PathBuf>,
    #[arg(
        long,
        value_enum,
        help = "auto (padrão): pg_restore nativo se compatível, senão Docker (só PostgreSQL)"
    )]
    runner: Option<RunnerArg>,
    #[arg(
        long,
        help = "Aceita arquivos sem checksum conhecido (.meta.json ou histórico)"
    )]
    allow_unverified: bool,
    #[arg(
        short,
        long,
        value_name = "ARQUIVO",
        help = "Chave privada age (dbu key generate) de um backup criptografado"
    )]
    identity: Option<PathBuf>,
}

#[derive(Serialize)]
struct VerifyResult {
    file: String,
    sha256: String,
    checksum_verified: bool,
    database: Option<String>,
    objects: usize,
    tables: usize,
    dumped_from: Option<String>,
    dumped_by: Option<String>,
    manifest_version: Option<u32>,
    engine: Option<String>,
    created_at: Option<String>,
    tool_version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    compression: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    encryption: Option<&'static str>,
}

pub async fn run(args: VerifyArgs) -> ExitCode {
    let given = args.path.or(args.file).unwrap_or_default();
    let file = match std::path::absolute(&given) {
        Ok(path) => path,
        Err(error) => return fail(exit::INVALID_ARCHIVE, &error.to_string()),
    };
    if let Err(error) = check_restore_source(&file).await {
        return fail(exit::INVALID_ARCHIVE, &describe(&error));
    }
    let opened = match crate::sealing::open(&file, args.identity.as_deref(), "backup.verify").await
    {
        Ok(opened) => opened,
        Err(code) => return code,
    };
    let readable = opened.path();
    let engine = match detect_engine(readable).await {
        Ok(engine) => engine.unwrap_or(DatabaseEngine::Postgres),
        Err(error) => return fail(exit::INVALID_ARCHIVE, error.message()),
    };
    if args.runner.is_some() && engine != DatabaseEngine::Postgres {
        return fail(
            exit::INVALID_INPUT,
            &format!(
                "--runner só vale no verify de backups PostgreSQL; o verify de {} usa {}",
                engine.display_name(),
                engine.capability(Operation::Verify).note
            ),
        );
    }
    let history = match History::default_path().and_then(|path| History::open(&path)) {
        Ok(history) => history,
        Err(error) => return fail(exit::FAILURE, &describe(&error)),
    };
    let verified =
        match verify_checksum(readable, &file, &history, args.allow_unverified, engine).await {
            Ok(verified) => verified,
            Err(error) => return fail(exit::INVALID_ARCHIVE, error.message()),
        };
    if !verified.matched_reference {
        warn!(
            operation = "backup.verify",
            "checksum não verificado (--allow-unverified); só a estrutura do arquivo será conferida"
        );
    }
    let runner = args.runner.unwrap_or(RunnerArg::Auto).into();
    let structure = match structure(engine, readable, &verified, runner).await {
        Ok(structure) => structure,
        Err(error) => return fail_with(&error),
    };

    info!(
        operation = "backup.verify",
        engine = engine.as_str(),
        status = "succeeded",
        checksum_verified = verified.matched_reference,
        objects = structure.objects,
        "backup verificado"
    );
    let checksum = if verified.matched_reference {
        "checksum conferido"
    } else {
        "checksum NÃO verificado"
    };
    let unit = match engine {
        DatabaseEngine::Mongodb => "coleções",
        _ => "tabelas",
    };
    let encoded = opened.encoded_manifest();
    let sha256 = encoded.map_or_else(|| verified.sha256.clone(), |m| m.sha256.clone());
    let compression = encoded.and_then(|m| m.compression).map(Compression::as_str);
    let encryption = encoded
        .and_then(|m| m.encryption)
        .map(|encryption| encryption.as_str());
    let mut text = format!(
        "Backup {} válido: {} ({} objetos, {} {unit}; {checksum}; sha256 {}…)",
        engine.display_name(),
        file.display(),
        structure.objects,
        structure.tables,
        &sha256[..12]
    );
    if encoded.is_some() {
        let layers: Vec<&str> = [compression, encryption].into_iter().flatten().collect();
        text.push_str(&format!(
            "\nConteúdo aberto ({}) e conferido com o checksum do manifesto",
            layers.join(" + ")
        ));
    }
    let manifest = encoded.or(verified.manifest.as_ref());
    if let Some(manifest) = manifest {
        text.push_str(&format!(
            "\nManifesto v{}: {} {}, criado em {} por {} {}",
            manifest.manifest_version,
            manifest.engine,
            manifest.database,
            manifest.created_at,
            manifest.tool.name,
            manifest.tool.version
        ));
    }
    success(
        &VerifyResult {
            file: file.display().to_string(),
            sha256,
            checksum_verified: verified.matched_reference,
            database: structure
                .database
                .or_else(|| manifest.map(|m| m.database.clone())),
            objects: structure.objects,
            tables: structure.tables,
            dumped_from: structure.dumped_from,
            dumped_by: structure.dumped_by,
            manifest_version: manifest.map(|m| m.manifest_version),
            engine: Some(engine.as_str().to_owned()),
            created_at: manifest.map(|m| m.created_at.clone()),
            tool_version: manifest.map(|m| m.tool.version.clone()),
            compression,
            encryption,
        },
        &text,
    )
}
