use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use database_backup_history::History;
use database_backup_storage::{
    Compression, Identities, StorageError, StoredMetadata, WorkDir, open_encoded, read_metadata,
};
use tokio::io::AsyncReadExt;
use tracing::{info, warn};

use crate::{Cancellation, ErrorCode, OperationError};

const AGE_MAGIC: &[u8] = b"age-encryption.org/";
const AGE_ARMOR_MAGIC: &[u8] = b"-----BEGIN AGE ENCRYPTED FILE-----";
const ZSTD_MAGIC: &[u8] = &[0x28, 0xb5, 0x2f, 0xfd];
const MISSING_MANIFEST: &str = "o arquivo parece comprimido (zstd) ou criptografado (age), mas não tem o manifesto .meta.json; abra-o com age -d e zstd -d e verifique o resultado com --allow-unverified";

pub struct OpenedBackup {
    path: PathBuf,
    manifest: Option<StoredMetadata>,
    _work: Option<WorkDir>,
}

impl OpenedBackup {
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    #[must_use]
    pub fn encoded_manifest(&self) -> Option<&StoredMetadata> {
        self.manifest.as_ref()
    }
}

pub async fn open_backup(
    file: &Path,
    identity: Option<&Path>,
    operation: &'static str,
    cancellation: &Cancellation,
) -> Result<OpenedBackup, OperationError> {
    let manifest = read_metadata(file)
        .await
        .map_err(|error| OperationError::from_source(ErrorCode::BackupCorrupted, &error))?;
    let Some(manifest) = manifest.filter(|manifest| manifest.content.is_some()) else {
        if looks_encoded(file).await {
            return Err(OperationError::new(
                ErrorCode::BackupIncompatible,
                MISSING_MANIFEST,
            ));
        }
        if identity.is_some() {
            warn!(
                operation,
                "--identity ignorado: o backup não é criptografado"
            );
        }
        return Ok(OpenedBackup {
            path: file.to_owned(),
            manifest: None,
            _work: None,
        });
    };
    let identities = match (manifest.encryption, identity) {
        (Some(_), Some(path)) => Some(read_identities(path)?),
        (Some(_), None) => {
            return Err(OperationError::from_source(
                ErrorCode::InvalidInput,
                &StorageError::MissingIdentity,
            ));
        }
        (None, Some(_)) => {
            warn!(
                operation,
                "--identity ignorado: o backup não é criptografado"
            );
            None
        }
        (None, None) => None,
    };
    let base = History::default_path()
        .map(|path| {
            path.parent()
                .map_or_else(|| PathBuf::from("work"), |dir| dir.join("work"))
        })
        .map_err(|error| OperationError::internal(&error))?;
    let work = WorkDir::create(&base).map_err(|error| OperationError::internal(&error))?;
    let cancel = Arc::new(AtomicBool::new(false));
    let opened = {
        let opening = open_encoded(file, &manifest, identities, &work, Arc::clone(&cancel));
        tokio::pin!(opening);
        tokio::select! {
            result = &mut opening => result,
            () = cancellation.canceled() => {
                cancel.store(true, Ordering::Relaxed);
                opening.await
            }
        }
    };
    let path = opened.map_err(|error| {
        let code = match error {
            StorageError::Canceled => ErrorCode::Canceled,
            StorageError::MissingIdentity => ErrorCode::InvalidInput,
            StorageError::WrongIdentity => ErrorCode::AgeKeyMismatch,
            StorageError::Io { .. } => ErrorCode::Internal,
            _ => ErrorCode::BackupCorrupted,
        };
        OperationError::from_source(code, &error)
    })?;
    info!(
        operation,
        compression = manifest.compression.map(Compression::as_str),
        encryption = manifest.encryption.map(|encryption| encryption.as_str()),
        "backup aberto num diretório temporário privado"
    );
    Ok(OpenedBackup {
        path,
        manifest: Some(manifest),
        _work: Some(work),
    })
}

fn read_identities(path: &Path) -> Result<Identities, OperationError> {
    Identities::read_file(path)
        .map_err(|error| OperationError::from_source(ErrorCode::InvalidInput, &error))
}

async fn looks_encoded(file: &Path) -> bool {
    let Ok(opened) = tokio::fs::File::open(file).await else {
        return false;
    };
    let mut head = Vec::with_capacity(AGE_ARMOR_MAGIC.len());
    if opened
        .take(AGE_ARMOR_MAGIC.len() as u64)
        .read_to_end(&mut head)
        .await
        .is_err()
    {
        return false;
    }
    [AGE_MAGIC, AGE_ARMOR_MAGIC, ZSTD_MAGIC]
        .iter()
        .any(|magic| head.starts_with(magic))
}
