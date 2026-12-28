use std::error::Error;

use database_backup_adapters::postgres::ConnectionError;
use database_backup_core::SecretError;
use database_backup_storage::StorageError;
use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorCode {
    InvalidInput,
    AuthFailed,
    DatabaseNotFound,
    Unreachable,
    TlsFailed,
    ToolUnavailable,
    EngineMismatch,
    ServerMismatch,
    BackupFailed,
    Canceled,
    BackupMissing,
    BackupCorrupted,
    ChecksumMissing,
    BackupIncompatible,
    AgeKeyMismatch,
    RestoreFailed,
    ConfirmationRequired,
    KeychainUnavailable,
    RemoteFailed,
    Internal,
}

impl ErrorCode {
    pub const ALL: [Self; 20] = [
        Self::InvalidInput,
        Self::AuthFailed,
        Self::DatabaseNotFound,
        Self::Unreachable,
        Self::TlsFailed,
        Self::ToolUnavailable,
        Self::EngineMismatch,
        Self::ServerMismatch,
        Self::BackupFailed,
        Self::Canceled,
        Self::BackupMissing,
        Self::BackupCorrupted,
        Self::ChecksumMissing,
        Self::BackupIncompatible,
        Self::AgeKeyMismatch,
        Self::RestoreFailed,
        Self::ConfirmationRequired,
        Self::KeychainUnavailable,
        Self::RemoteFailed,
        Self::Internal,
    ];

    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::InvalidInput => "invalid_input",
            Self::AuthFailed => "auth_failed",
            Self::DatabaseNotFound => "database_not_found",
            Self::Unreachable => "unreachable",
            Self::TlsFailed => "tls_failed",
            Self::ToolUnavailable => "tool_unavailable",
            Self::EngineMismatch | Self::ServerMismatch => "engine_mismatch",
            Self::BackupFailed => "backup_failed",
            Self::Canceled => "cancelled",
            Self::BackupMissing => "backup_missing",
            Self::BackupCorrupted => "backup_corrupted",
            Self::ChecksumMissing => "checksum_missing",
            Self::BackupIncompatible => "backup_incompatible",
            Self::AgeKeyMismatch => "age_key_mismatch",
            Self::RestoreFailed => "restore_failed",
            Self::ConfirmationRequired => "confirmation_required",
            Self::KeychainUnavailable => "keychain_unavailable",
            Self::RemoteFailed => "remote_failed",
            Self::Internal => "internal",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{message}")]
pub struct OperationError {
    code: ErrorCode,
    message: String,
    reason: Option<&'static str>,
}

impl OperationError {
    #[must_use]
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            reason: None,
        }
    }

    #[must_use]
    pub(crate) fn with_reason(mut self, reason: &'static str) -> Self {
        self.reason = Some(reason);
        self
    }

    #[must_use]
    pub fn reason(&self) -> Option<&'static str> {
        self.reason
    }

    #[must_use]
    pub fn code(&self) -> ErrorCode {
        self.code
    }

    #[must_use]
    pub fn message(&self) -> &str {
        &self.message
    }

    #[must_use]
    pub fn secret(error: &SecretError) -> Self {
        let code = match error {
            SecretError::KeychainUnavailable(_) => ErrorCode::KeychainUnavailable,
            _ => ErrorCode::InvalidInput,
        };
        Self::new(code, error.to_string())
    }

    pub(crate) fn from_source(code: ErrorCode, error: &dyn Error) -> Self {
        Self::new(code, describe(error))
    }

    pub(crate) fn internal(error: &dyn Error) -> Self {
        Self::from_source(ErrorCode::Internal, error)
    }

    pub(crate) fn connection(error: &ConnectionError) -> Self {
        let code = match error {
            ConnectionError::AuthenticationFailed { .. } => ErrorCode::AuthFailed,
            ConnectionError::DatabaseNotFound { .. } => ErrorCode::DatabaseNotFound,
            ConnectionError::Unreachable { .. } | ConnectionError::Timeout { .. } => {
                ErrorCode::Unreachable
            }
            ConnectionError::Tls { .. } => ErrorCode::TlsFailed,
            ConnectionError::Other { .. } => ErrorCode::Internal,
        };
        Self::new(code, error.to_string())
    }

    pub(crate) fn source_file(error: &StorageError) -> Self {
        let code = match error {
            StorageError::SourceNotFound(_) => ErrorCode::BackupMissing,
            StorageError::Unreadable
            | StorageError::ContentMismatch(_)
            | StorageError::ChecksumMismatch { .. }
            | StorageError::SizeMismatch { .. } => ErrorCode::BackupCorrupted,
            _ => ErrorCode::BackupIncompatible,
        };
        Self::from_source(code, error)
    }
}

#[must_use]
pub fn describe(error: &dyn Error) -> String {
    let mut message = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        message.push_str(": ");
        message.push_str(&cause.to_string());
        source = cause.source();
    }
    message
}

#[cfg(test)]
mod tests {
    use super::*;

    fn position(code: ErrorCode) -> usize {
        match code {
            ErrorCode::InvalidInput => 0,
            ErrorCode::AuthFailed => 1,
            ErrorCode::DatabaseNotFound => 2,
            ErrorCode::Unreachable => 3,
            ErrorCode::TlsFailed => 4,
            ErrorCode::ToolUnavailable => 5,
            ErrorCode::EngineMismatch => 6,
            ErrorCode::ServerMismatch => 7,
            ErrorCode::BackupFailed => 8,
            ErrorCode::Canceled => 9,
            ErrorCode::BackupMissing => 10,
            ErrorCode::BackupCorrupted => 11,
            ErrorCode::ChecksumMissing => 12,
            ErrorCode::BackupIncompatible => 13,
            ErrorCode::AgeKeyMismatch => 14,
            ErrorCode::RestoreFailed => 15,
            ErrorCode::ConfirmationRequired => 16,
            ErrorCode::KeychainUnavailable => 17,
            ErrorCode::RemoteFailed => 18,
            ErrorCode::Internal => 19,
        }
    }

    #[test]
    fn all_lists_every_code_exactly_once() {
        for (index, code) in ErrorCode::ALL.into_iter().enumerate() {
            assert_eq!(position(code), index, "{}", code.as_str());
        }
    }

    #[test]
    fn only_an_unreachable_keychain_gets_its_own_code() {
        let offline =
            OperationError::secret(&SecretError::KeychainUnavailable("sem D-Bus".to_owned()));
        assert_eq!(offline.code().as_str(), "keychain_unavailable");
        assert!(offline.message().contains("--password-file"));

        let missing = OperationError::secret(&SecretError::KeychainMissing("prod".to_owned()));
        assert_eq!(missing.code(), ErrorCode::InvalidInput);
    }
}
