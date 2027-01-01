use std::io::IsTerminal;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Args, Subcommand};
use database_backup_core::{Password, read_env, read_password_file};
use database_backup_history::{History, SlackWebhook};
use database_backup_operations::keychain::Keychain;
use database_backup_operations::{OperationError, notifications};
use serde::Serialize;

use crate::output::{fail, success};
use crate::{describe, exit, fail_with};

const WEBHOOK_ENV: &str = "DBU_SLACK_WEBHOOK_URL";

#[derive(Debug, Subcommand)]
pub enum NotifyCommand {
    #[command(
        about = "Avisa no Slack quando um backup agendado falha ou perde o horário.",
        after_help = "Exemplos:
  dbu notify slack --webhook-file ~/.config/dbu/slack.url
  dbu notify slack --save-webhook

O endereço do webhook é um segredo: quem o tem pode publicar no canal. --save-webhook pede o endereço (ou lê
DBU_SLACK_WEBHOOK_URL) e o guarda no keychain do sistema. Uma mensagem de teste é enviada antes de salvar."
    )]
    Slack(SlackArgs),
    #[command(about = "Mostra se os avisos estão ativos, sem mostrar o webhook.")]
    Status,
    #[command(about = "Envia uma mensagem de teste.")]
    Test,
    #[command(about = "Desliga os avisos e apaga o webhook do keychain.")]
    Remove,
}

#[derive(Debug, Args)]
pub struct SlackArgs {
    #[arg(
        long,
        value_name = "ARQUIVO",
        conflicts_with = "save_webhook",
        required_unless_present = "save_webhook",
        help = "Arquivo com o endereço do webhook (permissão 600 ou 400)"
    )]
    webhook_file: Option<PathBuf>,
    #[arg(long, help = "Pede o endereço e o guarda no keychain do sistema")]
    save_webhook: bool,
    #[arg(long, help = "Salva sem enviar a mensagem de teste")]
    no_test: bool,
}

#[derive(Serialize)]
struct Sent {
    sent: bool,
}

#[derive(Serialize)]
struct Status {
    slack: bool,
    source: Option<&'static str>,
}

pub async fn run(command: NotifyCommand) -> ExitCode {
    let result = match command {
        NotifyCommand::Slack(args) => slack(args).await,
        NotifyCommand::Status => status(),
        NotifyCommand::Test => test().await,
        NotifyCommand::Remove => remove(),
    };
    result.unwrap_or_else(|code| code)
}

async fn slack(args: SlackArgs) -> Result<ExitCode, ExitCode> {
    let (config, webhook) = match args.webhook_file {
        Some(file) => {
            let path = std::path::absolute(&file)
                .ok()
                .and_then(|path| path.to_str().map(str::to_owned))
                .ok_or_else(|| {
                    fail(
                        exit::INVALID_INPUT,
                        &format!("caminho inválido: {}", file.display()),
                    )
                })?;
            let webhook = read_password_file(&file)
                .map_err(|error| fail(exit::INVALID_INPUT, &describe(&error)))?;
            let config = SlackWebhook {
                credential_file: Some(path),
                keyring: false,
            };
            (config, webhook)
        }
        None => {
            let config = SlackWebhook {
                credential_file: None,
                keyring: true,
            };
            (config, ask_webhook()?)
        }
    };
    notifications::check_webhook(&webhook).map_err(operation)?;
    if !args.no_test {
        notifications::send_test(&webhook)
            .await
            .map_err(operation)?;
    }
    notifications::save(&history()?, &Keychain::system(), &config, &webhook).map_err(operation)?;
    Ok(success(
        &view(Some(&config)),
        "Avisos de falha no Slack ativados.",
    ))
}

fn ask_webhook() -> Result<Password, ExitCode> {
    if let Some(webhook) = read_env(WEBHOOK_ENV) {
        return Ok(webhook);
    }
    if !std::io::stdin().is_terminal() {
        return Err(fail(
            exit::INVALID_INPUT,
            &format!("defina {WEBHOOK_ENV} ou execute em um terminal interativo"),
        ));
    }
    rpassword::prompt_password("Endereço do webhook do Slack: ")
        .ok()
        .filter(|value| !value.is_empty())
        .map(Password::new)
        .ok_or_else(|| fail(exit::INVALID_INPUT, "o webhook não foi informado"))
}

fn status() -> Result<ExitCode, ExitCode> {
    let config = history()?
        .slack_webhook()
        .map_err(|error| fail(exit::FAILURE, &describe(&error)))?;
    let text = match &config {
        Some(config) if config.keyring => "Avisos no Slack ativos (webhook no keychain).",
        Some(_) => "Avisos no Slack ativos (webhook em arquivo).",
        None => "Avisos desligados.",
    };
    Ok(success(&view(config.as_ref()), text))
}

async fn test() -> Result<ExitCode, ExitCode> {
    let webhook = notifications::open(&history()?, &Keychain::system())
        .map_err(operation)?
        .ok_or_else(|| {
            fail(
                exit::INVALID_INPUT,
                "os avisos estão desligados; use dbu notify slack",
            )
        })?;
    notifications::send_test(&webhook)
        .await
        .map_err(operation)?;
    Ok(success(&Sent { sent: true }, "Mensagem de teste enviada."))
}

fn remove() -> Result<ExitCode, ExitCode> {
    let removed = notifications::remove(&history()?, &Keychain::system()).map_err(operation)?;
    let text = if removed {
        "Avisos desligados."
    } else {
        "Os avisos já estavam desligados."
    };
    Ok(success(&view(None), text))
}

fn view(config: Option<&SlackWebhook>) -> Status {
    Status {
        slack: config.is_some(),
        source: config.map(|config| if config.keyring { "keychain" } else { "file" }),
    }
}

fn history() -> Result<History, ExitCode> {
    History::default_path()
        .and_then(|path| History::open(&path))
        .map_err(|error| fail(exit::FAILURE, &describe(&error)))
}

fn operation(error: OperationError) -> ExitCode {
    fail_with(&error)
}
