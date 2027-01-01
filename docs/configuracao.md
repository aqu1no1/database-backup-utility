# Configuração local

1. Copie `.env.example` para `.env` e altere as senhas **somente locais**.
2. Inicie o banco de desenvolvimento:

```bash
docker compose --env-file .env -f infra/docker/compose.yml up -d postgres
```

3. Para iniciar os demais bancos em desenvolvimento, se necessário:

```bash
docker compose --env-file .env -f infra/docker/compose.yml \
  --profile mysql --profile mariadb --profile mongodb up -d
```

## Variáveis

| Variável | Finalidade | Exemplo não secreto |
| --- | --- | --- |
| POSTGRES_USER | Usuário de desenvolvimento | postgres |
| POSTGRES_PASSWORD | Senha exclusivamente local | Trocar o valor do exemplo |
| POSTGRES_DB | Banco de desenvolvimento | my_database |
| MYSQL_ROOT_PASSWORD | Senha root MySQL dev | Trocar o valor do exemplo |
| MYSQL_DATABASE | Banco MySQL dev | my_database |
| MYSQL_USER | Usuário MySQL dev | backup_dev |
| MYSQL_PASSWORD | Senha MySQL dev | Trocar o valor do exemplo |
| MONGO_USER | Usuário MongoDB dev | admin |
| MONGO_PASSWORD | Senha MongoDB dev | Trocar o valor do exemplo |

- Todos os serviços publicados na máquina usam `127.0.0.1`, não são expostos na rede pública.
- `.env` está no `.gitignore`; não contém dados reais de produção.
- Testcontainers usa credenciais efêmeras de teste e não lê esse `.env`.
- Em produção, segredos serão tratados por provedores apropriados a CLI interativa,
  agendamento sem sessão gráfica e Tauri; `.env` não equivale a um cofre.

## Variáveis da CLI

| Variável | Finalidade |
| --- | --- |
| `DBU_PG_PASSWORD` | Senha usada por `connection test`, `backup run` e `restore run` em scripts. |
| `DBU_PG_PASSWORD_FILE` | Caminho de um arquivo com a senha (equivale a `--password-file`). Recomendado para agendadores. |
| `DBU_MYSQL_PASSWORD` | O mesmo que `DBU_PG_PASSWORD`, para `--engine mysql`. |
| `DBU_MYSQL_PASSWORD_FILE` | O mesmo que `DBU_PG_PASSWORD_FILE`, para `--engine mysql`. |
| `DBU_MARIADB_PASSWORD` | O mesmo que `DBU_PG_PASSWORD`, para `--engine mariadb`. |
| `DBU_MARIADB_PASSWORD_FILE` | O mesmo que `DBU_PG_PASSWORD_FILE`, para `--engine mariadb`. |
| `DBU_MONGO_PASSWORD` | O mesmo que `DBU_PG_PASSWORD`, para `--engine mongodb`. |
| `DBU_MONGO_PASSWORD_FILE` | O mesmo que `DBU_PG_PASSWORD_FILE`, para `--engine mongodb`. |
| `DBU_DATA_DIR` | Diretório do histórico SQLite, no lugar do padrão do sistema. Útil para testes e uso portátil. |
| `RUST_LOG` | Filtro dos logs no stderr (ex.: `info`, `dbu=debug,database_backup_operations=debug`) quando `--log-level` não é informado. Padrão: `warn`. |

- A CLI não lê o `.env`; exporte as variáveis no shell ou no agendador.

## Credenciais

A senha do PostgreSQL vem de **uma** destas fontes (no MySQL, as variáveis são `DBU_MYSQL_PASSWORD_FILE`
e `DBU_MYSQL_PASSWORD`; no MongoDB, `DBU_MONGO_PASSWORD_FILE` e `DBU_MONGO_PASSWORD`; as variáveis de
um SGBD são ignoradas com `--engine` de outro):

| Fonte | Quando usar |
| --- | --- |
| `--password-file <ARQUIVO>` | Agendadores e scripts. |
| `DBU_PG_PASSWORD_FILE` | O mesmo que a flag, via ambiente (ex.: unit do systemd). |
| `DBU_PG_PASSWORD` | Scripts curtos. Fica visível em `/proc/<pid>/environ` para o próprio usuário e o root. |
| Keychain do sistema | Perfil salvo com `connection add --save-password` (ver [Perfis de conexão](#perfis-de-conexão)). |
| Prompt sem eco | Uso interativo, quando nenhuma das anteriores está definida e o stdin é um terminal. |

- **Mais de uma fonte definida é erro** (exit 2), e a mensagem lista quais foram encontradas. Isso
  evita usar sem querer a senha de outro ambiente que ficou exportada no shell.
- Sem nenhuma fonte e sem terminal (cron, systemd, CI), a CLI sai com 2 e explica as opções.
- A senha **nunca** é aceita como argumento: argumentos ficam visíveis em `ps` e no histórico do shell.
- O histórico SQLite guarda só de onde a senha veio (`connections.secret_ref`: `prompt`,
  `env:DBU_PG_PASSWORD` ou `file:<caminho>`), nunca o valor. Mensagens de erro citam o caminho do
  arquivo, nunca o conteúdo.

Regras do arquivo de senha (`crates/core/src/secret.rs`):

- arquivo regular, sem link simbólico;
- no Linux/macOS, nenhuma permissão para grupo ou outros (`600` ou `400`). No Windows essa checagem
  não existe; proteja o arquivo pelas ACLs;
- até 4 KiB, em UTF-8 e não vazio;
- só a quebra de linha final (`\n` ou `\r\n`) é removida; espaços fazem parte da senha.

```bash
install -m 600 /dev/null ~/.config/dbu/pg.pass
printf '%s\n' 'a-senha' > ~/.config/dbu/pg.pass
DBU_PG_PASSWORD_FILE=~/.config/dbu/pg.pass dbu backup -d app -u backup
```

No MySQL e no MariaDB, a senha lida por essas fontes vai para o `mysqldump`/`mysql` (ou
`mariadb-dump`/`mariadb`) num arquivo de opções
temporário (`[client]`, `0600`, apagado ao fim do processo) passado com `--defaults-extra-file`.
`MYSQL_PWD` é removida do ambiente do processo filho. No modo Docker, o arquivo é montado só leitura.

No MongoDB, a senha lida por essas fontes vai para o `mongodump`/`mongorestore` num arquivo YAML
temporário (`password: "..."`, `0600`, apagado ao fim do processo) passado com `--config=`, que é o
primeiro argumento. Aspas, barras invertidas e caracteres de controle são escapados. No modo Docker, o
arquivo é montado só leitura. Nenhuma variável de ambiente de senha é definida para o processo.

### Keyring do sistema (futuro)

O contrato `SecretProvider` (core) permite adicionar um adaptador para o cofre do sistema
operacional (Secret Service no Linux, Keychain no macOS, Credential Manager no Windows) sem mudar os
comandos. Não está no MVP por causa do uso sem terminal: o Secret Service exige uma sessão D-Bus com o
chaveiro desbloqueado, o que cron e serviços do systemd normalmente não têm. Para agendamento, o
arquivo de senha com permissão `600` continua sendo o caminho suportado.

### Por que não a crate `secrecy`

O tipo `Password` do core já esconde o valor no `Debug` (`Password(***)`) e zera os bytes no `Drop`.
A crate `secrecy` traria o mesmo resultado com uma dependência a mais. Reavaliar se surgirem outros
tipos de segredo, como tokens de nuvem.

## Perfis de conexão

Um perfil guarda host, porta, banco, usuário, TLS, SGBD e, no MongoDB, o banco de autenticação, para
usar `dbu backup prod` em vez de repetir as flags. Fica na tabela `profiles` do histórico local
(migration `0005_profiles.sql`).

```bash
dbu connection add prod -e postgres -H db.example.org -d app -u backup --password-file ~/.config/dbu/prod.pass
dbu connection list --json
dbu backup prod                                   # ou: dbu backup --profile prod
dbu test prod
dbu restore app-2026-11-05.dump --profile prod --to app_copia
dbu connection add local --source ./app.db        # arquivo SQLite, sem servidor nem senha
dbu connection remove prod                        # pede o nome de novo; -y confirma sem perguntar
```

- **A senha nunca é salva no histórico.** O perfil guarda só o **caminho** do `--password-file`,
  convertido em absoluto, ou a marca de que a senha está no keychain. Sem nenhum dos dois, a senha vem
  das fontes de sempre (variáveis ou prompt).
- **Keychain do sistema (DB-46).** `connection add --save-password` pede a senha (ou lê
  `DBU_*_PASSWORD`) e a guarda no keychain: Secret Service (GNOME Keyring, KWallet) no Linux, Keychain
  no macOS e Credential Manager no Windows. O item fica no serviço
  `dev.aqu1no1.database-backup-utility`, com o nome do perfil como conta. Backup, restore e test com o
  perfil leem a senha de lá; `--password-file` na linha de comando tem prioridade. Definir também
  `DBU_*_PASSWORD` ou `DBU_*_PASSWORD_FILE` é conflito (exit 2). `connection remove` apaga a senha do
  keychain junto com o perfil. Não dá para usar `--save-password` com `--password-file`.
- **Sem keychain disponível** (servidor sem sessão D-Bus, por exemplo), `--save-password` sai com
  exit 2, sugere `--password-file` e nada é salvo. Se o teste da conexão falhar, a senha recém-salva é
  apagada do keychain.
- O arquivo de senha do perfil é mais uma fonte e segue as mesmas regras de `read_password_file`
  (permissão `600`/`400`, sem symlink, até 4 KiB). Ele é conferido no `add` e de novo a cada uso.
  Definir também `DBU_*_PASSWORD` ou `DBU_*_PASSWORD_FILE` é conflito (exit 2), como com a flag.
- `connection add` valida os parâmetros e **testa a conexão antes de salvar**. Se o teste falhar, sai
  com o código do erro (3 autenticação, 5 inacessível etc.) e nada é gravado. `--no-test` pula só o
  teste de rede; a validação local (TLS para host remoto, nome do banco, `--auth-database` só no
  MongoDB) continua.
- Nomes de perfil: até 64 caracteres, começando com letra ou número, só com letras ASCII, números,
  `-`, `_` e `.`. Um nome repetido é recusado (exit 2) e o perfil existente não muda.
- **Flags explícitas têm prioridade sobre o perfil.** Se `-e` trocar o SGBD do perfil, a porta e o
  `--auth-database` do perfil são descartados (valem o padrão do novo SGBD ou as flags); host, banco,
  usuário, TLS e arquivo de senha continuam vindo do perfil. A configuração final é validada de novo.
- Perfil inexistente sai com código 2.
- No `restore`, o perfil dá só o servidor de destino: `--to` continua obrigatório, para o restore
  nunca cair no banco de origem do perfil. Um perfil de outro SGBD que não o do arquivo é recusado
  (código 10).
- Um perfil **SQLite** guarda só o caminho absoluto do arquivo (tabela `file_profiles`), e é o mesmo que o
  desktop cria. Vale no `backup` e no `schedule add`. `test` não se aplica, e o `restore` usa só `--to` com o
  arquivo de destino. Um nome que é ao mesmo tempo arquivo na pasta atual e perfil sai com código 2.
- `connection remove` apaga só o perfil. Backups, histórico e o arquivo de senha ficam onde estão.
  Sem terminal e sem `-y`, sai com código 12.

## TLS no teste de conexão

| `--tls` | `localhost` / `127.0.0.1` / `::1` | Outros hosts |
| --- | --- | --- |
| `auto` (padrão) | Sem TLS | TLS com certificado validado |
| `disable` | Sem TLS | Recusado antes de conectar |
| `verify-full` | TLS com certificado validado | TLS com certificado validado |

A validação usa os certificados raiz do sistema operacional.

## Histórico local (SQLite)

O arquivo `history.sqlite3` fica no diretório de dados do usuário:

| Sistema | Caminho padrão |
| --- | --- |
| Linux | `~/.local/share/database-backup-utility/` |
| macOS | `~/Library/Application Support/dev.aqu1no1.database-backup-utility/` |
| Windows | `%APPDATA%\aqu1no1\database-backup-utility\data\` |

As migrations rodam ao abrir o histórico e só aplicam o que falta (versão em `PRAGMA user_version`).
O schema está em `docs/diagramas/modelo-de-dados.md`.

## Ferramentas `pg_dump` / `pg_restore`

O backup usa as ferramentas oficiais do PostgreSQL, executadas de dois jeitos:

| Runner | Quando usar | Como funciona |
| --- | --- | --- |
| `native` | Cliente PostgreSQL instalado na máquina | Usa `pg_dump`/`pg_restore` do `PATH`. A major do cliente precisa ser maior ou igual à do servidor. |
| `docker` | Sem cliente instalado, ou cliente antigo | Roda `postgres:<major do servidor>` com `docker run --rm`; a versão sempre bate com a do servidor. |
| `auto` (padrão) | — | `native` se existir e for compatível; senão `docker`. |

- **Senha:** gravada num `.pgpass` temporário com permissão `0600`, apontado por `PGPASSFILE` e
  apagado no fim, inclusive em falha ou cancelamento. No modo Docker o arquivo é montado só para
  leitura. A senha nunca aparece nos argumentos do processo nem nas mensagens de erro.
- **TLS:** segue a mesma regra do `connection test` (`PGSSLMODE=disable` em `localhost`,
  `verify-full` nos demais). No Docker, os certificados do sistema são montados no container.
- **Rede no Docker:** para `localhost` o container usa `--network host`, porque o Compose publica
  o PostgreSQL só em `127.0.0.1`. No macOS e no Windows isso exige o host networking do
  Docker Desktop habilitado. Para hosts remotos é usada a rede padrão.
- **Cancelamento:** o container recebe um nome `dbu-pg-<id>` e é removido com
  `docker rm --force` ao cancelar.

## Ferramentas `mongodump` / `mongorestore`

O backup MongoDB usa o `mongodump --archive` (um banco, sem compressão) e o restore usa o
`mongorestore --archive`, que lê o arquivo pelo stdin. Os dois vêm do pacote oficial MongoDB Database
Tools, executado de dois jeitos:

| Runner | Quando usar | Como funciona |
| --- | --- | --- |
| `native` | Database Tools instalado na máquina | Usa `mongodump`/`mongorestore` do `PATH`. A versão das ferramentas (`100.x.y`) precisa ser igual ou maior que a exigida pela versão do servidor (tabela em [`stack.md`](stack.md#mongodb-database-tools)). As ferramentas legadas (`r4.x`) são recusadas. |
| `docker` | Sem as ferramentas instaladas, ou versão antiga | Roda `mongo:<major.minor do servidor>` com `docker run --rm`, que já traz ferramentas compatíveis. |
| `auto` (padrão) | — | `native` se existir e for compatível; senão `docker`. |

- **Senha:** no arquivo YAML descrito em "Credenciais"; nunca em argumento, ambiente ou log.
- **TLS:** a mesma regra do `connection test` (sem TLS em `localhost`, `verify-full` nos demais). Com
  TLS, as ferramentas recebem `--tls --tlsCAFile=<pacote de certificados do sistema>`; no Docker, o
  pacote é montado no container. `--tlsInsecure` nunca é usado.
- **Rede no Docker:** para `localhost` o container usa `--network host`, como no PostgreSQL e no MySQL.
- **Cancelamento:** o container recebe um nome `dbu-mg-<id>` e é removido com `docker rm --force`.
- **Conexão direta:** um único host e uma única porta. Não há `mongodb+srv`, URI, lista de hosts nem
  nome de replica set.

### MongoDB: usuário, banco de autenticação e permissões

- `--auth-database` (padrão `admin`) é o banco onde o usuário foi criado. Um usuário criado no próprio
  banco do backup (`use app; db.createUser(...)`) precisa de `--auth-database app`.
- **Backup:** o role `read` no banco basta (inclui as views). Um usuário sem nenhum privilégio no banco
  recebe o código 3 (o MongoDB responde `Unauthorized` na listagem de coleções).
- **Restore:** no banco de destino, `readWrite` mais `dbAdmin`, ou `dbOwner`. `readWrite` lista, conta e
  grava; `dbAdmin` dá o `bypassDocumentValidation` (documentos legados que violam o validador) e o
  `dropDatabase` da limpeza em falha. `readWrite` sem `bypassDocumentValidation` falha ao gravar, e
  sem `dropDatabase` o restore que falha avisa que o banco incompleto ficou. O role `restore` sozinho
  não basta: ele não lê, e a conferência da contagem de documentos falha.
- O dump é de um banco: usuários e roles não entram no backup nem no restore.

## Pasta dos backups

- Padrão: `backups/` dentro da pasta de dados (ao lado de `history.sqlite3`); `--output-dir`
  escolhe outra. Se `DBU_DATA_DIR` estiver definido, o padrão vira `$DBU_DATA_DIR/backups`.
- Quando a CLI cria a pasta, ela fica com permissão `0700`; dumps e metadados ficam com `0600`.
- Um backup nunca sobrescreve um arquivo existente.
- `verify` e `restore` de um backup comprimido ou criptografado abrem o conteúdo em
  `<dados>/work/open-*` (`0700`), apagado no fim da operação; deixe espaço livre para o tamanho do
  dump aberto. Ver [`criptografia.md`](criptografia.md).

## Restore e permissões

- O usuário do restore precisa de `CREATEDB` (o restore sempre cria um banco, novo ou temporário).
- Para substituir um banco existente, o usuário precisa poder renomeá-lo e encerrar as conexões
  dele (ser dono do banco ou superusuário).
- O banco anterior fica como `<destino>__previous_<AAAAMMDDTHHMMSSZ>`. Depois de conferir o
  restore, apague-o manualmente:

  ```sql
  DROP DATABASE "my_database__previous_20261020T190509Z";
  ```

- O restore usa `--no-owner --no-privileges`: os objetos ficam com o usuário do restore como dono
  e as permissões (GRANTs) do banco de origem não são reaplicadas.
