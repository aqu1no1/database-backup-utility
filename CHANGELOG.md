# Changelog

Todas as mudanças relevantes deste projeto são registradas neste arquivo.

O formato segue [Keep a Changelog](https://keepachangelog.com/pt-BR/1.1.0/) e o
versionamento segue [SemVer](https://semver.org/lang/pt-BR/).

> Somente mudanças implementadas e testadas devem aparecer como entregues.
> As próximas versões estão planejadas em `docs/RELEASES.md`.

## [Unreleased]

<!-- Ao concluir uma funcionalidade relevante, registre-a aqui usando:
### Added
- Mensagem da mudança validada.

Para publicar, mova as entradas para uma nova seção com data real:
Seção versionada: `[X.Y.Z] - AAAA-MM-DD`
O workflow manual rejeita releases sem seção publicada e sem mudanças reais. -->

### Added
- Desktop: o `.deb` passa a incluir a CLI `dbu`, e a tela Agendamentos mostra, ativa e desativa o timer do systemd, sem precisar do terminal.
- CLI: `dbu connection add NOME --source ARQUIVO` salva uma conexão SQLite; `list`, `remove`, `backup` e `schedule add` aceitam essas conexões, criadas na CLI ou no app.
- CLI: `dbu notify slack` avisa num canal do Slack quando um backup agendado falha ou perde o horário. É opcional, e o webhook fica em arquivo `600` ou no keychain.
- Desktop: a tela Backups no S3 lista, baixa e limpa os backups do bucket, com prévia e confirmação antes de apagar, e leva à restauração do que foi baixado. Envios e downloads podem ser cancelados.
- `restore --overwrite` no MySQL, MariaDB e MongoDB, na CLI e no desktop. O banco atual é salvo em um backup e testado antes de ser recriado; se a troca falhar, ele volta. Sem `--overwrite`, um destino existente agora sai com código 12, como no PostgreSQL (antes, 2).
- Pacotes da CLI e do app para macOS (Apple Silicon) e Windows (x86_64), compilados e testados na CI. Não são assinados.

### Fixed
- Backup e restore de SQLite no macOS falhavam com "database is locked", e no Windows o backup não conseguia gravar o arquivo.

## [0.5.0] - 2026-12-28

### Added
- Desktop: cria e remove agendamentos, cadastra e testa armazenamentos S3 em Configurações e envia um backup ao S3 pela tela de detalhe.
- Armazenamento S3 compatível, opcional: `dbu remote add|list|remove|test|upload|backups|download`, com envio em partes e SHA-256 conferido na ida e na volta. `dbu schedule add --remote` envia os backups agendados. `dbu remote prune` mostra os backups antigos e só apaga com `--apply`. Novo código de saída 13.
- Agendamento de backups com o desktop fechado: `dbu schedule add|list|pause|resume|remove|runs`, com horário, dias, fuso e janela de atraso. `dbu schedule install` cria o timer do systemd no Linux; cron, launchd e Agendador de Tarefas estão em `docs/agendamento.md`. O desktop lista os agendamentos e permite pausar.
- Fila de jobs no desktop: até dois backups ou restaurações ao mesmo tempo e só um por banco. O excedente espera como "Na fila" e pode ser cancelado antes de começar. Antes, uma segunda operação era recusada.

### Fixed
- Cancelar um backup ou restore logo no início, com o runner Docker, podia deixar o container rodando.

## [0.4.0] - 2026-12-27

### Added
- App desktop (Tauri + Angular) sobre o mesmo motor e o mesmo histórico da CLI, com Painel, Conexões, Backups, Restaurações, Histórico e Configurações, em `pt-BR` e `en-US`, com tema escuro ou claro. Pacote `.deb` para Linux x86_64; Agendamentos ainda é só uma prévia.
- Desktop, fluxo de Restauração (R1 a R4): escolhe um backup com checksum conferido (pedindo a chave privada dos criptografados), restaura em um banco ou arquivo novo ou, no PostgreSQL e no SQLite, sobrescreve a origem depois de digitar o nome exato, guardando a versão anterior; mostra a etapa, permite cancelar e informa objetos, duração, destino e ferramenta, ou o erro por código.
- Desktop, telas de Backups e chaves age (B1 a B5 e K1): lista os backups de cada conexão com tamanho, proteção e status; faz backup full com compressão zstd e criptografia age opcionais, mostrando a etapa e os bytes gravados; cancela com segurança, sem publicar nada; verifica checksum, estrutura e manifesto (pedindo a chave privada de backups criptografados); gera e consulta chaves age sem mostrar a chave privada.
- Desktop, telas de Conexões (C1 a C4): lista as conexões com SGBD, endereço ou arquivo, usuário, TLS e se o último teste passou; cria conexões de PostgreSQL, MySQL, MariaDB, MongoDB (com banco de autenticação) e SQLite (só o arquivo), com a senha guardada no keychain do sistema; testa antes de salvar ou depois, mostrando as verificações e as capacidades do SGBD, ou o erro por código sem a senha; remove a conexão e a senha com confirmação.
- `dbu connection add <NOME> --save-password` guarda a senha do perfil no keychain do sistema (Secret Service no Linux, Keychain no macOS e Credential Manager no Windows). Backup, restore e test com o perfil leem a senha de lá, e `dbu connection remove` a apaga. Sem keychain disponível, o comando sai com código 2, sugere `--password-file` e não salva nada.

### Security
- `url` atualizado para corrigir RUSTSEC-2026-0592.
- `zbus` atualizado para 5.19.1, que corrige RUSTSEC-2026-0724 (acesso ao keychain no Linux).
- `serde_json` atualizado para 1.0.157, que corrige RUSTSEC-2026-0649, RUSTSEC-2026-0650 e RUSTSEC-2026-0659.
- Ferramentas de build do desktop atualizadas (Angular CLI 22.3.2, Vite 8.3.8 e dependências indiretas), corrigindo 15 alertas de segurança do npm.

## [0.3.0] - 2026-11-19

CLI mais fácil de usar e mais completa: o SGBD é descoberto pelo arquivo, conexões podem ser salvas
como perfis sem senha e o `dbu backup` pergunta o que falta no terminal. Chegam o MariaDB e a
compressão zstd e a criptografia age opcionais. O app desktop continua planejado e não faz parte
desta versão.

### Added
- Perfis de conexão: `dbu connection add <NOME>` salva host, porta, banco, usuário, TLS e SGBD (testa a conexão antes; `--no-test` pula o teste), `dbu connection list [--json]` lista e `dbu connection remove <NOME>` remove com confirmação (ou `-y`). `dbu backup <PERFIL>`, `dbu test <PERFIL>` e `--profile` em backup, test e restore usam o perfil; flags explícitas têm prioridade. Perfil inexistente sai com código 2.
- `restore` descobre o SGBD pelo manifesto ou pelo cabeçalho do arquivo; `--engine` passa a ser opcional no restore de MySQL, MongoDB e SQLite.
- `dbu backup ./app.db` faz o backup de um arquivo SQLite sem `-e sqlite --source`. Um nome que é ao mesmo tempo arquivo e perfil sai com código 2.
- Modo guiado: `dbu backup` sem os argumentos necessários, num terminal, pergunta o que falta (perfil, nova conexão ou arquivo SQLite; SGBD, host, porta, banco, usuário e pasta de saída) e mostra o comando curto equivalente antes de começar. Sem terminal, com `--json` ou com a nova opção global `--no-input`, nada muda: argumento faltando sai com código 2. Esc cancela com código 9.
- MariaDB (`--engine mariadb`): teste de conexão, backup com `mariadb-dump`, verificação e restore em banco novo com o cliente `mariadb`, nativos ou pela imagem `mariadb:<major.minor>`. A senha vem de `--password-file`, `DBU_MARIADB_PASSWORD_FILE` ou `DBU_MARIADB_PASSWORD`. O `restore` reconhece o dump pelo cabeçalho `-- MariaDB dump`, e perfis de conexão aceitam `mariadb`.
- Compressão e criptografia opcionais no `backup`: `--compress` aplica zstd ao dump do MySQL/MariaDB, ao archive do MongoDB e à cópia do SQLite (o formato custom do `pg_dump` já é comprimido e não é comprimido de novo); `--recipient age1...` (repetível) e `--recipients-file` criptografam com age. `verify` e `restore` abrem esses backups com `--identity <chave>`. O manifesto desses backups passa para a versão 3 (`compression`, `encryption`, `content`); backups sem compressão nem criptografia continuam na versão 2.
- `dbu key generate -o <ARQUIVO>` gera uma chave age (privada em `0600`, sem sobrescrever; a pública sai no stdout) e `dbu key public <ARQUIVO>` mostra a chave pública. Geração, guarda, exportação e recuperação de chaves em `docs/criptografia.md`.

### Changed
- `dbu engines` (e `--json`) mostra compressão e criptografia como suportadas em todos os SGBDs, no lugar de "planejado (DB-31)". No PostgreSQL, a compressão é a do próprio formato custom do `pg_dump`.
- CI: a integração passa a ter um job por SGBD. MySQL (8.0 e 8.4) e MongoDB (7.0) agora exigem o runner nativo, além do Docker, e uma falha aparece no job do próprio SGBD. A imagem MySQL dos testes pode ser trocada com `DBU_MYSQL_TAG`.

### Security
- Backups criptografados: o checksum do arquivo armazenado é conferido antes de decriptar; backup criptografado sem `--identity` sai com código 2 e com a chave errada, alterado ou sem manifesto, com código 10. O conteúdo aberto fica num diretório `0700` da pasta de dados, limitado ao tamanho do manifesto, e é apagado no fim. A chave privada nunca vai para logs, saída, histórico ou manifesto, e o `--identity` recusa arquivo com permissão de grupo ou outros.
- MySQL e MariaDB nunca se confundem: `--engine mysql` contra um servidor MariaDB (e o contrário) sai com código 2 antes do dump, e o restore de um dump de um com o engine do outro sai com código 10 antes de conectar.
- A migration do histórico que passa a aceitar `mariadb` roda com as chaves estrangeiras desligadas e verificadas no fim, para não apagar jobs, execuções e artefatos em cascata.
- `--engine` ou perfil de outro SGBD que não o do arquivo recusa o restore (código 10) antes de qualquer conexão, inclusive em arquivos sem manifesto.
- O perfil nunca guarda a senha, só o caminho absoluto do `--password-file`, que segue as regras de permissão a cada uso. Restore com perfil exige `--to`, para nunca restaurar no banco de origem do perfil.
- `rusqlite` 0.41 (SQLite 3.54.1 embutido) no histórico e no adaptador SQLite, corrigindo a RUSTSEC-2026-0459.

## [0.2.0] - 2026-10-28

Suporte a MySQL, MongoDB e SQLite, além do PostgreSQL, com a matriz de capacidades de cada SGBD e
o binário `dbu` com comandos curtos. O manual traz um roteiro de backup, verificação e restore por
SGBD em [`docs/uso.md`](https://github.com/aqu1no1/database-backup-utility/blob/v0.2.0/docs/uso.md).

### Added
- Backup, verificação e restore de bancos **SQLite** como origem: `backup run --engine sqlite --source <arquivo>` e `restore run --engine sqlite --file <backup> --target <arquivo>`. A cópia usa a Online Backup API, é consistente com a aplicação gravando (inclusive em WAL) e passa por `PRAGMA integrity_check`. O restore nunca sobrescreve sem `--overwrite` e confirmação e mantém o arquivo anterior.
- `backup verify` identifica o SGBD pelo manifesto ou pelo cabeçalho do arquivo.
- `backup run` remove os arquivos `.partial` deixados por backups interrompidos à força (sem lock e parados há mais de 10 minutos), sem tocar em backups em andamento.
- `restore run --engine sqlite --overwrite` recusa um destino aberto por outro processo ou com transação aberta, informando o PID quando possível.
- Backup, verificação e restore de **MySQL** com `--engine mysql` em `connection test`, `backup run` e `restore run` (porta padrão 3306). O backup usa o `mysqldump` (`--single-transaction`, com rotinas, triggers e eventos), nativo ou via Docker (`mysql:<major.minor>`), e gera `<banco>-<data>.sql` com manifesto. `backup verify` confere o dump SQL sem ferramentas externas.
- O restore MySQL só cria bancos novos: recusa banco existente e `--overwrite`, e apaga o banco criado se o restore falhar ou for cancelado. O cliente `mysql` roda com `--binary-mode` e `--local-infile=0`, e dumps com `USE`/`CREATE DATABASE` são recusados.
- Senha do MySQL por `--password-file`, `DBU_MYSQL_PASSWORD_FILE` ou `DBU_MYSQL_PASSWORD`, entregue às ferramentas por um arquivo de opções temporário (`0600`), nunca por argumento.
- O backup MySQL lista as tabelas fora do InnoDB, que não entram no snapshot consistente, no log, no `--json` e no manifesto (`non_transactional_tables`).
- O backup MySQL falha (código 8) quando um trigger ou evento tem o corpo terminado em `;`, caso em que o próprio MySQL não conseguiria restaurar o dump; a mensagem diz qual objeto recriar.
- O restore MySQL testa, antes de carregar dados, se o usuário consegue recriar os objetos com os `DEFINER` do dump; se não, para com código 2 e apaga o banco criado.
- Backup, verificação e restore de **MongoDB** com `--engine mongodb` em `connection test`, `backup run` e `restore run` (porta padrão 27017, `--auth-database` com padrão `admin`). O backup usa o `mongodump --archive` de um banco, sem compressão, nativo (Database Tools 100.x) ou via Docker (`mongo:<major.minor>`), e gera `<banco>-<data>.archive` com manifesto. `backup verify` lê o archive sem ferramentas externas.
- O restore MongoDB só cria bancos novos: recusa banco existente, bancos reservados e `--overwrite`, roda o `mongorestore` sem `--drop` e confere a contagem de documentos de cada coleção e as views. Se o restore falhar, for cancelado ou a contagem divergir, o banco criado é apagado.
- Senha do MongoDB por `--password-file`, `DBU_MONGO_PASSWORD_FILE` ou `DBU_MONGO_PASSWORD`, entregue às ferramentas por um arquivo YAML temporário (`0600`) passado com `--config`, nunca por argumento.
- O MongoDB aceita standalone e o primário de um replica set; secundário e cluster sharded são recusados (código 2), e servidores abaixo do 4.4 também. O backup avisa que não é um snapshot de um único instante, e a topologia fica no manifesto e no `--json`.
- Comando `engines` (`dbu engines [--json]`) com a matriz de capacidades de cada SGBD: operações suportadas, planejadas (com o card) e não suportadas (com o motivo). A matriz e os casos de teste estão em `docs/capacidades.md`.
- Comandos curtos: `dbu backup`, `dbu verify <arquivo>`, `dbu restore <arquivo> --to <destino>`, `dbu list [restores]` e `dbu test`, além das flags curtas `-e`, `-H`, `-p`, `-d`, `-u`, `-f` e `-o`. Os comandos longos (`backup run`, `backup verify`, `restore run`, `connection test`, `backup list`, `restore list`) continuam valendo.

### Changed
- O binário passa a se chamar `dbu`. O tarball da release traz `database-backup` como link para `dbu`, para scripts que usam o nome antigo. O nome da ferramenta no manifesto continua `database-backup`. Em `RUST_LOG`, o alvo dos logs da CLI passa de `database_backup` para `dbu` (ex.: `RUST_LOG=dbu=debug`).
- Os erros de operação não disponível (`connection test --engine sqlite`, `--overwrite` no restore MySQL e MongoDB) usam o texto da matriz de capacidades, com o motivo. O código de saída continua 2.
- `backup verify --runner` agora é recusado (código 2) para backups MySQL, MongoDB e SQLite, que não usam ferramenta externa no verify. Antes a opção era ignorada sem aviso.
- Manifesto passa para a versão 2: campos de servidor (`host`, `port`, `pg_dump_version`, `runner`) ficam opcionais e `engine` passa de `postgresql` para `postgres`. Manifestos v1 continuam aceitos; a v0.1.x recusa manifestos v2.
- Histórico: migration `0004` permite restores sem host e porta e registra o SGBD de cada restore.
- Manifesto v2 ganha os campos opcionais `mysqldump_version` e `non_transactional_tables` (só em backups MySQL); a versão do formato continua 2.
- Manifesto v2 ganha os campos opcionais `mongodump_version` e `topology` (só em backups MongoDB); a versão do formato continua 2.

### Fixed
- O Compose de desenvolvimento usa `mongo:7.0`, como os testes: o MongoDB 8.0 não inicia em kernels Linux 6.19 ou mais novos ([SERVER-121912](https://jira.mongodb.org/browse/SERVER-121912)).
- Um backup que coincide no nome com um `.partial` deixado no mesmo segundo agora falha com "já existe um arquivo em …", em vez de um erro de E/S sem explicação.

### Security
- `ctutils` atualizado de 0.4.3 para 0.4.4 (dependência do cliente PostgreSQL), corrigindo comparações e máscaras que não eram de tempo constante ([RUSTSEC-2026-0385](https://rustsec.org/advisories/RUSTSEC-2026-0385)).

## [0.1.1] - 2026-10-22

Release de correção: o código do projeto é o mesmo da v0.1.0, com o Tokio atualizado para corrigir
uma vulnerabilidade. O tarball passa a trazer os avisos de licença das dependências, que faltavam
na v0.1.0.

### Added
- `THIRD-PARTY-LICENSES.md` no tarball da release, gerado com `cargo-about`, com os avisos de licença das dependências embutidas no binário.

### Security
- Tokio atualizado de 1.54.0 para 1.54.1, corrigindo a race condition em `tokio::time::Interval` ([RUSTSEC-2026-0384](https://rustsec.org/advisories/RUSTSEC-2026-0384)).
- `unsafe` proibido em todo o workspace.
- Dependências verificadas por `cargo-deny` em cada PR (advisories RustSec, licenças, fontes e wildcards), com triagem documentada em `docs/seguranca-rust.md`.
- Toolchain do Rust fixada em `rust-toolchain.toml` e Cargo com `--locked` em toda a CI.

## [0.1.0] - 2026-10-21

Primeira versão: CLI de backup e restauração de PostgreSQL para Linux x86_64. Requer o cliente
PostgreSQL (`pg_dump`/`pg_restore`) com versão maior ou igual à do servidor, ou Docker.

### Added
- CLI `database-backup` organizada em `connection test`, `backup run|list|verify` e `restore run|list`, com exemplos em cada `--help` e exit codes documentados por tipo de falha.
- `connection test`: valida parâmetros e testa a conexão PostgreSQL, com TLS e certificado verificados para hosts remotos.
- `backup run`: backup full com `pg_dump` (formato custom) em streaming, pelo cliente instalado ou via Docker. O arquivo é finalizado de forma atômica (`.partial` + `rename`), com permissão `0600`, SHA-256, manifesto ao lado e registro no histórico SQLite. Ctrl+C ou timeout não deixam arquivo parcial nem container do runner. O comando avisa quando o diretório de saída é acessível por outros usuários.
- Manifesto versionado `<dump>.meta.json` (`manifest_version` 1): SGBD, formato, nome do arquivo, versão do utilitário, tamanho e SHA-256, sem credenciais.
- `backup verify`: confere manifesto, tamanho, SHA-256 e estrutura (`pg_restore --list`) sem restaurar e sem depender do histórico.
- `restore run`: restaura depois de conferir origem, manifesto, checksum, estrutura e versão. Cria um banco novo por padrão e só substitui um banco com dados com `--overwrite` e confirmação do nome. Nesse caso restaura antes em um banco temporário e mantém o anterior como `<destino>__previous_<data>`. O `pg_restore` roda em uma única transação. Arquivos sem checksum conhecido exigem `--allow-unverified`, e o restore fica marcado como não verificado.
- `backup list` e `restore list` consultam o histórico interno.
- Senha por prompt sem eco, `DBU_PG_PASSWORD` ou arquivo (`--password-file`/`DBU_PG_PASSWORD_FILE`, só com permissão `600`/`400`). Mais de uma fonte definida é erro. O histórico registra só a origem da senha, nunca o valor.
- Opção global `--json` com o resultado (ou erro e exit code) em uma linha JSON no stdout.
- Logs estruturados com `tracing` no stderr (horário, operação, IDs, status e duração, sem credenciais), configuráveis por `--log-level` ou `RUST_LOG`.
- Licença dupla **MIT OR Apache-2.0** (`LICENSE-MIT`, `LICENSE-APACHE`), incluída no tarball da release junto com o README.

### Security
- Senhas nunca vão em argumentos de processo: os utilitários recebem um `.pgpass` temporário e privado.
- O nome do banco é passado aos utilitários sempre como valor entre aspas (`dbname='...'`), para que nomes contendo `=` não sejam interpretados como string de conexão.
- Origens de restore recusadas: links simbólicos e arquivos (ou manifestos) graváveis por grupo ou outros.
- GitHub Actions fixadas por commit SHA; Clippy proíbe `unwrap()`/`expect()` fora de testes.
- Controles, evidências e riscos aceitos documentados em `docs/seguranca.md`.
