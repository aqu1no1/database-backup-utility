# Agendamento

Os agendamentos ficam no histórico local (tabela `schedules`) e rodam com o app desktop fechado. O
agendador do sistema chama `dbu schedule run` a cada minuto; o comando executa o que venceu e sai. Fuso,
dias e janela são calculados pela CLI, então a configuração do sistema é a mesma em qualquer agendador.

## Criar e instalar (Linux com systemd)

```bash
dbu connection add prod -d app -u backup --password-file ~/.config/dbu/prod.pass
dbu schedule add noite prod --at 02:30
dbu schedule add semanal prod --at 03:00 --days mon,thu --timezone America/Sao_Paulo --compress
dbu schedule install                       # uma vez só
loginctl enable-linger                     # para rodar também sem sessão aberta
```

`install` grava `database-backup-utility.service` e `.timer` em `~/.config/systemd/user/` e ativa o timer.
Rode de novo se o binário `dbu` mudar de pasta. Se `DBU_DATA_DIR` estiver definido na hora, o serviço usa
a mesma pasta. Nenhuma senha vai para esses arquivos.

## Acompanhar, pausar e remover

```bash
dbu schedule list                          # próxima execução e último resultado
dbu schedule runs noite                    # execuções, com o código do erro das que falharam
dbu schedule pause noite                   # e resume, para voltar no próximo horário
dbu schedule remove noite                  # não apaga backups nem histórico; -y confirma
dbu schedule uninstall                     # para tudo, mantendo os agendamentos salvos
journalctl --user -u database-backup-utility
```

O desktop mostra a mesma lista em **Agendamentos** e permite criar, pausar, remover e ativar ou desativar o
timer. O `.deb` já traz o `dbu`; o app só usa o que está na própria pasta, nunca um do `PATH`.

## Opções de `schedule add`

| Opção | Padrão | Uso |
| --- | --- | --- |
| `--at HH:MM` | obrigatória | Horário no fuso do agendamento |
| `--days mon,tue,...` | todos | Dias da semana |
| `--timezone` | fuso do sistema | Nome IANA. Na mudança de horário de verão, um horário que não existe naquele dia roda uma hora depois |
| `--window` | 60 | Atraso máximo em minutos. Se a máquina ficou desligada além disso, a execução é registrada com o erro `missed` e não roda fora de hora |
| `-o`, `--output-dir` | pasta padrão, com o nome da conexão | Pasta dos backups |
| `--runner` | `auto` | `auto`, `native` ou `docker` |
| `--remote` | nenhum | Envia cada backup a um [armazenamento S3](armazenamento-s3.md) salvo |
| `--compress`, `--recipient`, `--recipients-file` | desligados | Iguais aos do `dbu backup` |

## Credenciais

- A conexão precisa ter a senha em arquivo (`--password-file`) ou no keychain (`--save-password`). Sem
  isso, `schedule add` recusa, porque um agendamento não pode perguntar.
- Prefira o arquivo com permissão `600`. O keychain só abre com a sessão do usuário desbloqueada, então
  falha com cron e com `enable-linger` sem login.
- Variáveis `DBU_*_PASSWORD` não são lidas pelos agendamentos.

## Execução e erros

- Os backups agendados passam pela [fila de jobs](arquitetura.md#fila-de-jobs): dois ao mesmo tempo e um
  por banco, somando os do desktop.
- Uma execução atrasada roda uma vez só, mesmo que dois processos cheguem juntos.
- `dbu schedule run` sai com código 1 se algum agendamento falhou, e o systemd marca o serviço como
  falho. Os logs têm só o nome do agendamento e o código do erro.
- Uma falha antes do dump (senha, conexão removida) aparece em `schedule runs`; a partir do dump, também
  em `dbu list`.

## Avisar falhas no Slack

Desligado por padrão. Crie um *incoming webhook* no Slack, salve o endereço num arquivo `600` e ative:

```bash
install -m 600 /dev/null ~/.config/dbu/slack.url   # e cole o endereço no arquivo
dbu notify slack --webhook-file ~/.config/dbu/slack.url
dbu notify status                          # e test, para enviar outra mensagem de teste
dbu notify remove                          # desliga
```

- `--save-webhook` guarda o endereço no keychain, com a mesma limitação das senhas: sem sessão desbloqueada,
  o aviso não sai.
- Avisa quando um backup agendado falha ou perde o horário. Execuções canceladas não geram aviso.
- A mensagem tem só o nome do agendamento, o da conexão e o código do erro.
- O envio é tentado uma vez, com limite de 10 segundos. Se falhar, fica um alerta no log e o resultado do
  backup não muda.
- Se o computador ou o timer estiver parado, nada é enviado até ele voltar a rodar.

## Outros agendadores

Não há instalação automática fora do systemd. Use o caminho completo do binário.

**cron** (`crontab -e`). O `PATH` do cron é curto: inclua a pasta do `pg_dump` ou do `docker`.

```cron
PATH=/usr/local/bin:/usr/bin:/bin
* * * * * /usr/local/bin/dbu schedule run
```

**launchd** (macOS), em `~/Library/LaunchAgents/dev.aqu1no1.database-backup-utility.plist`, ativado com
`launchctl load <arquivo>`:

```xml
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>dev.aqu1no1.database-backup-utility</string>
  <key>ProgramArguments</key>
  <array><string>/usr/local/bin/dbu</string><string>schedule</string><string>run</string></array>
  <key>StartInterval</key><integer>60</integer>
</dict>
</plist>
```

**Agendador de Tarefas** (Windows):

```bat
schtasks /Create /SC MINUTE /TN "Database Backup Utility" /TR "\"C:\dbu\dbu.exe\" schedule run"
```

A execução pelo cron, pelo launchd e pelo Agendador de Tarefas não é testada na CI.
