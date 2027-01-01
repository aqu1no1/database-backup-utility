use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use database_backup_core::{CredentialStore, Password, read_keyring, read_password_file};
use database_backup_history::{History, HistoryError, SlackWebhook};
use reqwest::header::CONTENT_TYPE;
use reqwest::redirect::Policy;
use reqwest::{Client, Url};

use crate::schedules::ScheduleRun;
use crate::{ErrorCode, OperationError};

const ACCOUNT: &str = "slack:webhook";
const SLACK_HOSTS: [&str; 2] = ["hooks.slack.com", "hooks.slack-gov.com"];
const SLACK_PATH: &str = "/services/";
const LOOPBACK: &str = "127.0.0.1";
const TIMEOUT: Duration = Duration::from_secs(10);
const TEST_MESSAGE: &str = "Teste do Database Backup Utility: os avisos de falha estão ativos.";

pub fn check_webhook(webhook: &Password) -> Result<(), OperationError> {
    parse(webhook).map(|_| ())
}

pub fn save(
    history: &History,
    keychain: &dyn CredentialStore,
    config: &SlackWebhook,
    webhook: &Password,
) -> Result<(), OperationError> {
    check_webhook(webhook)?;
    let previous = history.slack_webhook().map_err(internal)?;
    if config.keyring {
        keychain
            .set(ACCOUNT, webhook)
            .map_err(|error| OperationError::secret(&error))?;
    }
    history.save_slack_webhook(config).map_err(internal)?;
    if !config.keyring && previous.is_some_and(|previous| previous.keyring) {
        keychain
            .delete(ACCOUNT)
            .map_err(|error| OperationError::secret(&error))?;
    }
    Ok(())
}

pub fn remove(history: &History, keychain: &dyn CredentialStore) -> Result<bool, OperationError> {
    let Some(config) = history.slack_webhook().map_err(internal)? else {
        return Ok(false);
    };
    history.remove_slack_webhook().map_err(internal)?;
    if config.keyring {
        keychain
            .delete(ACCOUNT)
            .map_err(|error| OperationError::secret(&error))?;
    }
    Ok(true)
}

pub fn open(
    history: &History,
    keychain: &dyn CredentialStore,
) -> Result<Option<Password>, OperationError> {
    let Some(config) = history.slack_webhook().map_err(internal)? else {
        return Ok(None);
    };
    match &config.credential_file {
        Some(file) => read_password_file(Path::new(file)),
        None => read_keyring(keychain, ACCOUNT).map(|(webhook, _)| webhook),
    }
    .map(Some)
    .map_err(|error| OperationError::secret(&error))
}

pub async fn send_test(webhook: &Password) -> Result<(), OperationError> {
    send(webhook, TEST_MESSAGE).await
}

pub async fn notify_failures<K>(
    history_path: PathBuf,
    keychain: K,
    runs: &[ScheduleRun],
) -> Result<bool, OperationError>
where
    K: CredentialStore + Send + 'static,
{
    let Some(message) = failure_message(runs) else {
        return Ok(false);
    };
    let webhook = tokio::task::spawn_blocking(move || {
        let history = History::open(&history_path).map_err(internal)?;
        open(&history, &keychain)
    })
    .await
    .map_err(|error| OperationError::internal(&error))??;
    let Some(webhook) = webhook else {
        return Ok(false);
    };
    send(&webhook, &message).await?;
    Ok(true)
}

fn failure_message(runs: &[ScheduleRun]) -> Option<String> {
    let mut lines = String::new();
    let mut failed = 0;
    for run in runs {
        let Some(code) = run
            .error_code
            .filter(|code| *code != ErrorCode::Canceled.as_str())
        else {
            continue;
        };
        failed += 1;
        let _ = write!(
            lines,
            "\n• {} (conexão {}): {code}",
            run.schedule, run.connection
        );
    }
    (failed > 0).then(|| format!("Backups agendados com falha: {failed}{lines}"))
}

async fn send(webhook: &Password, text: &str) -> Result<(), OperationError> {
    let url = parse(webhook)?;
    let _ = rustls::crypto::ring::default_provider().install_default();
    let client = Client::builder()
        .redirect(Policy::none())
        .timeout(TIMEOUT)
        .build()
        .map_err(|_| {
            OperationError::new(
                ErrorCode::Internal,
                "não foi possível preparar o envio ao Slack",
            )
        })?;
    let status = client
        .post(url)
        .header(CONTENT_TYPE, "application/json")
        .body(serde_json::json!({ "text": text }).to_string())
        .send()
        .await
        .map_err(|_| {
            OperationError::new(ErrorCode::Unreachable, "não foi possível alcançar o Slack")
        })?
        .status();
    if status.is_success() {
        Ok(())
    } else if status.is_client_error() {
        Err(OperationError::new(
            ErrorCode::AuthFailed,
            format!("o Slack recusou o webhook (HTTP {})", status.as_u16()),
        ))
    } else {
        Err(OperationError::new(
            ErrorCode::Unreachable,
            format!("o Slack não aceitou a mensagem (HTTP {})", status.as_u16()),
        ))
    }
}

fn parse(webhook: &Password) -> Result<Url, OperationError> {
    Url::parse(webhook.expose())
        .ok()
        .filter(|url| {
            let host = url.host_str().unwrap_or_default();
            let slack =
                url.scheme() == "https" && url.port().is_none() && SLACK_HOSTS.contains(&host);
            let local = url.scheme() == "http" && host == LOOPBACK;
            (slack || local)
                && url.username().is_empty()
                && url.password().is_none()
                && url.path().starts_with(SLACK_PATH)
        })
        .ok_or_else(|| {
            OperationError::new(
                ErrorCode::InvalidInput,
                "o webhook deve ser um endereço https://hooks.slack.com/services/...",
            )
        })
}

fn internal(error: HistoryError) -> OperationError {
    OperationError::internal(&error)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use database_backup_history::DATABASE_FILE;
    use keyring_core::mock;
    use tempfile::TempDir;

    use super::*;
    use crate::keychain::Keychain;

    const WEBHOOK: &str = "https://hooks.slack.com/services/T000/B000/exemplo-secreto";

    fn run(schedule: &str, error_code: Option<&'static str>) -> ScheduleRun {
        ScheduleRun {
            schedule: schedule.to_owned(),
            connection: "prod".to_owned(),
            error_code,
        }
    }

    #[test]
    fn only_failures_are_reported_with_names_and_codes() {
        assert_eq!(
            failure_message(&[run("ok", None), run("parado", Some("cancelled"))]),
            None
        );
        assert_eq!(
            failure_message(&[
                run("ok", None),
                run("noite", Some("unreachable")),
                run("semanal", Some("missed")),
            ])
            .unwrap(),
            "Backups agendados com falha: 2\n• noite (conexão prod): unreachable\n• semanal (conexão prod): missed"
        );
    }

    #[test]
    fn only_slack_webhooks_are_accepted_and_the_address_is_not_repeated() {
        check_webhook(&Password::new(WEBHOOK.to_owned())).unwrap();
        for address in [
            "",
            "hooks.slack.com/services/x",
            "http://hooks.slack.com/services/x",
            "https://hooks.slack.com.example.org/services/x",
            "https://user:pass@hooks.slack.com/services/x",
            "https://hooks.slack.com:8443/services/x",
            "https://hooks.slack.com/outro",
            "https://example.org/services/exemplo-secreto",
        ] {
            let error = check_webhook(&Password::new(address.to_owned())).unwrap_err();
            assert_eq!(error.code(), ErrorCode::InvalidInput, "{address}");
            assert!(!error.message().contains("exemplo-secreto"));
        }
    }

    #[test]
    fn the_webhook_stays_in_the_keychain_and_leaves_when_replaced() {
        let dir = TempDir::new().unwrap();
        let history = History::open(&dir.path().join(DATABASE_FILE)).unwrap();
        let store: Arc<keyring_core::CredentialStore> = mock::Store::new().unwrap();
        let keychain = Keychain::with_store(store);
        let webhook = Password::new(WEBHOOK.to_owned());
        let saved = SlackWebhook {
            credential_file: None,
            keyring: true,
        };
        save(&history, &keychain, &saved, &webhook).unwrap();
        assert_eq!(
            open(&history, &keychain).unwrap().unwrap().expose(),
            WEBHOOK
        );
        for entry in std::fs::read_dir(dir.path()).unwrap() {
            let bytes = std::fs::read(entry.unwrap().path()).unwrap();
            assert!(
                !bytes
                    .windows(b"exemplo-secreto".len())
                    .any(|part| part == b"exemplo-secreto")
            );
        }

        let file = SlackWebhook {
            credential_file: Some("/nao/existe/slack.url".to_owned()),
            keyring: false,
        };
        save(&history, &keychain, &file, &webhook).unwrap();
        assert!(keychain.get(ACCOUNT).unwrap().is_none());
        assert!(open(&history, &keychain).is_err());
        assert!(remove(&history, &keychain).unwrap());
        assert!(!remove(&history, &keychain).unwrap());
        assert!(open(&history, &keychain).unwrap().is_none());
    }
}
