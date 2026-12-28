mod encoding;
mod remote;

use std::fmt::Write as _;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;
use time::OffsetDateTime;
use time::macros::format_description;
use tokio::fs::{self, File, OpenOptions};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};

pub use encoding::{
    ArtifactEncoding, Compression, Encoding, Encryption, Identities, MAX_KEY_FILE_BYTES,
    Recipients, StoredContent, WorkDir, generate_identity,
};
pub use remote::{
    RemoteBackup, RemoteError, RemoteListing, RemoteStore, Retention, S3Config, expired,
};

const BUFFER_SIZE: usize = 64 * 1024;
const PARTIAL_SUFFIX: &str = ".partial";
pub const METADATA_SUFFIX: &str = ".meta.json";
pub const MANIFEST_VERSION: u32 = 2;
pub const ENCODED_MANIFEST_VERSION: u32 = 3;
pub const ORPHAN_MIN_AGE: Duration = Duration::from_secs(10 * 60);
const SUPPORTED_MANIFEST_VERSIONS: [u32; 3] = [1, 2, 3];

#[derive(Debug, Error)]
pub enum StorageError {
    #[error("falha de E/S em {path}")]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("já existe um arquivo em {0}")]
    AlreadyExists(PathBuf),
    #[error("falha ao ler o stream do backup")]
    Read(#[source] io::Error),
    #[error("falha ao gerar os metadados do backup")]
    Metadata(#[source] serde_json::Error),
    #[error("arquivo de backup não encontrado: {0}")]
    SourceNotFound(PathBuf),
    #[error("arquivo recusado ({reason}): {path}")]
    UnsafeSource { path: PathBuf, reason: &'static str },
    #[error("{}", unsupported_manifest(*.found))]
    UnsupportedManifest { found: Option<u32> },
    #[error("o manifesto v3 não descreve o conteúdo comprimido ou criptografado ({0})")]
    InvalidEncodedManifest(&'static str),
    #[error("chave pública age inválida: {0}")]
    InvalidRecipient(String),
    #[error("arquivo de chave não encontrado: {0}")]
    KeyFileNotFound(PathBuf),
    #[error("arquivo de chave recusado ({reason}): {path}")]
    UnsafeKeyFile { path: PathBuf, reason: &'static str },
    #[error("arquivo de chave sem nenhuma chave: {0}")]
    EmptyKeyFile(PathBuf),
    #[error("arquivo de identidade age inválido: {0}")]
    InvalidIdentityFile(PathBuf),
    #[error("falha ao preparar a criptografia age")]
    Encryption,
    #[error("o backup é criptografado com age; informe a chave privada com --identity")]
    MissingIdentity,
    #[error("nenhuma das chaves de --identity abre este backup")]
    WrongIdentity,
    #[error("o conteúdo do backup não pôde ser aberto: está corrompido ou foi alterado")]
    Unreadable,
    #[error("{0}; o backup foi alterado ou está corrompido")]
    ContentMismatch(&'static str),
    #[error(
        "checksum divergente: esperado {expected}, calculado {actual}; o arquivo foi alterado ou corrompido"
    )]
    ChecksumMismatch { expected: String, actual: String },
    #[error(
        "tamanho divergente: o manifesto registra {expected} bytes e o arquivo tem {actual}; o arquivo foi alterado ou está incompleto"
    )]
    SizeMismatch { expected: u64, actual: u64 },
    #[error("operação cancelada")]
    Canceled,
}

fn unsupported_manifest(found: Option<u32>) -> String {
    match found {
        None => format!(
            "o manifesto não informa manifest_version (esperado {MANIFEST_VERSION}); gere o backup de novo ou use --allow-unverified"
        ),
        Some(version) => format!(
            "versão {version} do manifesto não é suportada por esta versão do utilitário (suporta 1, 2 e 3)"
        ),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredArtifact {
    pub path: PathBuf,
    pub size_bytes: u64,
    pub sha256: String,
    pub encoding: Option<ArtifactEncoding>,
}

#[derive(Debug, Clone)]
pub struct ArtifactMetadata<'a> {
    pub tool_name: &'a str,
    pub tool_version: &'a str,
    pub engine: &'a str,
    pub format: &'a str,
    pub sha256: &'a str,
    pub size_bytes: u64,
    pub database: &'a str,
    pub host: Option<&'a str>,
    pub port: Option<u16>,
    pub server_version: &'a str,
    pub pg_dump_version: Option<&'a str>,
    pub mysqldump_version: Option<&'a str>,
    pub mongodump_version: Option<&'a str>,
    pub non_transactional_tables: Option<&'a [String]>,
    pub topology: Option<&'a str>,
    pub runner: Option<&'a str>,
    pub created_at: &'a str,
    pub execution_id: &'a str,
}

#[derive(Serialize)]
struct ManifestTool<'a> {
    name: &'a str,
    version: &'a str,
}

#[derive(Serialize)]
struct Manifest<'a> {
    manifest_version: u32,
    tool: ManifestTool<'a>,
    engine: &'a str,
    format: &'a str,
    file_name: &'a str,
    sha256: &'a str,
    size_bytes: u64,
    database: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    host: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    port: Option<u16>,
    server_version: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pg_dump_version: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    mysqldump_version: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    mongodump_version: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    non_transactional_tables: Option<&'a [String]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    topology: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    runner: Option<&'a str>,
    created_at: &'a str,
    execution_id: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    compression: Option<Compression>,
    #[serde(skip_serializing_if = "Option::is_none")]
    encryption: Option<Encryption>,
    #[serde(skip_serializing_if = "Option::is_none")]
    content: Option<&'a StoredContent>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct StoredTool {
    pub name: String,
    pub version: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct StoredMetadata {
    pub manifest_version: u32,
    pub tool: StoredTool,
    pub engine: String,
    pub format: String,
    pub file_name: String,
    pub sha256: String,
    pub size_bytes: u64,
    pub database: String,
    pub server_version: String,
    pub pg_dump_version: Option<String>,
    pub mysqldump_version: Option<String>,
    pub mongodump_version: Option<String>,
    pub non_transactional_tables: Option<Vec<String>>,
    pub topology: Option<String>,
    pub created_at: String,
    #[serde(default)]
    pub compression: Option<Compression>,
    #[serde(default)]
    pub encryption: Option<Encryption>,
    #[serde(default)]
    pub content: Option<StoredContent>,
}

impl StoredMetadata {
    #[must_use]
    pub fn encoding(&self) -> Option<ArtifactEncoding> {
        self.content.as_ref().map(|content| ArtifactEncoding {
            compression: self.compression,
            encryption: self.encryption,
            content: content.clone(),
        })
    }
}

#[derive(Deserialize)]
struct ManifestVersion {
    manifest_version: Option<u32>,
}

#[derive(Debug, Clone)]
pub struct LocalTarget {
    dir: PathBuf,
}

impl LocalTarget {
    pub async fn new(dir: impl Into<PathBuf>) -> Result<Self, StorageError> {
        let dir = dir.into();
        if !fs::try_exists(&dir).await.unwrap_or(false) {
            fs::create_dir_all(&dir).await.map_err(io_error(&dir))?;
            restrict_dir(&dir).await?;
        }
        Ok(Self { dir })
    }

    pub async fn is_shared(&self) -> Result<bool, StorageError> {
        let metadata = fs::metadata(&self.dir).await.map_err(io_error(&self.dir))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            Ok(metadata.permissions().mode() & 0o077 != 0)
        }
        #[cfg(not(unix))]
        {
            let _ = metadata;
            Ok(false)
        }
    }

    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub async fn remove_orphan_partials(
        &self,
        min_age: Duration,
    ) -> Result<PartialCleanup, StorageError> {
        let dir = self.dir.clone();
        tokio::task::spawn_blocking(move || remove_orphans(&dir, min_age))
            .await
            .map_err(|error| StorageError::Io {
                path: self.dir.clone(),
                source: io::Error::other(error),
            })?
    }

    pub async fn begin(&self, file_name: &str) -> Result<PendingArtifact, StorageError> {
        let final_path = self.dir.join(file_name);
        if fs::try_exists(&final_path).await.unwrap_or(false) {
            return Err(StorageError::AlreadyExists(final_path));
        }
        let partial_path = self.dir.join(format!("{file_name}{PARTIAL_SUFFIX}"));
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        options.mode(0o600);
        let file = match options.open(&partial_path).await {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                return Err(StorageError::AlreadyExists(partial_path));
            }
            Err(source) => return Err(io_error(&partial_path)(source)),
        };
        let lock = match lock_partial(&partial_path) {
            Ok(lock) => lock,
            Err(error) => {
                let _ = std::fs::remove_file(&partial_path);
                return Err(error);
            }
        };
        Ok(PendingArtifact {
            file: Some(file),
            lock: Some(lock),
            partial_path,
            final_path,
            hasher: Sha256::new(),
            size_bytes: 0,
            committed: false,
        })
    }
}

pub struct PendingArtifact {
    file: Option<File>,
    lock: Option<std::fs::File>,
    partial_path: PathBuf,
    final_path: PathBuf,
    hasher: Sha256,
    size_bytes: u64,
    committed: bool,
}

impl PendingArtifact {
    #[must_use]
    pub fn partial_path(&self) -> &Path {
        &self.partial_path
    }

    pub async fn copy_from<R>(&mut self, reader: &mut R) -> Result<u64, StorageError>
    where
        R: AsyncRead + Unpin,
    {
        let path = self.partial_path.clone();
        let file = self.file.as_mut().ok_or_else(|| StorageError::Io {
            path: path.clone(),
            source: io::Error::other("arquivo já finalizado"),
        })?;
        let mut buffer = vec![0_u8; BUFFER_SIZE];
        loop {
            let read = reader.read(&mut buffer).await.map_err(StorageError::Read)?;
            if read == 0 {
                break;
            }
            let chunk = &buffer[..read];
            self.hasher.update(chunk);
            file.write_all(chunk).await.map_err(io_error(&path))?;
            self.size_bytes += read as u64;
        }
        Ok(self.size_bytes)
    }

    pub async fn adopt_written_file(&mut self) -> Result<u64, StorageError> {
        drop(self.file.take());
        let mut file = File::open(&self.partial_path)
            .await
            .map_err(io_error(&self.partial_path))?;
        file.sync_all()
            .await
            .map_err(io_error(&self.partial_path))?;
        self.hasher = Sha256::new();
        self.size_bytes = 0;
        let mut buffer = vec![0_u8; BUFFER_SIZE];
        loop {
            let read = file
                .read(&mut buffer)
                .await
                .map_err(io_error(&self.partial_path))?;
            if read == 0 {
                break;
            }
            self.hasher.update(&buffer[..read]);
            self.size_bytes += read as u64;
        }
        Ok(self.size_bytes)
    }

    pub async fn finish_writing(&mut self) -> Result<(), StorageError> {
        if let Some(mut file) = self.file.take() {
            file.flush().await.map_err(io_error(&self.partial_path))?;
            file.sync_all()
                .await
                .map_err(io_error(&self.partial_path))?;
        }
        Ok(())
    }

    pub async fn commit(mut self) -> Result<StoredArtifact, StorageError> {
        self.finish_writing().await?;
        if fs::try_exists(&self.final_path).await.unwrap_or(false) {
            return Err(StorageError::AlreadyExists(self.final_path.clone()));
        }
        fs::rename(&self.partial_path, &self.final_path)
            .await
            .map_err(io_error(&self.final_path))?;
        self.committed = true;
        sync_dir(&self.final_path).await?;
        let sha256 = to_hex(&std::mem::take(&mut self.hasher).finalize());
        Ok(StoredArtifact {
            path: self.final_path.clone(),
            size_bytes: self.size_bytes,
            sha256,
            encoding: None,
        })
    }

    pub async fn commit_encoded(
        mut self,
        encoding: &Encoding,
        cancel: Arc<AtomicBool>,
    ) -> Result<StoredArtifact, StorageError> {
        if encoding.is_plain() {
            return self.commit().await;
        }
        self.finish_writing().await?;
        let plain_name = file_name_of(&self.final_path);
        let final_path = self
            .final_path
            .with_file_name(encoding.file_name(&plain_name));
        if fs::try_exists(&final_path).await.unwrap_or(false) {
            return Err(StorageError::AlreadyExists(final_path));
        }
        let mut partial = final_path.as_os_str().to_owned();
        partial.push(PARTIAL_SUFFIX);
        let partial_path = PathBuf::from(partial);
        let file = encoding::open_new_private(&partial_path)?;
        let partial = PartialFile(partial_path);
        let lock = lock_partial(&partial.0)?;
        let plain = self.partial_path.clone();
        let output = partial.0.clone();
        let compression = encoding.compression();
        let encryption = encoding.encryption();
        let encoding = encoding.clone();
        let (size_bytes, sha256) = tokio::task::spawn_blocking(move || {
            let _lock = lock;
            encoding::encode_file(&plain, file, &output, &encoding, &cancel)
        })
        .await
        .map_err(|error| StorageError::Io {
            path: partial.0.clone(),
            source: io::Error::other(error),
        })??;
        if fs::try_exists(&final_path).await.unwrap_or(false) {
            return Err(StorageError::AlreadyExists(final_path));
        }
        fs::rename(&partial.0, &final_path)
            .await
            .map_err(io_error(&final_path))?;
        std::mem::forget(partial);
        sync_dir(&final_path).await?;
        let content = StoredContent {
            file_name: plain_name,
            sha256: to_hex(&std::mem::take(&mut self.hasher).finalize()),
            size_bytes: self.size_bytes,
        };
        Ok(StoredArtifact {
            path: final_path,
            size_bytes,
            sha256,
            encoding: Some(ArtifactEncoding {
                compression,
                encryption,
                content,
            }),
        })
    }
}

struct PartialFile(PathBuf);

impl Drop for PartialFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

impl Drop for PendingArtifact {
    fn drop(&mut self) {
        if !self.committed {
            drop(self.file.take());
            let _ = std::fs::remove_file(&self.partial_path);
        }
        drop(self.lock.take());
    }
}

pub async fn write_metadata(
    artifact: &Path,
    metadata: &ArtifactMetadata<'_>,
) -> Result<PathBuf, StorageError> {
    write_manifest(artifact, metadata, None).await
}

pub async fn write_artifact_metadata(
    artifact: &StoredArtifact,
    metadata: &ArtifactMetadata<'_>,
) -> Result<PathBuf, StorageError> {
    write_manifest(&artifact.path, metadata, artifact.encoding.as_ref()).await
}

async fn write_manifest(
    artifact: &Path,
    metadata: &ArtifactMetadata<'_>,
    encoding: Option<&ArtifactEncoding>,
) -> Result<PathBuf, StorageError> {
    let file_name = file_name_of(artifact);
    let manifest = Manifest {
        manifest_version: if encoding.is_some() {
            ENCODED_MANIFEST_VERSION
        } else {
            MANIFEST_VERSION
        },
        tool: ManifestTool {
            name: metadata.tool_name,
            version: metadata.tool_version,
        },
        engine: metadata.engine,
        format: metadata.format,
        file_name: &file_name,
        sha256: metadata.sha256,
        size_bytes: metadata.size_bytes,
        database: metadata.database,
        host: metadata.host,
        port: metadata.port,
        server_version: metadata.server_version,
        pg_dump_version: metadata.pg_dump_version,
        mysqldump_version: metadata.mysqldump_version,
        mongodump_version: metadata.mongodump_version,
        non_transactional_tables: metadata.non_transactional_tables,
        topology: metadata.topology,
        runner: metadata.runner,
        created_at: metadata.created_at,
        execution_id: metadata.execution_id,
        compression: encoding.and_then(|encoding| encoding.compression),
        encryption: encoding.and_then(|encoding| encoding.encryption),
        content: encoding.map(|encoding| &encoding.content),
    };
    let mut json = serde_json::to_vec_pretty(&manifest).map_err(StorageError::Metadata)?;
    json.push(b'\n');
    let final_path = metadata_path(artifact);
    let mut partial_path = final_path.as_os_str().to_owned();
    partial_path.push(PARTIAL_SUFFIX);
    let partial_path = PathBuf::from(partial_path);

    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    options.mode(0o600);
    let mut file = options
        .open(&partial_path)
        .await
        .map_err(io_error(&partial_path))?;
    let _lock = lock_partial(&partial_path)?;
    file.write_all(&json)
        .await
        .map_err(io_error(&partial_path))?;
    file.sync_all().await.map_err(io_error(&partial_path))?;
    drop(file);
    fs::rename(&partial_path, &final_path)
        .await
        .map_err(io_error(&final_path))?;
    sync_dir(&final_path).await?;
    Ok(final_path)
}

pub fn metadata_path(artifact: &Path) -> PathBuf {
    let mut path = artifact.as_os_str().to_owned();
    path.push(METADATA_SUFFIX);
    PathBuf::from(path)
}

pub async fn read_metadata(artifact: &Path) -> Result<Option<StoredMetadata>, StorageError> {
    let path = metadata_path(artifact);
    match fs::read(&path).await {
        Ok(bytes) => parse_manifest(&bytes).map(Some),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(source) => Err(StorageError::Io { path, source }),
    }
}

/// Recusa origens de restore que poderiam ter sido trocadas por outro usuário:
/// symlinks, arquivos não regulares e, no unix, arquivos graváveis por grupo ou
/// outros. Aplica a mesma regra ao `.meta.json`, que fornece o checksum esperado.
pub async fn check_restore_source(artifact: &Path) -> Result<(), StorageError> {
    if !check_source_file(artifact).await? {
        return Err(StorageError::SourceNotFound(artifact.to_owned()));
    }
    check_source_file(&metadata_path(artifact)).await?;
    Ok(())
}

/// Retorna `false` quando o arquivo não existe.
async fn check_source_file(path: &Path) -> Result<bool, StorageError> {
    let metadata = match fs::symlink_metadata(path).await {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(source) => {
            return Err(StorageError::Io {
                path: path.to_owned(),
                source,
            });
        }
    };
    let unsafe_source = |reason| StorageError::UnsafeSource {
        path: path.to_owned(),
        reason,
    };
    if metadata.file_type().is_symlink() {
        return Err(unsafe_source("link simbólico"));
    }
    if !metadata.is_file() {
        return Err(unsafe_source("não é um arquivo regular"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if metadata.permissions().mode() & 0o022 != 0 {
            return Err(unsafe_source("gravável por grupo ou outros usuários"));
        }
    }
    Ok(true)
}

fn parse_manifest(bytes: &[u8]) -> Result<StoredMetadata, StorageError> {
    let probe: ManifestVersion = serde_json::from_slice(bytes).map_err(StorageError::Metadata)?;
    if !probe
        .manifest_version
        .is_some_and(|version| SUPPORTED_MANIFEST_VERSIONS.contains(&version))
    {
        return Err(StorageError::UnsupportedManifest {
            found: probe.manifest_version,
        });
    }
    let manifest: StoredMetadata = serde_json::from_slice(bytes).map_err(StorageError::Metadata)?;
    check_encoded_fields(&manifest)?;
    Ok(manifest)
}

fn check_encoded_fields(manifest: &StoredMetadata) -> Result<(), StorageError> {
    let encoded = manifest.compression.is_some() || manifest.encryption.is_some();
    match (manifest.manifest_version, &manifest.content) {
        (ENCODED_MANIFEST_VERSION, None) => Err(StorageError::InvalidEncodedManifest(
            "falta o campo content",
        )),
        (ENCODED_MANIFEST_VERSION, Some(_)) if !encoded => Err(
            StorageError::InvalidEncodedManifest("sem compression nem encryption"),
        ),
        (ENCODED_MANIFEST_VERSION, Some(content)) if !is_bare_file_name(&content.file_name) => {
            Err(StorageError::InvalidEncodedManifest(
                "content.file_name não é um nome de arquivo simples",
            ))
        }
        (ENCODED_MANIFEST_VERSION, Some(_)) => Ok(()),
        (_, Some(_)) => Err(StorageError::InvalidEncodedManifest(
            "content só existe a partir do manifest_version 3",
        )),
        (_, None) if encoded => Err(StorageError::InvalidEncodedManifest(
            "compression e encryption só existem a partir do manifest_version 3",
        )),
        (_, None) => Ok(()),
    }
}

fn is_bare_file_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.contains(['/', '\\', '\0'])
        && Path::new(name).file_name() == Some(std::ffi::OsStr::new(name))
}

pub async fn open_encoded(
    artifact: &Path,
    manifest: &StoredMetadata,
    identities: Option<Identities>,
    work: &WorkDir,
    cancel: Arc<AtomicBool>,
) -> Result<PathBuf, StorageError> {
    let encoding = manifest
        .encoding()
        .ok_or(StorageError::InvalidEncodedManifest(
            "falta o campo content",
        ))?;
    if encoding.encryption.is_some() && identities.is_none() {
        return Err(StorageError::MissingIdentity);
    }
    let size = fs::metadata(artifact)
        .await
        .map_err(io_error(artifact))?
        .len();
    if size != manifest.size_bytes {
        return Err(StorageError::SizeMismatch {
            expected: manifest.size_bytes,
            actual: size,
        });
    }
    let (_, actual) = sha256_file(artifact).await?;
    if actual != manifest.sha256 {
        return Err(StorageError::ChecksumMismatch {
            expected: manifest.sha256.clone(),
            actual,
        });
    }
    let output = work.path().join(&encoding.content.file_name);
    let source = artifact.to_owned();
    let destination = output.clone();
    let expected = encoding.content.clone();
    tokio::task::spawn_blocking(move || {
        encoding::decode_file(
            &source,
            &destination,
            &encoding,
            identities.as_ref(),
            &cancel,
        )
    })
    .await
    .map_err(|error| StorageError::Io {
        path: output.clone(),
        source: io::Error::other(error),
    })
    .and_then(|decoded| decoded)
    .and_then(|(size, sha256)| {
        if size == expected.size_bytes && sha256 == expected.sha256 {
            Ok(())
        } else {
            Err(StorageError::ContentMismatch(
                "o conteúdo aberto não confere com o checksum do manifesto",
            ))
        }
    })
    .inspect_err(|_| {
        let _ = std::fs::remove_file(&output);
    })?;
    write_plain_manifest(artifact, &output, &expected).await?;
    Ok(output)
}

async fn write_plain_manifest(
    artifact: &Path,
    plain: &Path,
    content: &StoredContent,
) -> Result<(), StorageError> {
    let source = metadata_path(artifact);
    let bytes = fs::read(&source).await.map_err(io_error(&source))?;
    let mut value: serde_json::Value =
        serde_json::from_slice(&bytes).map_err(StorageError::Metadata)?;
    let object = value
        .as_object_mut()
        .ok_or(StorageError::InvalidEncodedManifest(
            "o manifesto não é um objeto",
        ))?;
    for key in ["compression", "encryption", "content"] {
        object.remove(key);
    }
    object.insert("manifest_version".to_owned(), MANIFEST_VERSION.into());
    object.insert("file_name".to_owned(), content.file_name.clone().into());
    object.insert("sha256".to_owned(), content.sha256.clone().into());
    object.insert("size_bytes".to_owned(), content.size_bytes.into());
    let json = serde_json::to_vec_pretty(&value).map_err(StorageError::Metadata)?;
    let destination = metadata_path(plain);
    let mut file = encoding::open_new_private(&destination)?;
    std::io::Write::write_all(&mut file, &json).map_err(io_error(&destination))?;
    file.sync_all().map_err(io_error(&destination))?;
    Ok(())
}

#[must_use]
pub fn sha256_text(value: &str) -> String {
    to_hex(&Sha256::digest(value.as_bytes()))
}

pub async fn sha256_file(path: &Path) -> Result<(u64, String), StorageError> {
    let mut file = File::open(path).await.map_err(io_error(path))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; BUFFER_SIZE];
    let mut size = 0_u64;
    loop {
        let read = file.read(&mut buffer).await.map_err(io_error(path))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
        size += read as u64;
    }
    Ok((size, to_hex(&hasher.finalize())))
}

#[must_use]
pub fn backup_file_name(database: &str, at: OffsetDateTime, extension: &str) -> String {
    let safe: String = database
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let stamp = at
        .to_offset(time::UtcOffset::UTC)
        .format(format_description!(
            "[year][month][day]T[hour][minute][second]Z"
        ))
        .unwrap_or_else(|_| at.unix_timestamp().to_string());
    format!("{safe}-{stamp}.{extension}")
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct PartialCleanup {
    pub removed: Vec<PathBuf>,
    pub in_use: Vec<PathBuf>,
    pub recent: Vec<PathBuf>,
}

fn lock_partial(path: &Path) -> Result<std::fs::File, StorageError> {
    let file = std::fs::File::open(path).map_err(io_error(path))?;
    file.try_lock().map_err(|error| StorageError::Io {
        path: path.to_owned(),
        source: io::Error::from(error),
    })?;
    Ok(file)
}

fn remove_orphans(dir: &Path, min_age: Duration) -> Result<PartialCleanup, StorageError> {
    let mut cleanup = PartialCleanup::default();
    for entry in std::fs::read_dir(dir).map_err(io_error(dir))?.flatten() {
        if !entry
            .file_name()
            .to_string_lossy()
            .ends_with(PARTIAL_SUFFIX)
        {
            continue;
        }
        let path = entry.path();
        let Ok(metadata) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if !metadata.is_file() {
            continue;
        }
        let Ok(file) = std::fs::File::open(&path) else {
            continue;
        };
        match file.try_lock() {
            Ok(()) => {}
            Err(std::fs::TryLockError::WouldBlock) => {
                cleanup.in_use.push(path);
                continue;
            }
            Err(std::fs::TryLockError::Error(_)) => continue,
        }
        let old_enough = metadata
            .modified()
            .ok()
            .and_then(|modified| modified.elapsed().ok())
            .is_some_and(|age| age >= min_age);
        if !old_enough {
            cleanup.recent.push(path);
        } else if std::fs::remove_file(&path).is_ok() {
            cleanup.removed.push(path);
        }
    }
    cleanup.removed.sort();
    cleanup.in_use.sort();
    cleanup.recent.sort();
    Ok(cleanup)
}

fn file_name_of(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn to_hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .fold(String::with_capacity(64), |mut out, byte| {
            let _ = write!(out, "{byte:02x}");
            out
        })
}

fn io_error(path: &Path) -> impl FnOnce(io::Error) -> StorageError + '_ {
    move |source| StorageError::Io {
        path: path.to_owned(),
        source,
    }
}

async fn restrict_dir(dir: &Path) -> Result<(), StorageError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
            .await
            .map_err(io_error(dir))?;
    }
    #[cfg(not(unix))]
    let _ = dir;
    Ok(())
}

pub async fn sync_dir(file: &Path) -> Result<(), StorageError> {
    #[cfg(unix)]
    if let Some(dir) = file.parent() {
        let handle = File::open(dir).await.map_err(io_error(dir))?;
        handle.sync_all().await.map_err(io_error(dir))?;
    }
    #[cfg(not(unix))]
    let _ = file;
    Ok(())
}

fn sync_dir_blocking(file: &Path) -> Result<(), StorageError> {
    #[cfg(unix)]
    if let Some(dir) = file.parent().filter(|dir| !dir.as_os_str().is_empty()) {
        let handle = std::fs::File::open(dir).map_err(io_error(dir))?;
        handle.sync_all().map_err(io_error(dir))?;
    }
    #[cfg(not(unix))]
    let _ = file;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;
    use time::macros::datetime;

    async fn target() -> (TempDir, LocalTarget) {
        let dir = TempDir::new().expect("diretório temporário");
        let target = LocalTarget::new(dir.path().join("backups"))
            .await
            .expect("destino");
        (dir, target)
    }

    #[tokio::test]
    async fn commit_publishes_file_with_checksum() {
        let (_dir, target) = target().await;
        let mut pending = target.begin("db.dump").await.expect("início");
        let partial = pending.partial_path().to_owned();

        pending
            .copy_from(&mut &b"hello world"[..])
            .await
            .expect("cópia");
        let stored = pending.commit().await.expect("commit");

        assert_eq!(stored.path, target.dir().join("db.dump"));
        assert_eq!(stored.size_bytes, 11);
        assert_eq!(
            stored.sha256,
            "b94d27b9934d3e08a52e52d7da7dabfac484efe37a5380ee9088f7ace2efcde9"
        );
        assert_eq!(
            std::fs::read(&stored.path).expect("arquivo"),
            b"hello world"
        );
        assert!(!partial.exists());
    }

    #[tokio::test]
    async fn dropping_without_commit_removes_partial_file() {
        let (_dir, target) = target().await;
        let mut pending = target.begin("db.dump").await.expect("início");
        pending
            .copy_from(&mut &b"parcial"[..])
            .await
            .expect("cópia");
        let partial = pending.partial_path().to_owned();
        assert!(partial.exists());

        drop(pending);

        assert!(!partial.exists());
        assert!(!target.dir().join("db.dump").exists());
    }

    #[tokio::test]
    async fn refuses_to_overwrite_existing_backup() {
        let (_dir, target) = target().await;
        std::fs::write(target.dir().join("db.dump"), b"anterior").expect("arquivo existente");

        let result = target.begin("db.dump").await;

        assert!(matches!(result, Err(StorageError::AlreadyExists(_))));
    }

    #[tokio::test]
    async fn partial_left_with_the_same_name_is_reported_and_kept() {
        let (_dir, target) = target().await;
        let partial = target.dir().join("db.dump.partial");
        std::fs::write(&partial, b"backup interrompido").expect("arquivo existente");

        let result = target.begin("db.dump").await;

        assert!(
            matches!(&result, Err(StorageError::AlreadyExists(path)) if *path == partial),
            "{:?}",
            result.err()
        );
        assert_eq!(
            std::fs::read(&partial).expect("arquivo"),
            b"backup interrompido"
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn created_directory_and_partial_are_private() {
        use std::os::unix::fs::PermissionsExt;

        let (_dir, target) = target().await;
        let pending = target.begin("db.dump").await.expect("início");

        let dir_mode = std::fs::metadata(target.dir())
            .expect("dir")
            .permissions()
            .mode();
        let file_mode = std::fs::metadata(pending.partial_path())
            .expect("partial")
            .permissions()
            .mode();
        assert_eq!(dir_mode & 0o777, 0o700);
        assert_eq!(file_mode & 0o777, 0o600);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn reports_output_directory_shared_with_others() {
        use std::os::unix::fs::PermissionsExt;

        let (_dir, target) = target().await;
        assert!(!target.is_shared().await.expect("modo"));

        std::fs::set_permissions(target.dir(), std::fs::Permissions::from_mode(0o755))
            .expect("modo");
        let reopened = LocalTarget::new(target.dir()).await.expect("destino");

        assert!(reopened.is_shared().await.expect("modo"));
        assert_eq!(
            std::fs::metadata(reopened.dir())
                .expect("metadata")
                .permissions()
                .mode()
                & 0o777,
            0o755
        );
    }

    #[tokio::test]
    async fn metadata_is_written_next_to_artifact() {
        let (_dir, target) = target().await;
        let artifact = target.dir().join("db.dump");
        let metadata = ArtifactMetadata {
            tool_name: "database-backup",
            tool_version: "0.1.0",
            engine: "postgres",
            format: "pg_dump-custom",
            sha256: "abc",
            size_bytes: 3,
            database: "db",
            host: Some("localhost"),
            port: Some(5432),
            server_version: "17.11",
            pg_dump_version: Some("17.11"),
            mysqldump_version: None,
            mongodump_version: None,
            non_transactional_tables: None,
            topology: None,
            runner: Some("docker"),
            created_at: "2026-10-20T19:00:00Z",
            execution_id: "exec-1",
        };

        let path = write_metadata(&artifact, &metadata)
            .await
            .expect("metadados");
        let json: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).expect("arquivo")).expect("json");

        assert_eq!(path, target.dir().join("db.dump.meta.json"));
        assert_eq!(json["manifest_version"], MANIFEST_VERSION);
        assert_eq!(json["tool"]["name"], "database-backup");
        assert_eq!(json["tool"]["version"], "0.1.0");
        assert_eq!(json["engine"], "postgres");
        assert_eq!(json["file_name"], "db.dump");
        assert_eq!(json["sha256"], "abc");
        assert_eq!(json["runner"], "docker");
        let allowed = [
            "manifest_version",
            "tool",
            "engine",
            "format",
            "file_name",
            "sha256",
            "size_bytes",
            "database",
            "host",
            "port",
            "server_version",
            "pg_dump_version",
            "runner",
            "created_at",
            "execution_id",
        ];
        let keys: Vec<&String> = json.as_object().expect("objeto").keys().collect();
        assert!(
            keys.iter().all(|key| allowed.contains(&key.as_str())),
            "{keys:?}"
        );
    }

    #[tokio::test]
    async fn metadata_and_checksum_round_trip() {
        let (_dir, target) = target().await;
        let mut pending = target.begin("db.dump").await.expect("início");
        pending
            .copy_from(&mut &b"hello world"[..])
            .await
            .expect("cópia");
        let stored = pending.commit().await.expect("commit");
        let metadata = ArtifactMetadata {
            tool_name: "database-backup",
            tool_version: "0.1.0",
            engine: "sqlite",
            format: "sqlite-backup-api",
            sha256: &stored.sha256,
            size_bytes: stored.size_bytes,
            database: "db",
            host: None,
            port: None,
            server_version: "3.50.4",
            pg_dump_version: None,
            mysqldump_version: None,
            mongodump_version: None,
            non_transactional_tables: None,
            topology: None,
            runner: None,
            created_at: "2026-10-20T19:00:00Z",
            execution_id: "exec-1",
        };
        write_metadata(&stored.path, &metadata)
            .await
            .expect("metadados");

        let read = read_metadata(&stored.path)
            .await
            .expect("leitura")
            .expect("metadados presentes");
        let (size, sha256) = sha256_file(&stored.path).await.expect("checksum");

        let json: serde_json::Value =
            serde_json::from_slice(&std::fs::read(metadata_path(&stored.path)).expect("manifesto"))
                .expect("json");
        for absent in [
            "host",
            "port",
            "pg_dump_version",
            "mysqldump_version",
            "mongodump_version",
            "non_transactional_tables",
            "topology",
            "runner",
        ] {
            assert!(
                json.get(absent).is_none(),
                "{absent} não deveria ser gravado"
            );
        }
        assert_eq!(read.manifest_version, MANIFEST_VERSION);
        assert_eq!(read.engine, "sqlite");
        assert_eq!(read.pg_dump_version, None);
        assert_eq!(read.file_name, "db.dump");
        assert_eq!(read.tool.version, "0.1.0");
        assert_eq!(read.sha256, stored.sha256);
        assert_eq!(read.database, "db");
        assert_eq!((size, sha256), (stored.size_bytes, stored.sha256));
        assert_eq!(
            read_metadata(&target.dir().join("outro.dump"))
                .await
                .expect("leitura"),
            None
        );
    }

    #[tokio::test]
    async fn mongodb_fields_are_written_and_read_back() {
        let (_dir, target) = target().await;
        let artifact = target.dir().join("db.archive");
        let metadata = ArtifactMetadata {
            tool_name: "database-backup",
            tool_version: "0.1.1",
            engine: "mongodb",
            format: "mongodump-archive",
            sha256: "abc",
            size_bytes: 3,
            database: "db",
            host: Some("localhost"),
            port: Some(27017),
            server_version: "8.0.15",
            pg_dump_version: None,
            mysqldump_version: None,
            mongodump_version: Some("100.10.0"),
            non_transactional_tables: None,
            topology: Some("replica_set"),
            runner: Some("docker"),
            created_at: "2026-10-24T12:00:00Z",
            execution_id: "exec-1",
        };

        write_metadata(&artifact, &metadata)
            .await
            .expect("metadados");
        let read = read_metadata(&artifact)
            .await
            .expect("leitura")
            .expect("metadados presentes");

        assert_eq!(read.engine, "mongodb");
        assert_eq!(read.mongodump_version.as_deref(), Some("100.10.0"));
        assert_eq!(read.topology.as_deref(), Some("replica_set"));
        assert_eq!(read.pg_dump_version, None);
        assert_eq!(read.mysqldump_version, None);
    }

    #[tokio::test]
    async fn manifest_without_or_with_unknown_version_is_rejected() {
        let (_dir, target) = target().await;
        let artifact = target.dir().join("db.dump");
        let cases = [
            (r#"{"sha256":"abc"}"#, None),
            (r#"{"manifest_version":4,"sha256":"abc"}"#, Some(4)),
        ];

        for (body, expected) in cases {
            std::fs::write(metadata_path(&artifact), body).expect("manifesto");
            let result = read_metadata(&artifact).await;
            assert!(
                matches!(result, Err(StorageError::UnsupportedManifest { found }) if found == expected),
                "{body}"
            );
        }
        std::fs::write(metadata_path(&artifact), "{não é json").expect("manifesto");
        assert!(matches!(
            read_metadata(&artifact).await,
            Err(StorageError::Metadata(_))
        ));
    }

    fn age(path: &Path, by: Duration) {
        let file = std::fs::File::options()
            .write(true)
            .open(path)
            .expect("arquivo");
        file.set_modified(std::time::SystemTime::now() - by)
            .expect("mtime");
    }

    #[tokio::test]
    async fn only_unlocked_and_old_partials_are_removed() {
        let (_dir, target) = target().await;
        let active = target
            .begin("ativo.dump")
            .await
            .expect("backup em andamento");
        let old = target.dir().join("abandonado.dump.partial");
        let recent = target.dir().join("recente.sqlite3.partial");
        std::fs::write(&old, b"x").expect("arquivo");
        std::fs::write(&recent, b"x").expect("arquivo");
        let hour = Duration::from_secs(3600);
        age(active.partial_path(), hour);
        age(&old, hour);

        let cleanup = target
            .remove_orphan_partials(ORPHAN_MIN_AGE)
            .await
            .expect("limpeza");

        assert_eq!(
            cleanup,
            PartialCleanup {
                removed: vec![old.clone()],
                in_use: vec![active.partial_path().to_owned()],
                recent: vec![recent.clone()],
            }
        );
        assert!(!old.exists());
        assert!(active.partial_path().exists());
        assert!(recent.exists());
    }

    #[tokio::test]
    async fn manifest_written_by_v0_1_is_still_readable() {
        let (_dir, target) = target().await;
        let artifact = target.dir().join("db.dump");
        let v1 = serde_json::json!({
            "manifest_version": 1,
            "tool": { "name": "database-backup", "version": "0.1.1" },
            "engine": "postgresql",
            "format": "pg_dump-custom",
            "file_name": "db.dump",
            "sha256": "abc",
            "size_bytes": 3,
            "database": "db",
            "host": "localhost",
            "port": 5432,
            "server_version": "17.11",
            "pg_dump_version": "17.11",
            "runner": "docker",
            "created_at": "2026-10-21T12:00:00Z",
            "execution_id": "exec-1"
        });
        std::fs::write(metadata_path(&artifact), v1.to_string()).expect("manifesto");

        let read = read_metadata(&artifact)
            .await
            .expect("v1 continua suportado")
            .expect("manifesto presente");

        assert_eq!(read.manifest_version, 1);
        assert_eq!(read.engine, "postgresql");
        assert_eq!(read.pg_dump_version.as_deref(), Some("17.11"));
    }

    #[tokio::test]
    async fn adopted_file_written_by_another_writer_is_hashed_and_published() {
        let (_dir, target) = target().await;
        let mut pending = target.begin("db.sqlite3").await.expect("início");
        std::fs::write(pending.partial_path(), b"hello world").expect("escrita externa");

        let size = pending.adopt_written_file().await.expect("adoção");
        let stored = pending.commit().await.expect("commit");

        assert_eq!(size, 11);
        assert_eq!(
            stored.sha256,
            "b94d27b9934d3e08a52e52d7da7dabfac484efe37a5380ee9088f7ace2efcde9"
        );
        assert_eq!(stored.path, target.dir().join("db.sqlite3"));
    }

    #[test]
    fn file_name_is_sanitized_and_timestamped() {
        let at = datetime!(2026-10-20 19:05:09 UTC);
        assert_eq!(
            backup_file_name("my_database", at, "dump"),
            "my_database-20261020T190509Z.dump"
        );
        assert_eq!(
            backup_file_name("../etc/passwd db", at, "sqlite3"),
            "___etc_passwd_db-20261020T190509Z.sqlite3"
        );
    }

    #[cfg(unix)]
    fn source_file(dir: &Path, name: &str, mode: u32) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;

        let path = dir.join(name);
        std::fs::write(&path, b"dump").expect("arquivo");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).expect("modo");
        path
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn restore_source_accepts_private_file() {
        let dir = TempDir::new().expect("diretório temporário");
        let dump = source_file(dir.path(), "db.dump", 0o600);
        source_file(dir.path(), "db.dump.meta.json", 0o644);

        check_restore_source(&dump).await.expect("origem válida");
    }

    #[tokio::test]
    async fn restore_source_reports_missing_file() {
        let dir = TempDir::new().expect("diretório temporário");

        let result = check_restore_source(&dir.path().join("ausente.dump")).await;

        assert!(matches!(result, Err(StorageError::SourceNotFound(_))));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn restore_source_rejects_symlink_and_directory() {
        let dir = TempDir::new().expect("diretório temporário");
        let dump = source_file(dir.path(), "db.dump", 0o600);
        let link = dir.path().join("link.dump");
        std::os::unix::fs::symlink(&dump, &link).expect("symlink");

        let from_link = check_restore_source(&link).await;
        let from_dir = check_restore_source(dir.path()).await;

        assert!(matches!(from_link, Err(StorageError::UnsafeSource { .. })));
        assert!(matches!(from_dir, Err(StorageError::UnsafeSource { .. })));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn restore_source_rejects_writable_by_others() {
        let dir = TempDir::new().expect("diretório temporário");
        let shared = source_file(dir.path(), "shared.dump", 0o666);
        let group = source_file(dir.path(), "group.dump", 0o620);
        let with_shared_meta = source_file(dir.path(), "db.dump", 0o600);
        source_file(dir.path(), "db.dump.meta.json", 0o666);

        for path in [shared, group, with_shared_meta] {
            let result = check_restore_source(&path).await;
            assert!(
                matches!(result, Err(StorageError::UnsafeSource { .. })),
                "{} deveria ser recusado",
                path.display()
            );
        }
    }

    fn sample_metadata<'a>(stored: &'a StoredArtifact) -> ArtifactMetadata<'a> {
        ArtifactMetadata {
            tool_name: "database-backup",
            tool_version: "0.4.0",
            engine: "sqlite",
            format: "sqlite-backup-api",
            sha256: &stored.sha256,
            size_bytes: stored.size_bytes,
            database: "db",
            host: None,
            port: None,
            server_version: "3.50.4",
            pg_dump_version: None,
            mysqldump_version: None,
            mongodump_version: None,
            non_transactional_tables: None,
            topology: None,
            runner: None,
            created_at: "2026-11-10T12:00:00Z",
            execution_id: "exec-1",
        }
    }

    fn plain_dump() -> Vec<u8> {
        b"INSERT INTO pedidos VALUES (42, 'segredo de cliente');\n".repeat(2_000)
    }

    fn no_cancel() -> Arc<AtomicBool> {
        Arc::new(AtomicBool::new(false))
    }

    struct Keys {
        _dir: TempDir,
        identity_path: PathBuf,
        public: String,
    }

    fn keys() -> Keys {
        let dir = TempDir::new().expect("diretório temporário");
        let identity_path = dir.path().join("backup.key");
        let public = generate_identity(&identity_path).expect("chave");
        Keys {
            _dir: dir,
            identity_path,
            public,
        }
    }

    async fn store_encoded(
        target: &LocalTarget,
        body: &[u8],
        compression: Option<Compression>,
        public: Option<&str>,
    ) -> StoredArtifact {
        let mut recipients = Recipients::default();
        if let Some(public) = public {
            recipients.add_key(public).expect("destinatário");
        }
        let encoding = Encoding::new(compression, recipients);
        let mut pending = target.begin("db.sqlite3").await.expect("início");
        pending.copy_from(&mut &body[..]).await.expect("cópia");
        let stored = pending
            .commit_encoded(&encoding, no_cancel())
            .await
            .expect("commit");
        write_artifact_metadata(&stored, &sample_metadata(&stored))
            .await
            .expect("manifesto");
        stored
    }

    async fn open_with(
        stored: &StoredArtifact,
        identity: Option<&Path>,
        work: &WorkDir,
    ) -> Result<PathBuf, StorageError> {
        let manifest = read_metadata(&stored.path)
            .await
            .expect("leitura")
            .expect("manifesto presente");
        let identities = identity.map(|path| Identities::read_file(path).expect("identidade"));
        open_encoded(&stored.path, &manifest, identities, work, no_cancel()).await
    }

    #[tokio::test]
    async fn compressed_and_encrypted_backup_opens_only_with_the_key() {
        let (dir, target) = target().await;
        let keys = keys();
        let body = plain_dump();

        let stored =
            store_encoded(&target, &body, Some(Compression::Zstd), Some(&keys.public)).await;

        assert_eq!(stored.path, target.dir().join("db.sqlite3.zst.age"));
        assert!(!target.dir().join("db.sqlite3").exists());
        assert!(!target.dir().join("db.sqlite3.partial").exists());
        let stored_bytes = std::fs::read(&stored.path).expect("artefato");
        assert!(stored_bytes.starts_with(b"age-encryption.org/v1\n"));
        assert!(
            !stored_bytes
                .windows(b"segredo de cliente".len())
                .any(|window| window == b"segredo de cliente")
        );
        assert!(
            stored.size_bytes < body.len() as u64 / 10,
            "{}",
            stored.size_bytes
        );
        let manifest_text =
            std::fs::read_to_string(metadata_path(&stored.path)).expect("manifesto");
        assert!(!manifest_text.contains("AGE-SECRET-KEY"));
        assert!(!manifest_text.contains(&keys.public));
        let manifest = read_metadata(&stored.path)
            .await
            .expect("leitura")
            .expect("manifesto presente");
        assert_eq!(manifest.manifest_version, ENCODED_MANIFEST_VERSION);
        assert_eq!(manifest.file_name, "db.sqlite3.zst.age");
        assert_eq!(manifest.sha256, stored.sha256);
        assert_eq!(manifest.compression, Some(Compression::Zstd));
        assert_eq!(manifest.encryption, Some(Encryption::Age));
        let content = manifest.content.expect("content");
        assert_eq!(content.file_name, "db.sqlite3");
        assert_eq!(content.size_bytes, body.len() as u64);

        let work = WorkDir::create(&dir.path().join("work")).expect("diretório de trabalho");
        let opened = open_with(&stored, Some(&keys.identity_path), &work)
            .await
            .expect("abertura");

        assert_eq!(std::fs::read(&opened).expect("conteúdo"), body);
        let plain = read_metadata(&opened)
            .await
            .expect("leitura")
            .expect("manifesto do conteúdo");
        assert_eq!(plain.manifest_version, MANIFEST_VERSION);
        assert_eq!(plain.file_name, "db.sqlite3");
        assert_eq!(plain.sha256, content.sha256);
        assert_eq!(plain.encoding(), None);
        let work_path = work.path().to_owned();
        drop(work);
        assert!(!work_path.exists());
    }

    #[tokio::test]
    async fn encrypted_backup_is_refused_without_or_with_another_key() {
        let (dir, target) = target().await;
        let keys = keys();
        let other = self::keys();
        let stored = store_encoded(&target, &plain_dump(), None, Some(&keys.public)).await;
        let work = WorkDir::create(&dir.path().join("work")).expect("diretório de trabalho");

        let without = open_with(&stored, None, &work).await;
        let wrong = open_with(&stored, Some(&other.identity_path), &work).await;

        assert!(
            matches!(without, Err(StorageError::MissingIdentity)),
            "{without:?}"
        );
        assert!(
            matches!(wrong, Err(StorageError::WrongIdentity)),
            "{wrong:?}"
        );
        assert!(!work.path().join("db.sqlite3").exists());
    }

    #[tokio::test]
    async fn tampered_ciphertext_is_refused_before_and_after_the_checksum() {
        let (dir, target) = target().await;
        let keys = keys();
        let stored = store_encoded(
            &target,
            &plain_dump(),
            Some(Compression::Zstd),
            Some(&keys.public),
        )
        .await;
        let mut bytes = std::fs::read(&stored.path).expect("artefato");
        let middle = bytes.len() - 40;
        bytes[middle] ^= 0x01;
        std::fs::write(&stored.path, &bytes).expect("adulteração");

        let work = WorkDir::create(&dir.path().join("work")).expect("diretório de trabalho");
        let by_checksum = open_with(&stored, Some(&keys.identity_path), &work).await;

        let manifest_path = metadata_path(&stored.path);
        let mut manifest: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&manifest_path).expect("manifesto"))
                .expect("json");
        let (_, forged) = sha256_file(&stored.path).await.expect("checksum");
        manifest["sha256"] = forged.into();
        std::fs::write(&manifest_path, manifest.to_string()).expect("manifesto forjado");
        let work = WorkDir::create(&dir.path().join("work")).expect("diretório de trabalho");
        let by_age = open_with(&stored, Some(&keys.identity_path), &work).await;

        assert!(
            matches!(by_checksum, Err(StorageError::ChecksumMismatch { .. })),
            "{by_checksum:?}"
        );
        assert!(
            matches!(by_age, Err(StorageError::Unreadable)),
            "{by_age:?}"
        );
    }

    #[tokio::test]
    async fn compressed_content_larger_than_the_manifest_is_cut_off() {
        let (dir, target) = target().await;
        let body = plain_dump();
        let stored = store_encoded(&target, &body, Some(Compression::Zstd), None).await;
        assert_eq!(stored.path, target.dir().join("db.sqlite3.zst"));
        let manifest_path = metadata_path(&stored.path);
        let mut manifest: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&manifest_path).expect("manifesto"))
                .expect("json");
        manifest["content"]["size_bytes"] = 1024.into();
        std::fs::write(&manifest_path, manifest.to_string()).expect("manifesto alterado");

        let work = WorkDir::create(&dir.path().join("work")).expect("diretório de trabalho");
        let result = open_with(&stored, None, &work).await;

        assert!(
            matches!(result, Err(StorageError::ContentMismatch(_))),
            "{result:?}"
        );
    }

    #[tokio::test]
    async fn encoded_manifest_must_describe_a_bare_content_file() {
        let (_dir, target) = target().await;
        let artifact = target.dir().join("db.sql.zst");
        let manifest = |content: &str| {
            format!(
                r#"{{"manifest_version":3,"tool":{{"name":"database-backup","version":"0.4.0"}},"engine":"mysql","format":"mysqldump-sql","file_name":"db.sql.zst","sha256":"abc","size_bytes":3,"database":"db","server_version":"8.4","created_at":"2026-11-10T12:00:00Z","compression":"zstd"{content}}}"#
            )
        };
        let cases = [
            manifest(""),
            manifest(r#","content":{"file_name":"../db.sql","sha256":"abc","size_bytes":3}"#),
        ];

        for body in cases {
            std::fs::write(metadata_path(&artifact), &body).expect("manifesto");
            let result = read_metadata(&artifact).await;
            assert!(
                matches!(result, Err(StorageError::InvalidEncodedManifest(_))),
                "{body}: {result:?}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn identity_file_is_private_and_never_overwritten() {
        use std::os::unix::fs::PermissionsExt;

        let keys = keys();
        let mode = std::fs::metadata(&keys.identity_path)
            .expect("chave")
            .permissions()
            .mode();
        let again = generate_identity(&keys.identity_path);
        let identities = Identities::read_file(&keys.identity_path).expect("identidade");
        std::fs::set_permissions(&keys.identity_path, std::fs::Permissions::from_mode(0o644))
            .expect("modo");
        let shared = Identities::read_file(&keys.identity_path);

        assert_eq!(mode & 0o777, 0o600);
        assert!(matches!(again, Err(StorageError::AlreadyExists(_))));
        assert_eq!(identities.public_keys(), vec![keys.public.clone()]);
        assert!(matches!(shared, Err(StorageError::UnsafeKeyFile { .. })));
        assert!(!format!("{identities:?}").contains("AGE-SECRET-KEY"));
    }

    fn private(path: &Path) {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).expect("modo");
        }
        #[cfg(not(unix))]
        let _ = path;
    }

    #[test]
    fn recipients_file_accepts_comments_and_rejects_garbage() {
        let dir = TempDir::new().expect("diretório temporário");
        let first = keys();
        let second = keys();
        let good = dir.path().join("recipients.txt");
        std::fs::write(
            &good,
            format!(
                "# principal\n{}\n\n# recuperação\n{}\n",
                first.public, second.public
            ),
        )
        .expect("arquivo");
        let bad = dir.path().join("bad.txt");
        std::fs::write(&bad, "age1naoexiste\n").expect("arquivo");
        let empty = dir.path().join("empty.txt");
        std::fs::write(&empty, "# nada\n").expect("arquivo");
        for path in [&good, &bad, &empty] {
            private(path);
        }

        let mut recipients = Recipients::default();
        recipients.add_file(&good).expect("destinatários");

        assert_eq!(recipients.len(), 2);
        assert!(matches!(
            Recipients::default().add_file(&bad),
            Err(StorageError::InvalidRecipient(_))
        ));
        assert!(matches!(
            Recipients::default().add_file(&empty),
            Err(StorageError::EmptyKeyFile(_))
        ));
    }

    #[test]
    fn work_dir_left_by_a_dead_process_is_removed_and_a_live_one_is_kept() {
        let dir = TempDir::new().expect("diretório temporário");
        let base = dir.path().join("work");
        let live = WorkDir::create(&base).expect("ativo");
        let orphan = base.join("open-orfao");
        std::fs::create_dir(&orphan).expect("órfão");
        std::fs::write(orphan.join(".lock"), b"").expect("lock");
        std::fs::write(orphan.join("db.sql"), b"texto aberto").expect("conteúdo");

        let next = WorkDir::create(&base).expect("novo");

        assert!(!orphan.exists());
        assert!(live.path().exists());
        assert!(next.path().exists());
        assert_ne!(live.path(), next.path());
    }
}
