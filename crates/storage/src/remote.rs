use std::collections::HashMap;
use std::error::Error as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use futures_util::StreamExt;
use object_store::aws::{AmazonS3Builder, Checksum};
use object_store::client::{HttpError, HttpErrorKind};
use object_store::path::Path as ObjectPath;
use object_store::{
    ClientOptions, ObjectStore, ObjectStoreExt, PutPayload, RetryConfig, WriteMultipart,
};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use thiserror::Error;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
use tokio::fs::File;
use tokio::io::AsyncReadExt;

use crate::{
    LocalTarget, METADATA_SUFFIX, StorageError, StoredMetadata, check_restore_source, io_error,
    is_bare_file_name, metadata_path, parse_manifest, to_hex,
};

const MIN_PART_BYTES: u64 = 8 * 1024 * 1024;
const MAX_PARTS: u64 = 9_000;
const MAX_CONCURRENT_PARTS: usize = 4;
const MAX_MANIFEST_BYTES: u64 = 1024 * 1024;
const MAX_NAME_BYTES: usize = 255;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(120);
const MAX_RETRIES: usize = 3;

#[derive(Debug, Error)]
pub enum RemoteError {
    #[error("configuração do armazenamento inválida: {0}")]
    InvalidConfig(&'static str),
    #[error("o armazenamento recusou as credenciais ou a permissão")]
    AccessDenied,
    #[error("não foi possível alcançar o armazenamento")]
    Unreachable,
    #[error("não encontrado no armazenamento: {0}")]
    NotFound(String),
    #[error("já existe um backup com este nome no armazenamento: {0}")]
    AlreadyExists(String),
    #[error("o backup não tem manifesto (.meta.json); só backups com checksum são enviados")]
    MissingManifest,
    #[error("o manifesto no armazenamento não corresponde ao objeto {0}")]
    InvalidManifest(String),
    #[error("o armazenamento falhou ao concluir a operação")]
    Failed,
    #[error(transparent)]
    Local(#[from] StorageError),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct S3Config {
    pub bucket: String,
    pub region: String,
    pub prefix: String,
    pub endpoint: Option<String>,
    pub access_key_id: String,
}

impl S3Config {
    pub fn validate(&self) -> Result<(), RemoteError> {
        let allowed = |text: &str, extra: &str, max: usize| {
            !text.is_empty()
                && text.len() <= max
                && text
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || extra.contains(c))
        };
        if !allowed(&self.bucket, ".-_", 255) {
            return Err(RemoteError::InvalidConfig("bucket"));
        }
        if !allowed(&self.region, "-_", 64) {
            return Err(RemoteError::InvalidConfig("região"));
        }
        let safe_prefix = allowed(&self.prefix, "-_./", 512)
            && self
                .prefix
                .split('/')
                .all(|part| !part.is_empty() && part != "." && part != "..");
        if !safe_prefix {
            return Err(RemoteError::InvalidConfig(
                "prefixo; use pastas simples, sem / no começo ou no fim",
            ));
        }
        if self.access_key_id.is_empty()
            || self.access_key_id.len() > 256
            || !self.access_key_id.chars().all(|c| c.is_ascii_graphic())
        {
            return Err(RemoteError::InvalidConfig("chave de acesso"));
        }
        if let Some(endpoint) = &self.endpoint {
            check_endpoint(endpoint)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteBackup {
    pub name: String,
    pub engine: String,
    pub database: String,
    pub host: Option<String>,
    pub port: Option<u16>,
    pub created_at: OffsetDateTime,
    pub size_bytes: u64,
    pub sha256: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RemoteListing {
    pub backups: Vec<RemoteBackup>,
    pub ignored: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Retention {
    pub keep_last: usize,
    pub older_than_days: Option<u32>,
}

#[derive(Deserialize)]
struct ManifestOrigin {
    host: Option<String>,
    port: Option<u16>,
}

#[derive(Debug, Clone)]
pub struct RemoteStore {
    store: Arc<dyn ObjectStore>,
    prefix: ObjectPath,
}

impl RemoteStore {
    pub fn s3(config: &S3Config, secret_access_key: &str) -> Result<Self, RemoteError> {
        config.validate()?;
        if secret_access_key.is_empty() {
            return Err(RemoteError::InvalidConfig("chave secreta"));
        }
        let _ = rustls::crypto::ring::default_provider().install_default();
        let mut builder = AmazonS3Builder::new()
            .with_client_options(
                ClientOptions::new()
                    .with_connect_timeout(CONNECT_TIMEOUT)
                    .with_timeout(REQUEST_TIMEOUT),
            )
            .with_retry(RetryConfig {
                max_retries: MAX_RETRIES,
                ..RetryConfig::default()
            })
            .with_bucket_name(&config.bucket)
            .with_region(&config.region)
            .with_access_key_id(&config.access_key_id)
            .with_secret_access_key(secret_access_key)
            .with_checksum_algorithm(Checksum::SHA256);
        if let Some(endpoint) = &config.endpoint {
            builder = builder
                .with_endpoint(endpoint)
                .with_allow_http(endpoint.starts_with("http://"));
        }
        let store = builder
            .build()
            .map_err(|_| RemoteError::InvalidConfig("cliente S3"))?;
        Self::new(Arc::new(store), &config.prefix)
    }

    fn new(store: Arc<dyn ObjectStore>, prefix: &str) -> Result<Self, RemoteError> {
        let prefix =
            ObjectPath::parse(prefix).map_err(|_| RemoteError::InvalidConfig("prefixo"))?;
        Ok(Self { store, prefix })
    }

    pub async fn check(&self) -> Result<(), RemoteError> {
        self.store
            .list_with_delimiter(Some(&self.prefix))
            .await
            .map(|_| ())
            .map_err(|error| remote_error(&error, "bucket"))
    }

    pub async fn upload(
        &self,
        artifact: &Path,
        cancel: &AtomicBool,
    ) -> Result<RemoteBackup, RemoteError> {
        check_restore_source(artifact).await?;
        let manifest_path = metadata_path(artifact);
        let bytes = match tokio::fs::read(&manifest_path).await {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Err(RemoteError::MissingManifest);
            }
            Err(source) => return Err(io_error(&manifest_path)(source).into()),
        };
        let name = artifact
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default()
            .to_owned();
        let backup = described(&name, &bytes)?;
        let key = self.key(&name)?;
        let manifest_key = self.key(&format!("{name}{METADATA_SUFFIX}"))?;
        match self.store.head(&manifest_key).await {
            Ok(_) => return Err(RemoteError::AlreadyExists(name)),
            Err(object_store::Error::NotFound { .. }) => {}
            Err(error) => return Err(remote_error(&error, &name)),
        }

        self.send(artifact, &key, &backup, cancel).await?;
        let stored = self
            .store
            .head(&key)
            .await
            .map_err(|error| remote_error(&error, &name))?;
        if stored.size != backup.size_bytes {
            let _ = self.store.delete(&key).await;
            return Err(StorageError::SizeMismatch {
                expected: backup.size_bytes,
                actual: stored.size,
            }
            .into());
        }
        self.store
            .put(&manifest_key, PutPayload::from(bytes))
            .await
            .map_err(|error| remote_error(&error, &name))?;
        Ok(backup)
    }

    async fn send(
        &self,
        artifact: &Path,
        key: &ObjectPath,
        backup: &RemoteBackup,
        cancel: &AtomicBool,
    ) -> Result<(), RemoteError> {
        let mut file = File::open(artifact).await.map_err(io_error(artifact))?;
        let upload = self
            .store
            .put_multipart(key)
            .await
            .map_err(|error| remote_error(&error, &backup.name))?;
        let part = usize::try_from(part_size(backup.size_bytes)).unwrap_or(usize::MAX);
        let mut writer = WriteMultipart::new_with_chunk_size(upload, part);
        if let Err(error) = copy(&mut file, artifact, backup, &mut writer, cancel).await {
            let _ = writer.abort().await;
            return Err(error);
        }
        writer
            .finish()
            .await
            .map(|_| ())
            .map_err(|error| remote_error(&error, &backup.name))
    }

    pub async fn list(&self) -> Result<RemoteListing, RemoteError> {
        let objects = self
            .store
            .list_with_delimiter(Some(&self.prefix))
            .await
            .map_err(|error| remote_error(&error, "bucket"))?
            .objects;
        let sizes: HashMap<&str, u64> = objects
            .iter()
            .filter_map(|object| Some((object.location.filename()?, object.size)))
            .collect();
        let mut listing = RemoteListing::default();
        let mut described_objects = 0;
        for (name, size) in &sizes {
            let Some(artifact) = name.strip_suffix(METADATA_SUFFIX) else {
                continue;
            };
            if *size > MAX_MANIFEST_BYTES {
                continue;
            }
            let (_, backup) = match self.manifest(artifact).await {
                Ok(manifest) => manifest,
                Err(RemoteError::InvalidManifest(_) | RemoteError::NotFound(_)) => continue,
                Err(error) => return Err(error),
            };
            if sizes.get(artifact) == Some(&backup.size_bytes) {
                described_objects += 2;
                listing.backups.push(backup);
            }
        }
        listing.ignored = objects.len() - described_objects;
        listing.backups.sort_by(|left, right| {
            right
                .created_at
                .cmp(&left.created_at)
                .then_with(|| left.name.cmp(&right.name))
        });
        Ok(listing)
    }

    pub async fn describe(&self, name: &str) -> Result<RemoteBackup, RemoteError> {
        self.manifest(name).await.map(|(_, backup)| backup)
    }

    pub async fn download(
        &self,
        name: &str,
        directory: &Path,
        cancel: &AtomicBool,
    ) -> Result<PathBuf, RemoteError> {
        let (manifest, backup) = self.manifest(name).await?;
        let target = LocalTarget::new(directory).await?;
        let mut pending_manifest = target.begin(&format!("{name}{METADATA_SUFFIX}")).await?;
        let mut pending = target.begin(name).await?;
        let mut stream = self
            .store
            .get(&self.key(name)?)
            .await
            .map_err(|error| remote_error(&error, name))?
            .into_stream();
        while let Some(chunk) = stream.next().await {
            if cancel.load(Ordering::Relaxed) {
                return Err(StorageError::Canceled.into());
            }
            let chunk = chunk.map_err(|error| remote_error(&error, name))?;
            let mut bytes: &[u8] = &chunk;
            pending.copy_from(&mut bytes).await?;
            if pending.size_bytes > backup.size_bytes {
                break;
            }
        }
        ensure_same(
            &backup,
            pending.size_bytes,
            &to_hex(&pending.hasher.clone().finalize()),
        )?;
        pending_manifest.copy_from(&mut manifest.as_slice()).await?;
        let stored_manifest = pending_manifest.commit().await?;
        match pending.commit().await {
            Ok(artifact) => Ok(artifact.path),
            Err(error) => {
                let _ = tokio::fs::remove_file(&stored_manifest.path).await;
                Err(error.into())
            }
        }
    }

    pub async fn delete(&self, backup: &RemoteBackup) -> Result<(), RemoteError> {
        for name in [
            backup.name.clone(),
            format!("{}{METADATA_SUFFIX}", backup.name),
        ] {
            match self.store.delete(&self.key(&name)?).await {
                Ok(()) | Err(object_store::Error::NotFound { .. }) => {}
                Err(error) => return Err(remote_error(&error, &name)),
            }
        }
        Ok(())
    }

    async fn manifest(&self, name: &str) -> Result<(Vec<u8>, RemoteBackup), RemoteError> {
        let key = self.key(&format!("{name}{METADATA_SUFFIX}"))?;
        let found = self
            .store
            .get(&key)
            .await
            .map_err(|error| remote_error(&error, name))?;
        if found.meta.size > MAX_MANIFEST_BYTES {
            return Err(RemoteError::InvalidManifest(name.to_owned()));
        }
        let bytes = found
            .bytes()
            .await
            .map_err(|error| remote_error(&error, name))?
            .to_vec();
        let backup = described(name, &bytes)?;
        Ok((bytes, backup))
    }

    fn key(&self, name: &str) -> Result<ObjectPath, RemoteError> {
        if !is_bare_file_name(name)
            || name.len() > MAX_NAME_BYTES
            || name.chars().any(char::is_control)
        {
            return Err(RemoteError::NotFound(name.escape_debug().to_string()));
        }
        ObjectPath::parse(format!("{}/{name}", self.prefix))
            .map_err(|_| RemoteError::NotFound(name.escape_debug().to_string()))
    }
}

#[must_use]
pub fn expired(
    backups: &[RemoteBackup],
    retention: Retention,
    now: OffsetDateTime,
) -> Vec<RemoteBackup> {
    let mut sorted: Vec<&RemoteBackup> = backups.iter().collect();
    sorted.sort_by_key(|backup| std::cmp::Reverse(backup.created_at));
    let mut kept = HashMap::new();
    let mut expired = Vec::new();
    for backup in sorted {
        let group = (
            backup.engine.as_str(),
            backup.database.as_str(),
            backup.host.as_deref(),
            backup.port,
        );
        let count = kept.entry(group).or_insert(0_usize);
        if *count < retention.keep_last.max(1) {
            *count += 1;
            continue;
        }
        let old_enough = retention
            .older_than_days
            .is_none_or(|days| now - backup.created_at > time::Duration::days(i64::from(days)));
        if old_enough {
            expired.push(backup.clone());
        }
    }
    expired
}

async fn copy(
    file: &mut File,
    path: &Path,
    backup: &RemoteBackup,
    writer: &mut WriteMultipart,
    cancel: &AtomicBool,
) -> Result<(), RemoteError> {
    let mut hasher = Sha256::new();
    let mut size = 0_u64;
    let mut buffer = vec![0_u8; 256 * 1024];
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(StorageError::Canceled.into());
        }
        let read = file.read(&mut buffer).await.map_err(io_error(path))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
        size += read as u64;
        writer
            .wait_for_capacity(MAX_CONCURRENT_PARTS)
            .await
            .map_err(|error| remote_error(&error, &backup.name))?;
        writer.write(&buffer[..read]);
    }
    ensure_same(backup, size, &to_hex(&hasher.finalize()))
}

fn ensure_same(backup: &RemoteBackup, size: u64, sha256: &str) -> Result<(), RemoteError> {
    if size != backup.size_bytes {
        return Err(StorageError::SizeMismatch {
            expected: backup.size_bytes,
            actual: size,
        }
        .into());
    }
    if sha256 != backup.sha256 {
        return Err(StorageError::ChecksumMismatch {
            expected: backup.sha256.clone(),
            actual: sha256.to_owned(),
        }
        .into());
    }
    Ok(())
}

fn described(name: &str, bytes: &[u8]) -> Result<RemoteBackup, RemoteError> {
    let invalid = || RemoteError::InvalidManifest(name.escape_debug().to_string());
    let StoredMetadata {
        engine,
        file_name,
        sha256,
        size_bytes,
        database,
        created_at,
        ..
    } = parse_manifest(bytes).map_err(|_| invalid())?;
    let origin: ManifestOrigin = serde_json::from_slice(bytes).map_err(|_| invalid())?;
    if file_name != name {
        return Err(invalid());
    }
    Ok(RemoteBackup {
        name: file_name,
        engine,
        database,
        host: origin.host,
        port: origin.port,
        created_at: OffsetDateTime::parse(&created_at, &Rfc3339).map_err(|_| invalid())?,
        size_bytes,
        sha256,
    })
}

fn part_size(size: u64) -> u64 {
    MIN_PART_BYTES.max(size.div_ceil(MAX_PARTS))
}

fn check_endpoint(endpoint: &str) -> Result<(), RemoteError> {
    let invalid = Err(RemoteError::InvalidConfig(
        "endpoint; use https://host[:porta], sem usuário, caminho ou parâmetros (http só em localhost)",
    ));
    let (secure, authority) = match (
        endpoint.strip_prefix("https://"),
        endpoint.strip_prefix("http://"),
    ) {
        (Some(rest), _) => (true, rest),
        (_, Some(rest)) => (false, rest),
        _ => return invalid,
    };
    if authority.is_empty()
        || !authority
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || ".-:[]".contains(c))
    {
        return invalid;
    }
    let host = if authority.starts_with('[') {
        authority.split(']').next().unwrap_or_default()
    } else {
        authority.split(':').next().unwrap_or_default()
    };
    if secure || ["localhost", "127.0.0.1", "[::1"].contains(&host) {
        Ok(())
    } else {
        invalid
    }
}

fn remote_error(error: &object_store::Error, name: &str) -> RemoteError {
    match error {
        object_store::Error::NotFound { .. } => RemoteError::NotFound(name.to_owned()),
        object_store::Error::AlreadyExists { .. } => RemoteError::AlreadyExists(name.to_owned()),
        object_store::Error::PermissionDenied { .. }
        | object_store::Error::Unauthenticated { .. } => RemoteError::AccessDenied,
        _ if is_network(error) => RemoteError::Unreachable,
        _ => RemoteError::Failed,
    }
}

fn is_network(error: &object_store::Error) -> bool {
    let mut current = error.source();
    while let Some(source) = current {
        if let Some(http) = source.downcast_ref::<HttpError>() {
            return matches!(
                http.kind(),
                HttpErrorKind::Connect
                    | HttpErrorKind::Request
                    | HttpErrorKind::Timeout
                    | HttpErrorKind::Interrupted
            );
        }
        current = source.source();
    }
    false
}

#[cfg(test)]
mod tests {
    use object_store::memory::InMemory;
    use tempfile::TempDir;
    use time::macros::datetime;

    use super::*;

    static NEVER: AtomicBool = AtomicBool::new(false);

    struct Scenario {
        dir: TempDir,
        store: Arc<InMemory>,
        remote: RemoteStore,
    }

    impl Scenario {
        fn new() -> Self {
            let store = Arc::new(InMemory::new());
            let remote =
                RemoteStore::new(Arc::clone(&store) as Arc<dyn ObjectStore>, "prod/app").unwrap();
            Self {
                dir: TempDir::new().unwrap(),
                store,
                remote,
            }
        }

        fn artifact(&self, name: &str, day: u8, content: &[u8]) -> PathBuf {
            let path = self.dir.path().join(name);
            let manifest = serde_json::json!({
                "manifest_version": 2,
                "tool": { "name": "dbu", "version": "0.5.0" },
                "engine": "postgres",
                "format": "custom",
                "file_name": name,
                "sha256": to_hex(&Sha256::digest(content)),
                "size_bytes": content.len(),
                "database": "app",
                "host": "localhost",
                "port": 5432,
                "server_version": "16.4",
                "created_at": format!("2026-12-{day:02}T02:30:00Z"),
                "execution_id": name,
            });
            for (path, bytes) in [
                (path.clone(), content.to_vec()),
                (metadata_path(&path), manifest.to_string().into_bytes()),
            ] {
                std::fs::write(&path, bytes).unwrap();
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))
                        .unwrap();
                }
            }
            path
        }

        async fn keys(&self) -> Vec<String> {
            let mut keys: Vec<String> = self
                .store
                .list(None)
                .map(|object| object.unwrap().location.to_string())
                .collect()
                .await;
            keys.sort();
            keys
        }
    }

    fn config() -> S3Config {
        S3Config {
            bucket: "backups".to_owned(),
            region: "us-east-1".to_owned(),
            prefix: "prod/app".to_owned(),
            endpoint: None,
            access_key_id: "AKIAEXEMPLO".to_owned(),
        }
    }

    #[tokio::test]
    async fn a_backup_goes_up_in_parts_and_comes_back_identical() {
        let scenario = Scenario::new();
        let content = vec![7_u8; usize::try_from(MIN_PART_BYTES).unwrap() + 1024];
        let artifact = scenario.artifact("app-1.dump", 1, &content);

        let sent = scenario.remote.upload(&artifact, &NEVER).await.unwrap();
        assert_eq!(scenario.remote.list().await.unwrap().backups, [sent]);
        assert!(matches!(
            scenario.remote.upload(&artifact, &NEVER).await,
            Err(RemoteError::AlreadyExists(_))
        ));

        let out = scenario.dir.path().join("baixados");
        let path = scenario
            .remote
            .download("app-1.dump", &out, &NEVER)
            .await
            .unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), content);
        assert!(metadata_path(&path).exists());
    }

    #[tokio::test]
    async fn a_changed_or_canceled_upload_publishes_nothing() {
        let scenario = Scenario::new();
        let artifact = scenario.artifact("app-1.dump", 1, b"original");
        std::fs::write(&artifact, b"alterado").unwrap();
        assert!(matches!(
            scenario.remote.upload(&artifact, &NEVER).await,
            Err(RemoteError::Local(StorageError::ChecksumMismatch { .. }))
        ));

        let artifact = scenario.artifact("app-2.dump", 2, b"original");
        assert!(matches!(
            scenario
                .remote
                .upload(&artifact, &AtomicBool::new(true))
                .await,
            Err(RemoteError::Local(StorageError::Canceled))
        ));
        std::fs::remove_file(metadata_path(&artifact)).unwrap();
        assert!(matches!(
            scenario.remote.upload(&artifact, &NEVER).await,
            Err(RemoteError::MissingManifest)
        ));
        assert!(scenario.keys().await.is_empty());
    }

    #[tokio::test]
    async fn a_corrupted_object_is_not_published_by_the_download() {
        let scenario = Scenario::new();
        let artifact = scenario.artifact("app-1.dump", 1, b"original");
        scenario.remote.upload(&artifact, &NEVER).await.unwrap();
        scenario
            .store
            .put(
                &ObjectPath::from("prod/app/app-1.dump"),
                PutPayload::from_static(b"trocado!"),
            )
            .await
            .unwrap();

        let out = scenario.dir.path().join("baixados");
        let error = scenario
            .remote
            .download("app-1.dump", &out, &NEVER)
            .await
            .unwrap_err();

        assert!(matches!(
            error,
            RemoteError::Local(StorageError::ChecksumMismatch { .. })
        ));
        assert_eq!(std::fs::read_dir(&out).unwrap().count(), 0);
        assert!(matches!(
            scenario.remote.download("../segredo", &out, &NEVER).await,
            Err(RemoteError::NotFound(_))
        ));
    }

    #[tokio::test]
    async fn retention_only_touches_described_backups_inside_the_prefix() {
        let scenario = Scenario::new();
        for day in 1..=4 {
            let artifact = scenario.artifact(&format!("app-{day}.dump"), day, b"dump");
            scenario.remote.upload(&artifact, &NEVER).await.unwrap();
        }
        let foreign = [
            "outro/app-0.dump",
            "prod/app/anotacoes.txt",
            "prod/app/sub/app-0.dump",
            "prod/app2/app-0.dump",
        ];
        for key in foreign {
            scenario
                .store
                .put(&ObjectPath::from(key), PutPayload::from_static(b"x"))
                .await
                .unwrap();
        }

        let listing = scenario.remote.list().await.unwrap();
        assert_eq!(listing.ignored, 1);
        let retention = Retention {
            keep_last: 1,
            older_than_days: Some(2),
        };
        let now = datetime!(2026-12-04 12:00 UTC);
        let selected = expired(&listing.backups, retention, now);
        let names: Vec<&str> = selected.iter().map(|b| b.name.as_str()).collect();
        assert_eq!(names, ["app-2.dump", "app-1.dump"]);
        for backup in &selected {
            scenario.remote.delete(backup).await.unwrap();
        }

        let keys = scenario.keys().await;
        assert!(foreign.iter().all(|key| keys.contains(&(*key).to_owned())));
        assert_eq!(keys.len(), foreign.len() + 4);
        let everything = Retention {
            keep_last: 0,
            older_than_days: None,
        };
        let left = scenario.remote.list().await.unwrap().backups;
        assert_eq!(expired(&left, everything, now).len(), 1);
    }

    #[test]
    fn the_configuration_is_validated_before_any_request() {
        config().validate().unwrap();
        for endpoint in [
            "http://localhost:9000",
            "http://[::1]:9000",
            "https://conta.r2.cloudflarestorage.com",
        ] {
            let config = S3Config {
                endpoint: Some(endpoint.to_owned()),
                ..config()
            };
            config.validate().unwrap();
        }
        for endpoint in [
            "http://s3.exemplo.com",
            "http://localhost.exemplo.com",
            "https://usuario:senha@s3.exemplo.com",
            "https://s3.exemplo.com/caminho",
            "ftp://s3.exemplo.com",
        ] {
            let config = S3Config {
                endpoint: Some(endpoint.to_owned()),
                ..config()
            };
            assert!(config.validate().is_err(), "{endpoint}");
        }
        for prefix in ["", "/", "a//b", "../a", "a/"] {
            let config = S3Config {
                prefix: prefix.to_owned(),
                ..config()
            };
            assert!(config.validate().is_err(), "{prefix}");
        }
        assert!(RemoteStore::s3(&config(), "").is_err());
    }

    #[test]
    fn huge_backups_stay_below_the_part_limit() {
        assert_eq!(part_size(1), MIN_PART_BYTES);
        let size = 5 * 1024 * 1024 * 1024 * 1024;
        assert!(size / part_size(size) <= MAX_PARTS);
    }
}
