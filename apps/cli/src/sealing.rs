use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::Args;
use database_backup_core::DatabaseEngine;
use database_backup_operations::sealing::{OpenedBackup, open_backup};
use database_backup_storage::{Compression, Encoding, Recipients, StoredArtifact};
use tracing::info;

use crate::output::fail;
use crate::{describe, exit};

#[derive(Debug, Default, Clone, Args)]
pub struct EncodingArgs {
    #[arg(
        long,
        help = "Comprime com zstd quando o formato do SGBD não é comprimido (o custom do pg_dump já é)"
    )]
    pub(crate) compress: bool,
    #[arg(
        long = "recipient",
        value_name = "CHAVE_PUBLICA",
        help = "Criptografa com age para esta chave pública (age1...); repita para mais de uma"
    )]
    pub(crate) recipients: Vec<String>,
    #[arg(
        long,
        value_name = "ARQUIVO",
        help = "Arquivo com chaves públicas age, uma por linha (# comenta)"
    )]
    pub(crate) recipients_file: Vec<PathBuf>,
}

impl EncodingArgs {
    pub fn resolve(&self, engine: DatabaseEngine) -> Result<Encoding, ExitCode> {
        let compression = match (self.compress, engine) {
            (false, _) => None,
            (true, DatabaseEngine::Postgres) => {
                info!(
                    operation = "backup.run",
                    "o formato custom do pg_dump já é comprimido; o zstd não é aplicado de novo"
                );
                None
            }
            (true, _) => Some(Compression::Zstd),
        };
        let mut recipients = Recipients::default();
        for key in &self.recipients {
            recipients
                .add_key(key)
                .map_err(|error| fail(exit::INVALID_INPUT, &describe(&error)))?;
        }
        for path in &self.recipients_file {
            recipients
                .add_file(path)
                .map_err(|error| fail(exit::INVALID_INPUT, &describe(&error)))?;
        }
        Ok(Encoding::new(compression, recipients))
    }
}

#[must_use]
pub fn summary(artifact: &StoredArtifact) -> Option<String> {
    let encoding = artifact.encoding.as_ref()?;
    let mut parts = Vec::new();
    if let Some(compression) = encoding.compression {
        parts.push(format!("comprimido com {}", compression.as_str()));
    }
    if let Some(encryption) = encoding.encryption {
        parts.push(format!("criptografado com {}", encryption.as_str()));
    }
    Some(format!(
        "{}; conteúdo original de {}",
        parts.join(", "),
        crate::backup::human_size(encoding.content.size_bytes)
    ))
}

#[must_use]
pub fn compression_name(artifact: &StoredArtifact) -> Option<&'static str> {
    artifact
        .encoding
        .as_ref()
        .and_then(|encoding| encoding.compression)
        .map(Compression::as_str)
}

#[must_use]
pub fn encryption_name(artifact: &StoredArtifact) -> Option<&'static str> {
    artifact
        .encoding
        .as_ref()
        .and_then(|encoding| encoding.encryption)
        .map(|encryption| encryption.as_str())
}

pub async fn open(
    file: &Path,
    identity: Option<&Path>,
    operation: &'static str,
) -> Result<OpenedBackup, ExitCode> {
    open_backup(file, identity, operation, &crate::interrupt())
        .await
        .map_err(|error| crate::fail_with(&error))
}
