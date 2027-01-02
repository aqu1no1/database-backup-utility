# Segurança do MVP (v0.1.0 — PostgreSQL CLI)

Revisão do DB-17, ampliada no DB-35 (cadeia de build). Para cada controle: a evidência (código, teste
ou documento) e o status. As **regras** que guiam estas decisões estão em [`seguranca-rust.md`](seguranca-rust.md).

- **ok:** já atendido antes desta revisão.
- **corrigido:** ajustado no DB-17.
- **aceito:** limitação conhecida e documentada.

Todos os testes citados rodam na CI (`cargo test --workspace --exclude database-backup-desktop --tests`, job
`Rust / PostgreSQL Integration`) com os runners `docker` e `native`. **Só o Linux é testado.**

## Credenciais

| Controle | Evidência | Status |
| --- | --- | --- |
| Senha nunca em argumentos de processo | `.pgpass` temporário via `PGPASSFILE`, `env_remove("PGPASSWORD")` (`crates/database-adapters/src/postgres/tools.rs`); CLI sem flag de senha | ok |
| `.pgpass` privado e removido | teste `pgpass_is_private_and_removed_on_drop` | ok |
| `Debug` não revela a senha | `Password` com `Debug` = `Password(***)` e zerado no `Drop` (`crates/core/src/connection.rs`); teste `password_debug_is_redacted` | ok |
| Senha fora de stdout, stderr e logs (inclusive `--log-level debug`) | helper `Session` do E2E falha em qualquer saída com a senha (`apps/cli/tests/e2e.rs`); `failed_dump_reports_stderr_without_secrets`; `sanitize_removes_every_secret` | ok |
| Senha fora do histórico SQLite e dos manifestos | `schema_has_no_password_columns`; varredura de `DBU_DATA_DIR` e do diretório de saída no E2E (`full_cycle_…`, `scheduled_style_…`); manifesto com lista de campos permitidos | ok |
| Fontes de senha explícitas, sem ambiguidade | `SecretProvider` (`crates/core/src/secret.rs`); mais de uma fonte → exit 2; teste `password_sources_are_validated_without_leaking_contents` | ok (DB-18) |
| Arquivo de senha com permissão estrita | `read_password_file`; testes `rejects_files_readable_or_writable_by_others`, `rejects_symlinks_directories_and_bad_content` | ok (DB-18) |
| Prompt sem eco | `rpassword` em `apps/cli/src/credentials.rs` | ok |
| Modo guiado não pede nem mostra senha, e não abre fora de um terminal | `apps/cli/src/guided.rs` só preenche os mesmos `BackupArgs` (alvo, SGBD, host, porta, banco, usuário, pasta); a senha segue no `rpassword`. O comando equivalente é montado só desses campos, com aspas de shell (`shell-words`). O modo só abre com stdin e stderr num terminal, sem `--json`/`--no-input`; prompts vão para o stderr. Testes `prompts_only_with_both_terminals_and_without_json_or_no_input`, `renders_the_short_command_with_quoting`, `backup_without_a_terminal_never_prompts_and_keeps_exit_code_2` | ok (DB-42) |

## Desktop (Tauri)

| Controle | Evidência | Status |
| --- | --- | --- |
| Permissões mínimas | só abrir e salvar pelo diálogo (`apps/desktop/src-tauri/capabilities/main.json`) | ok (DB-45) |
| Só os comandos declarados chegam ao Rust | `build.rs` lista `history_list`, `connections_list`, `connections_add`, `connections_test`, `connections_remove`, `engines_capabilities`, `artifacts_list`, `backup_*`, `restore_*`, `keys_*`, `settings_get` e `settings_set` no `AppManifest`; cada um precisa do `allow-*` na capability `main` | ok (DB-24, DB-48, DB-49, DB-50) |
| Comandos não devolvem senha, caminho de arquivo de senha nem mensagem técnica | os DTOs de `crates/operations/src/desktop/` não têm esses campos; erros só com `code` e `params`; `history_lists_backups_and_restores_from_the_real_history_newest_first` confere que a origem da senha não aparece | ok (DB-24) |
| Senha de conexão nova só no keychain | `connections_add` recebe a senha uma vez (`SecretText`, cujo `Debug` esconde o valor), grava no keychain antes do teste e apaga se o teste ou a gravação do perfil falhar; o perfil guarda só `keyring = 1`; nada a devolve ao Angular; testes `saving_without_test_keeps_the_password_only_in_the_keychain` e `the_new_connection_sent_by_the_interface_is_accepted`. O keychain real não roda na CI | ok (DB-48) |
| Chave privada age nunca chega ao Angular | `keys_generate` grava a chave em arquivo (0600, sem sobrescrever) e devolve só a pública; `keys_public`, `backup_verify`, `restore_check` e `restore_start` recebem só o caminho do arquivo; `keys_are_generated_once_and_only_the_public_key_comes_back` | ok (DB-49) |
| Fila: até dois jobs, um por banco, cancelamento sem publicação | locks de arquivo do SO em `locks/`, valem entre processos e somem com o processo; o restore usa o banco de destino como chave, então não roda junto com um backup dele; cancelar alcança só o job informado e usa o mesmo caminho da CLI, que apaga o `.partial`; testes de `crates/operations/src/jobs.rs`, `cancel_reaches_only_the_chosen_job_while_it_exists` e `a_restore_waits_for_the_database_and_can_be_canceled_in_the_queue` | ok (DB-29) |
| Agendamento sem segredo e sem shell | `schedule add` recusa conexão sem senha salva; a unit do systemd não tem senha, escapa os caminhos, recusa caracteres de controle e chama o binário direto; logs só com nome e código; `the_service_escapes_paths_and_has_no_shell`, `a_path_that_could_inject_a_directive_is_refused`, `a_connection_that_would_ask_for_the_password_is_refused` | ok (DB-28) |
| Timer ativado pelo app só chama a CLI do pacote | O caminho é o `dbu` da pasta do próprio app, sem busca no `PATH` e sem parâmetro vindo da interface; `the_timer_only_uses_the_cli_shipped_with_the_app` | ok |
| Webhook do Slack tratado como segredo | só em arquivo `600` ou keychain, nunca no histórico, nos logs ou nos erros; só aceita `https://hooks.slack.com/services/` (e `127.0.0.1`, para testes), sem redirecionamento; mensagem só com nomes e código; `only_slack_webhooks_are_accepted_…`, `a_scheduled_failure_is_sent_to_slack_…` | ok |
| Armazenamento S3: segredo, integridade e remoção | chave secreta só em arquivo `600` ou no keychain; HTTPS obrigatório fora de `localhost`; erros sem a resposta do serviço; SHA-256 conferido no envio e no download; `prune` só mostra sem `--apply`, pede confirmação e ignora o que não tem manifesto no prefixo; testes de `crates/storage/src/remote.rs`, `crates/operations/src/remotes.rs` e `apps/cli/tests/integration/remote.rs` | ok (DB-30) |
| Limpeza do S3 pelo app só apaga o que foi mostrado | o Rust refaz a seleção e recusa se ela não for igual à lista confirmada; download só para conexão do mesmo SGBD, com checksum; `only_the_confirmed_backups_can_be_pruned`, `a_downloaded_backup_is_listed_under_the_chosen_connection` | ok |
| Sobrescrita pelo desktop exige suporte do SGBD e o nome exato | `restore_start` confere os dois no Rust antes de abrir o backup, sem confiar na tela; banco ou arquivo existente nunca é aceito como destino separado; `overwriting_needs_support_and_the_exact_name`, `restoring_to_a_new_file_keeps_the_origin_and_never_replaces_a_file`, `overwriting_keeps_the_previous_file_and_needs_the_file_name` | ok (DB-50) |
| O desktop só restaura backup conferido da própria conexão | o backup é procurado no histórico pela conexão e precisa ter checksum; a interface manda o ID, nunca o caminho; não existe opção equivalente a `--allow-unverified`; `only_backups_of_the_chosen_connection_can_be_restored`, `a_changed_backup_is_refused_by_the_check_and_by_the_restore` | ok (DB-50) |
| Conexões validadas de novo no Rust | nome pela mesma regra da CLI (`is_valid_profile_name`), servidor pelas validações do `core` (host, porta, TLS sem criptografia só em localhost), SQLite só com caminho absoluto de um arquivo existente; o erro diz só o campo (`params.field`); `invalid_fields_are_reported_by_name_without_the_password`, `sqlite_connections_point_to_an_existing_absolute_file` | ok (DB-48) |
| Configurações validadas no Rust | `save_settings` exige caminho absoluto, sem NUL e com até 4096 bytes; a tabela `settings` só aceita as duas chaves conhecidas; campos extras no JSON são recusados (`deny_unknown_fields`); `settings_default_to_native_and_the_backups_folder_and_reject_relative_paths` | ok (DB-24) |
| Backend simulado fora do build de produção | `fileReplacements` troca `backend.providers.ts` por `backend.providers.production.ts`; passo `Build de produção sem o backend simulado` na CI | ok (DB-24) |
| CSP sem origem externa e sem script inline | `apps/desktop/src-tauri/tauri.conf.json`; motivos em `desktop.md` | ok (DB-45) |
| `style-src 'unsafe-inline'` | exigido pelos estilos de componente do Angular | aceito (DB-45) |
| `glib` 0.18 com RUSTSEC-2024-0429 (`VariantStrIter`), transitivo do GTK3 usado pelo Tauri no Linux | sem versão corrigida na linha 0.18; o código do projeto não chama essa API. Reavaliar quando o Tauri trocar o GTK3 | aceito (DB-45) |
| Licenças MPL-2.0 de `cssparser`, `cssparser-macros`, `dtoa-short` e `selectors`, transitivas do Tauri | exceções por crate no `deny.toml`; não entram no binário da CLI | aceito (DB-45) |

## Conexões remotas (TLS)

| Controle | Evidência | Status |
| --- | --- | --- |
| Host remoto exige TLS com certificado e host validados | `TlsMode::Auto` → `VerifyFull` fora de loopback; testes `remote_host_requires_tls`, `local_host_can_force_tls` | ok |
| Mesma regra nos utilitários | `PGSSLMODE=verify-full` e `PGSSLROOTCERT=system` (runner Docker monta `/etc/ssl/certs:ro`) | ok |
| Sem TLS só em uso local controlado | `accepts_local_config_without_tls`; `--tls disable` recusado para host remoto | ok |

## Execução dos utilitários

| Controle | Evidência | Status |
| --- | --- | --- |
| `Command` com argumentos estruturados, sem shell | `tools.rs` usa `Command::args`; nenhum `sh -c` | ok |
| Nome do banco não vira string de conexão | `--dbname dbname='…'`; teste `dbname_is_always_a_quoted_conninfo_value` e E2E `hostile_identifiers_are_not_executed` | ok (DB-13) |
| Versão e compatibilidade conferidas antes de executar | `PgTools::detect` (`check_compatible`); exit 7 quando incompatível | ok |
| Cancelamento não deixa processo nem container | `cancel_stops_dump_and_container`, `cancel_right_after_spawn_leaves_no_container`, E2E `interrupted_operations_leave_no_partial_results` | ok (DB-13) |

## Backups

| Controle | Evidência | Status |
| --- | --- | --- |
| Diretório criado `0700`, arquivos `0600` | `created_directory_and_partial_are_private`; E2E `full_cycle_…` confere os modos | ok |
| Diretório de saída já existente e aberto | aviso no stderr (`backup run`), sem alterar o modo do diretório do usuário; testes `reports_output_directory_shared_with_others`, `shared_output_directory_triggers_a_warning` | corrigido |
| Sem sobrescrita de backup existente | `refuses_to_overwrite_existing_backup` | ok |
| Arquivo parcial nunca vira backup | `.partial` + `fsync` + `rename`; `dropping_without_commit_removes_partial_file`; E2E de interrupção | ok |
| SHA-256 e manifesto versionado | [`manifesto.md`](manifesto.md); `metadata_and_checksum_round_trip`, `manifest_without_or_with_unknown_version_is_rejected` | ok (DB-19) |

## Compressão e criptografia (DB-31)

Detalhes e procedimento de chaves em [`criptografia.md`](criptografia.md).

| Controle | Evidência | Status |
| --- | --- | --- |
| Formato estabelecido, sem criptografia própria | crates `age` 0.11 (X25519 nativo, sem plugins nem SSH) e `zstd`; o arquivo abre com `age -d` e `zstd -d` | ok (DB-31) |
| Backup criptografado só abre com uma das chaves privadas | `compressed_and_encrypted_backup_opens_only_with_the_key`, `encrypted_backup_is_refused_without_or_with_another_key`; CLI `encrypted_backup_restores_only_with_a_recipient_key_and_never_leaks_it` (sem chave → 2, chave errada → 10), restore real em PostgreSQL (`postgres_backup_is_encrypted_without_a_second_compression_and_restores`) e MySQL (`mysql::compressed_and_encrypted_dump_restores_the_same_rows_with_the_key`) | ok (DB-31) |
| Chave privada nunca em log, saída, histórico ou manifesto | `dbu key generate` só imprime a pública; o teste da CLI varre stdout/stderr com `--log-level trace`, manifesto e `history.sqlite3` atrás de `AGE-SECRET-KEY-`; o manifesto não guarda nem os destinatários; `Identities`/`Recipients` não mostram chaves no `Debug` | ok (DB-31) |
| Arquivo de chave privada protegido | `key generate` cria com `0600` e `create_new` (nunca sobrescreve); `--identity` recusa symlink e permissão de grupo/outros (exit 2); `identity_file_is_private_and_never_overwritten`, `invalid_recipient_or_shared_identity_is_refused_before_any_work` | ok (DB-31) |
| Checksum do arquivo armazenado antes de decriptar | manifesto v3 com `sha256` do artefato e `content.sha256` do dump; `tampered_ciphertext_is_refused_before_and_after_the_checksum` (checksum → `ChecksumMismatch`; checksum forjado → o age recusa) e `tampered_or_manifestless_encrypted_backup_is_refused_before_decrypting` | ok (DB-31) |
| Abertura não enche o disco | saída limitada ao `content.size_bytes`; `compressed_content_larger_than_the_manifest_is_cut_off` | ok (DB-31) |
| Manifesto não escolhe o caminho do arquivo aberto | `content.file_name` precisa ser nome simples; `encoded_manifest_must_describe_a_bare_content_file` | ok (DB-31) |
| Conteúdo aberto não fica para trás | diretório `<dados>/work/open-*` `0700` com lock, apagado no fim (sucesso, erro ou Ctrl+C) e, se o processo morreu, pelo próximo `verify`/`restore`; arquivo aberto apagado se a abertura falha; `work_dir_left_by_a_dead_process_is_removed_and_a_live_one_is_kept`; os testes da CLI conferem `work/` vazio | ok (DB-31) |
| Sem dupla compressão | `--compress` não aplica zstd ao formato custom do `pg_dump`; `postgres_backup_is_encrypted_without_a_second_compression_and_restores` | ok (DB-31) |

## Restore

| Controle | Evidência | Status |
| --- | --- | --- |
| Integridade antes de restaurar | checksum + manifesto + `pg_restore --list`; `unverified_archive_requires_explicit_flag_and_is_recorded`, E2E `corrupted_and_partial_archives_are_rejected` e `verify_and_restore_without_history` | ok |
| Origem segura | sem symlink e sem permissão aberta no dump ou no manifesto; `rejects_unsafe_source_files`, `restore_source_rejects_symlink_and_directory` | ok |
| SGBD divergente nunca restaura (DB-40) | o SGBD vem do manifesto ou do cabeçalho, depois da checagem de origem e antes de qualquer conexão; `--engine` ou perfil de outro SGBD → código 10, com e sem manifesto; `restore_never_runs_when_the_engine_diverges_from_the_file` (mutação manual: sem a checagem, o teste falha e o restore roda) | ok (DB-40) |
| Destino explícito e confirmação para operação destrutiva | `--target-database` obrigatório; `--overwrite` + nome; E2E `destructive_restore_requires_confirmation` | ok |
| Falha não deixa dados parciais | `--single-transaction`; `failed_restore_leaves_target_without_partial_data` | ok |
| Erros sanitizados | mensagens via `describe` sem senha; E2E `Session` em todos os passos | ok |

## Perfis de conexão (DB-41)

| Controle | Evidência | Status |
| --- | --- | --- |
| Perfil nunca guarda a senha, só o caminho do arquivo | migration `0005_profiles.sql` sem coluna de senha; `schema_has_no_password_columns` (só `profiles.password_file` é permitida); `profile_password_path_is_not_a_secret_and_conflicting_sources_are_refused` e `tested_profile_drives_backup_test_and_restore_…` varrem `DBU_DATA_DIR` e as saídas atrás da senha | ok (DB-41) |
| Arquivo de senha do perfil segue as regras de `read_password_file` | conferido no `add` e a cada uso; arquivo removido → exit 2; conflito com `DBU_PG_PASSWORD` → exit 2 (mesmo teste acima) | ok (DB-41) |
| Perfil não afrouxa TLS nem validação | a configuração final (perfil + flags) é validada de novo; `--tls disable` para host remoto é recusado no `add`; `effective_configuration_is_revalidated_after_overrides`, `invalid_profiles_and_unknown_names_fail_without_network_access` | ok (DB-41) |
| Troca de SGBD não herda porta nem `--auth-database` do perfil | `switching_engine_drops_profile_settings_specific_to_the_profile_engine` | ok (DB-41) |
| Nome do perfil não é caminho nem string livre | nome ASCII com até 64 caracteres; `../bad` recusado; `CHECK` na migration | ok (DB-41) |
| Nome duplicado não sobrescreve perfil | `ON CONFLICT DO NOTHING` + exit 2; `profiles_upgrade_without_changing_history_and_duplicate_names_never_replace_data` | ok (DB-41) |
| Restore com perfil exige destino explícito | `--to` obrigatório com `--profile`; `tested_profile_drives_backup_test_and_restore_without_using_its_database_as_target` | ok (DB-41) |
| Remoção exige confirmação | nome repetido no terminal ou `-y`; sem terminal → exit 12; não apaga backups nem o arquivo de senha; `profiles_are_persistent_unique_and_removal_requires_confirmation` | ok (DB-41) |
| Senha do perfil no keychain do sistema, nunca em arquivo ou no histórico | `connection add --save-password` grava pelo `CredentialStore` (`crates/core/src/secret.rs`), implementado em `crates/operations/src/keychain.rs` (`keyring-core`, Secret Service via zbus no Linux, Keychain no macOS, Credential Manager no Windows); o histórico guarda só `profiles.keyring` (migration `0007_profile_keyring.sql`, que recusa keychain e arquivo juntos); testes `saves_reads_and_deletes_the_password_of_one_profile`, `keyring_profiles_store_only_the_flag_and_never_mix_with_a_password_file`, `keyring_profile_reads_the_saved_password_without_prompting` | código pronto (DB-46); o keychain real não roda na CI |
| Keychain conta como uma fonte de senha | `CliSecrets` recusa keychain junto com `--password-file` ou `DBU_*_PASSWORD*` (exit 2); `--password-file` explícito substitui o keychain do perfil; testes `keyring_and_password_file_together_are_ambiguous`, `keyring_profile_uses_the_keychain_unless_a_password_file_is_given` | ok (DB-46) |
| Sem keychain, erro claro e nada salvo | falha de acesso vira `SecretError::KeychainUnavailable` (código `keychain_unavailable`, exit 2) com a dica `--password-file`; mensagens do keychain nunca incluem o valor salvo; testes `storage_failures_become_unavailable_without_leaking_the_password`, `save_password_without_a_keychain_fails_clearly_and_saves_nothing` | ok (DB-46) |
| Remover o perfil apaga a senha do keychain | `connection remove` chama `forget_password` depois de remover o perfil; se o keychain falhar, sai com exit 1 avisando que a senha ficou lá; teste `removing_a_profile_deletes_only_passwords_it_saved_in_the_keychain`. Teste do connection add que falha apaga a senha recém-salva | ok (DB-46) |

## SQLite (DB-22)

| Controle | Evidência | Status |
| --- | --- | --- |
| Origem aberta só para leitura, arquivo regular com cabeçalho SQLite | `check_database_file`; `unsafe_or_foreign_sources_are_rejected_before_any_copy`, `symlinked_source_is_rejected` | ok (DB-22) |
| Histórico interno nunca é origem nem destino | `same_file` em `crates/operations/src/sqlite.rs`; `invalid_sources_and_mixed_engine_arguments_are_rejected` | ok (DB-22) |
| Cópia consistente com escritor ativo, sem livelock | Online Backup API com reinício detectado; `copy_of_wal_database_under_concurrent_writes_is_a_consistent_snapshot` (mutação manual: sem o fallback, o teste falha por prazo) | ok (DB-22) |
| Origem corrompida não vira backup | `integrity_check` antes do `commit`; `damaged_sources_fail_without_publishing_a_backup` (truncada e com índice inconsistente; mutação manual: sem a checagem, o teste falha) | ok (DB-22) |
| Artefato sem `-journal`/`-wal`/`-shm` | `journal_mode=OFF` na cópia e `DELETE` no fim; `inspect_backup` recusa artefato em WAL; mutação manual: sem o `DELETE`, 3 testes falham | ok (DB-22) |
| Destino nunca criado pelo adaptador | destino aberto sem `CREATE`; `copy_never_creates_the_destination_file` | ok (DB-22) |
| Sem sobrescrita silenciosa no restore | `--overwrite` + `--confirm <caminho>`, anterior mantido como `.previous-<data>`, publicação por `hard_link` (sem clobber) ou `rename`; `restore_never_replaces_an_existing_file_without_confirmation` | ok (DB-22) |
| Destino em uso não é sobrescrito | `check_not_in_use`: `BEGIN EXCLUSIVE` sem espera (transação aberta) e, no Linux, varredura de `/proc/<pid>/fd` (até conexão parada); roda antes da confirmação e de novo antes da troca; `database_with_open_transaction_in_another_connection_is_in_use`, `database_held_open_by_another_process_is_in_use`, `restore_refuses_a_target_held_open_by_another_process` (mutação manual: sem cada checagem, o teste correspondente falha) | ok (DB-22) |
| `.partial` órfão removido sem tocar em backup em andamento | lock exclusivo (`flock`) no `.partial` enquanto ele existe; o `backup run` só remove o que aceita o lock e está parado há 10 min; `only_unlocked_and_old_partials_are_removed`, `backup_removes_only_old_orphan_partials`, `orphan_partial_from_an_interrupted_restore_does_not_block_a_new_one` (mutação manual: sem o lock ou sem a idade mínima, os testes falham) | ok (DB-22) |
| Backups da v0.1.x continuam restauráveis | leitor aceita manifesto v1; E2E `verify_and_restore_without_history` reescreve o manifesto de um dump real como v1 e roda verify e restore | ok (DB-22) |
| Histórico de restore sem host/porta inventados | migration `0004_restore_targets.sql` (`target_host`/`target_port` nulos juntos, coluna `engine`); `upgrading_keeps_postgres_restores_and_accepts_file_targets` | ok (DB-22) |

## MySQL (DB-20)

| Controle | Evidência | Status |
| --- | --- | --- |
| Senha nunca em argumentos nem no ambiente do processo | arquivo de opções `[client]` temporário (`0600`, apagado com o processo) via `--defaults-extra-file`, `env_remove("MYSQL_PWD")` (`crates/database-adapters/src/mysql/tools.rs`); testes `options_file_is_private_and_removed_on_drop`, `options_file_is_the_first_argument_and_password_never_is_an_argument`, `password_never_reaches_container_arguments_environment_or_errors` (inspeciona `Args`/`Env` do container durante o dump) | ok (DB-20) |
| Senha fora de stdout, stderr, erros, manifesto e histórico | `sanitize` com senha e caminho do arquivo de opções; `backup_verify_and_restore_round_trip_preserves_data` varre todas as saídas e o manifesto; erros de conexão sem a senha em `Display`/`Debug` (`connection_outcomes_are_classified_without_leaking_secrets`) | ok (DB-20) |
| Variáveis de senha separadas por SGBD | `DBU_MYSQL_PASSWORD`/`DBU_MYSQL_PASSWORD_FILE` (`apps/cli/src/credentials.rs`); uma senha do PostgreSQL exportada no shell não é enviada a um MySQL | ok (DB-20) |
| Host remoto exige TLS validado, sem fallback | mesma regra do `TlsMode`; `mysql_async` com rustls e os certificados do sistema (raízes embutidas desligadas); `mysql`/`mysqldump` com `--ssl-mode=VERIFY_IDENTITY --ssl-ca=<pacote do sistema>`; teste `connection_outcomes_…` recusa o certificado autoassinado do container | ok (DB-20) |
| Dump não executa comandos no cliente | `mysql --binary-mode` (recusa `\!`, `system` e demais comandos do cliente) e `--local-infile=0` (o arquivo não consegue ler arquivos locais com `LOAD DATA LOCAL`); teste `restore_refuses_client_commands_embedded_in_the_dump` (mutação manual: sem `--binary-mode`, o comando de shell roda e o teste falha) | ok (DB-20) |
| Dump não troca de banco | `inspect_dump` recusa `USE`, `CREATE DATABASE` e `DROP DATABASE` no início de linha; o dump é gerado sem `--databases`; teste `dumps_that_switch_or_create_databases_are_rejected` | ok (DB-20) |
| Dump truncado ou de outra ferramenta não vira backup nem é restaurado | cabeçalho do `mysqldump` e linha final `-- Dump completed` conferidos antes do `commit` e antes do restore; testes `truncated_dump_without_footer_is_incomplete`, `damaged_dumps_are_rejected_and_failed_restore_leaves_no_database` | ok (DB-20) |
| Leitura do dump com memória limitada | `dump.rs` guarda só 256 bytes por linha; `huge_lines_are_scanned_without_being_kept` | ok (DB-20) |
| Nome do banco não vira opção nem caminho | `--` antes do nome no `mysqldump`, `--database=<nome>` no `mysql`; nomes com `/`, `\`, `.` ou espaço final recusados (`mysql_config_applies_mysql_name_limits_and_tls_rules`) | ok (DB-20) |
| Sobrescrita só com `--overwrite` e o nome exato | sem isso, código 12 e nada muda; bancos internos recusados; o atual é salvo e testado antes de ser apagado e volta se a troca falhar; `an_existing_database_is_only_replaced_with_the_confirmed_name`, `overwrite_saves_the_current_version_first_and_undoes_a_failed_swap`, testes de `replacement.rs` | ok (DB-61) |
| Restore com falha não deixa banco incompleto | o restore apaga só o banco que ele criou, em falha, cancelamento ou contagem de tabelas divergente; `damaged_dumps_…` (mutação manual: sem o `DROP`, o teste falha) | ok (DB-20) |
| Backup que o MySQL não restauraria não é publicado | trigger ou evento com o corpo terminado em `;` (criado por cliente que envia vários comandos de uma vez) é detectado na leitura do dump; `backup run` falha com código 8 e `verify` com 10, citando o objeto; testes `trigger_or_event_body_ending_in_semicolon_is_unrestorable`, `long_trigger_body_is_judged_by_its_end`, `trigger_saved_with_trailing_semicolon_is_flagged_as_unrestorable` (confirma que o próprio `mysql` falha nesse dump), `risky_mysql_objects_…` (mutação manual: sem a detecção, os testes falham) | ok (DB-20) |
| `DEFINER` sem privilégio detectado antes de restaurar dados | o dump informa os `DEFINER` por tipo de objeto; logo depois de criar o banco, o restore cria e apaga um objeto de cada tipo com cada `DEFINER` (sonda real, que cobre roles, binlog e `SYSTEM_USER`, o que uma consulta a `USER_PRIVILEGES` não cobriria); se falhar, apaga o banco e sai com código 2; testes `definer_probe_refuses_a_user_that_cannot_recreate_the_objects` (também confere que a sonda não deixa objetos), `probe_quotes_definer_and_names_from_the_dump`, `risky_mysql_objects_…` (mutação manual: sem a sonda, o teste falha) | ok (DB-20) |
| Tabelas fora do InnoDB visíveis para scripts | lista `non_transactional_tables` no JSON do `backup run` e no manifesto (vazia quando todas são InnoDB), além do aviso no log; `risky_mysql_objects_…`, `backup_verify_and_restore_round_trip_preserves_data` | ok (DB-20) |
| MariaDB não é tratado como MySQL, e o contrário também não | `Flavor::of` separa os dois pelo `VERSION()` do servidor, pelo `--version` das ferramentas e pelo cabeçalho do dump. `--engine mysql` contra um servidor MariaDB (e o contrário) sai com código 2 antes de qualquer dump; ferramenta do outro SGBD é `Incompatible`; dump de um restaurado com o engine do outro sai com 10 antes de conectar; a imagem Docker sempre é a do SGBD pedido. Testes `parses_client_and_server_versions`, `parses_mariadb_versions_and_never_takes_the_client_protocol_number`, `mysql_and_mariadb_tools_are_never_mixed`, `mysql_and_mariadb_are_never_confused`, `mariadb_dump_without_manifest_is_refused_by_a_mysql_restore` | ok (DB-37) |

## MariaDB (DB-37)

O MariaDB reaproveita o adaptador e os controles do MySQL (seção acima): arquivo de opções `0600`,
`--binary-mode` e `--local-infile=0` no restore, leitura do dump com memória limitada, restore só em
banco novo, sonda de `DEFINER` e limpeza do banco criado em falha. O que muda:

| Controle | Evidência | Status |
| --- | --- | --- |
| Ferramentas e imagem do próprio MariaDB | `mariadb-dump`/`mariadb` nativos ou `mariadb:<major.minor>`; prefixo de container `dbu-mdb-`; testes `dump_and_restore_preserve_schema_data_and_objects_on_every_runner` (MariaDB, nos dois runners) e `missing_native_client_is_reported` | ok (DB-37) |
| Senha fora de argumentos e do ambiente do container | mesmo arquivo de opções do MySQL; `mariadb_tools::password_never_reaches_container_arguments_environment_or_errors` | ok (DB-37) |
| Dump não executa comandos no cliente | `mariadb --binary-mode --local-infile=0`; a linha de *sandbox* do `mariadb-dump` é aceita só uma vez, antes do cabeçalho; testes `mariadb_tools::restore_refuses_client_commands_embedded_in_the_dump`, `sandbox_line_is_accepted_only_once_and_only_before_the_header` | ok (DB-37) |
| TLS validado com as opções do cliente MariaDB | `--ssl --ssl-verify-server-cert --ssl-ca=<pacote do sistema>`, ou `--skip-ssl` no modo local; sem `--ssl-mode`/`--get-server-public-key`, que o cliente MariaDB não aceita; `mariadb_tls_uses_its_own_client_options` | ok (DB-37) |
| Histórico migrado sem perder linhas | a migration 0006 recria `connections`, `restore_executions` e `profiles` para aceitar `mariadb`. As migrations rodam com `foreign_keys` desligado e `foreign_key_check` no fim, para o `DROP TABLE connections` não apagar jobs, execuções e artefatos em cascata; `mariadb_migration_keeps_every_row_and_its_links` | ok (DB-37) |

## MongoDB (DB-21)

| Controle | Evidência | Status |
| --- | --- | --- |
| Senha nunca em argumentos nem no ambiente do processo | arquivo YAML temporário (`0600`, apagado com o processo) com `password: "..."`, passado com `--config=` como primeiro argumento do `mongodump`/`mongorestore` (`crates/database-adapters/src/mongo/tools.rs`); nenhuma variável de ambiente de senha é definida; testes `config_file_is_private_escaped_and_removed_on_drop`, `connection_args_start_with_the_config_file_and_never_carry_the_password`, `password_never_reaches_container_arguments_environment_or_errors` (inspeciona `Args`/`Env`/`Cmd` do container durante o dump) | ok (DB-21) |
| Senha com aspas, barra invertida e outros caracteres chega íntegra às ferramentas | `yaml_quote` escapa `\`, `"`, controles e as quebras de linha do YAML; testes `yaml_values_are_quoted_and_escaped` e `special_characters_in_the_password_reach_the_tools_intact` (usuário real, banco de autenticação diferente de `admin`, nos dois runners; mutação manual: sem escapar `"` e `\`, o teste falha) | ok (DB-21) |
| Nenhum comando de shell | `Command::args` com `--opção=valor`; o nome do usuário `x;touch <marcador>$(touch <marcador>)` não cria o marcador (`password_never_reaches_…`) | ok (DB-21) |
| Senha fora de stdout, stderr, erros, manifesto, histórico e temporários | `sanitize` com a senha e o caminho do arquivo YAML; `backup_verify_and_restore_round_trip_preserves_data_on_each_topology` varre saídas (inclusive com `--log-level debug`), manifesto e `history.sqlite3` e confere que o `TMPDIR` ficou vazio; erros de conexão sem a senha em `Display`/`Debug` (`connection_outcomes_are_classified_without_leaking_secrets`) | ok (DB-21) |
| Variáveis de senha separadas por SGBD | `DBU_MONGO_PASSWORD`/`DBU_MONGO_PASSWORD_FILE` (`apps/cli/src/credentials.rs`); `mongo_password_never_comes_from_postgres_variables` | ok (DB-21) |
| Host remoto exige TLS validado, sem fallback | mesma regra do `TlsMode`; driver com `ca_file_path` apontando para o pacote de certificados do sistema (com ele o `webpki-roots` não entra no `RootCertStore`, conferido na fonte do `mongodb` 3.9.1) e ferramentas com `--tls --tlsCAFile=<pacote>`, nunca `--tlsInsecure`; `connection_outcomes_…` e `existing_database_and_overwrite_…` recusam `--tls verify-full` contra um servidor sem TLS (código 6) | ok (DB-21) |
| Um host só, sem descoberta de membros | `MongoConnectionConfig` recusa lista de hosts e nome de replica set; o driver conecta com `directConnection` e as ferramentas recebem `--host`/`--port`; spike com servidor "isca" na porta local | ok (DB-21) |
| Nome do banco não vira opção nem padrão | `--db=<nome>` e `--nsInclude/--nsFrom/--nsTo=<nome>.*`, com nomes sem `/`, `\`, `.`, espaço, `"`, `$`, `*`, `<`, `>`, `:`, `\|` ou `?`, sem nulo e sem `admin`, `local` ou `config` (`mongodb_config_validates_names_hosts_and_tls`); o nome de origem vem do archive e é validado antes de qualquer conexão (`damaged_archives_…`: nome com `*` sai com código 10) | ok (DB-21) |
| Archive de outro formato ou do servidor inteiro não é aceito | número mágico, um único banco; `foreign_files_are_not_archives`, `archives_with_more_than_one_database_are_rejected` | ok (DB-21) |
| Archive truncado ou corrompido não vira backup nem é restaurado | todo corte do arquivo é recusado como incompleto (`truncated_archive_is_incomplete` testa todos os tamanhos); `backup run` lê o archive antes do `commit`; `damaged_archives_…` (byte trocado, truncado, de outro formato) | ok (DB-21) |
| Leitura do archive com memória limitada | `BufReader` de 64 KiB, documentos contados e pulados, tamanho declarado entre 5 B e 16 MiB + 16 KiB, no máximo 100 mil coleções; `oversized_length_is_rejected_without_allocating` | ok (DB-21) |
| Sobrescrita só com `--overwrite` e o nome exato | sem isso, código 12 e nada muda; mesma sequência do MySQL (DB-61); o `mongorestore` roda sem `--drop`; `an_existing_database_is_only_replaced_with_the_confirmed_name` e, no adaptador, um segundo restore no mesmo destino falha sem alterá-lo (`dump_and_restore_preserve_…`) | ok (DB-21) |
| Restore com falha não deixa banco incompleto | o restore apaga só o banco que ele mesmo criou, em falha, cancelamento ou conteúdo divergente; `damaged_archives_…` cobre `_id` duplicado e um valor alterado (o `mongorestore` falha no CRC depois de gravar os documentos); mutação manual: sem o `dropDatabase`, o teste falha | ok (DB-21) |
| Dados conferidos, não só o código de saída | depois do `mongorestore`, a contagem de documentos de cada coleção e a lista de views do destino são comparadas com as do archive (`differences` nomeia as divergências); `dump_and_restore_preserve_…` compara documentos (com os tipos BSON), índices, validador e view | ok (DB-21) |
| Só topologias testadas | `Sharded` e secundário recusados com código 2 em backup e restore (`topology_comes_from_the_hello_reply`, `only_standalone_and_primary_are_supported`); `replica_set_primary_is_detected` | ok (DB-21) |
| Coleções time series recusadas | o `mongodump` grava os dados em `system.buckets.<nome>`, fora do prelúdio; `time_series_collections_are_not_supported` e o último passo de `damaged_archives_…` (código 8, nenhum arquivo publicado) | ok (DB-21) |
| Ferramentas ausentes ou incompatíveis geram erro claro | `missing_tools_are_reported`, `old_or_legacy_native_tools_are_refused` (scripts que imprimem `100.9.4` e `r4.2.24`), `missing_tools_fail_with_code_7_and_a_hint` (código 7, cita `--runner docker`) | ok (DB-21) |
| Backup sem instantâneo de um único instante avisado | `warn` e linha no resultado de todo `backup run`; ver "Riscos aceitos" e [`arquitetura.md`](arquitetura.md#mongodb-topologia-e-consistência) | aceito (DB-21) |

## GitHub Actions e release

| Controle | Evidência | Status |
| --- | --- | --- |
| Token com privilégio mínimo | `permissions: contents: read` no topo de `ci.yml`, `audit.yml` e `release.yml`; `contents: write` só no job de release | ok |
| Sem `pull_request_target` | `ci.yml` usa `pull_request` | ok |
| Release só por `workflow_dispatch` | `release.yml`; validação de versão/changelog (`.github/scripts/release_notes.py`) | ok |
| `Cargo.lock` versionado e usado com `--locked` | `release.yml` falha sem lockfile; `ci.yml` e `release.yml` rodam clippy, testes e build com `--locked` | corrigido (DB-35: CI passou a usar `--locked`) |
| Actions fixadas por commit SHA | `uses: <action>@<sha> # <tag>` em todos os workflows; atualização descrita em [`CI.md`](CI.md) | corrigido |
| Shell dos workflows sem avisos | `actionlint` sem avisos (corrigido o `SC2035` do `release.yml`) | corrigido |
| CI vermelha bloqueia merge | checks obrigatórios na `main` (ver [`CI.md`](CI.md)) | **pendente**: será aplicado no fim do DB-35, com confirmação do mantenedor (até lá a `main` não tem proteção) |
| Proibição de `unwrap`/`expect` em produção | `[workspace.lints.clippy]` com `deny` + `clippy.toml` liberando só em testes; CI roda clippy com `-D warnings` | corrigido |
| Proibição de `unsafe` | `[workspace.lints.rust] unsafe_code = "forbid"`; um bloco `unsafe` temporário faz o build falhar | corrigido (DB-35) |
| Toolchain fixada e fonte única | `rust-toolchain.toml` (1.101.0); workflows usam `rustup toolchain install` (saiu a action `dtolnay/rust-toolchain`); atualização em [`seguranca-rust.md`](seguranca-rust.md#51-toolchain-fixada) | corrigido (DB-35) |

## Cadeia de dependências

| Controle | Evidência | Status |
| --- | --- | --- |
| Advisories conhecidos (RustSec) em todo PR | job `Rust / Supply Chain` (`cargo deny check`); `audit.yml` semanal com `cargo deny check advisories` | corrigido (DB-35) |
| PR automático para dependência vulnerável | Dependabot security updates para Cargo e npm (`.github/dependabot.yml`) | configurado (DB-54) |
| Licenças compatíveis com MIT OR Apache-2.0 | `deny.toml` com allowlist das licenças em uso; mutação: tirar `ISC` ou a exceção do `option-ext` faz o check falhar | corrigido (DB-35) |
| Só crates.io como fonte | `deny.toml` `[sources]`; git ou registry desconhecido falham | corrigido (DB-35) |
| Sem versões wildcard | `deny.toml` `wildcards = "deny"`; caminhos internos liberados só porque as crates são `publish = false` | corrigido (DB-35) |
| Avisos de licença de terceiros no binário | `THIRD-PARTY-LICENSES.md` gerado por `cargo-about` (só dependências de runtime) e incluído no tarball | corrigido a partir da v0.1.1 (DB-35); **o tarball da v0.1.0 não tem esse arquivo** |

### Exceções ativas

Toda exceção na política de dependências fica aqui, com motivo e condição de remoção (triagem no
§4.4 de [`seguranca-rust.md`](seguranca-rust.md#44-triagem-de-achados)). Revisão a cada atualização de toolchain (card recorrente no Linear).

| Exceção | Tipo | Alcance | Motivo | Condição de remoção | Revisar em |
| --- | --- | --- | --- | --- | --- |
| `webpki-roots` — CDLA-Permissive-2.0 | licença (por crate) | runtime (`mysql_async` e `mongodb` → `webpki-roots`, puxada pela feature `rustls-tls` de cada um, sem como desligar) | Licença permissiva de dados (a lista de CAs da Mozilla); o código usa os certificados do sistema e não usa as raízes embutidas (`with_disable_built_in_roots(true)` no MySQL, `ca_file_path` no MongoDB), então a lista só entra no binário. `about.toml` aceita a licença só para esta crate | `mysql_async` e `mongodb` permitirem rustls sem `webpki-roots`, ou trocarmos de cliente | próxima atualização de Rust |
| `webpki-root-certs` — CDLA-Permissive-2.0 | licença (por crate) | dependência do S3 (`reqwest` → `rustls-platform-verifier` → `webpki-root-certs`) | Mesma licença permissiva de dados da `webpki-roots` (a lista de CAs da Mozilla); também liberada no `about.toml` | `rustls-platform-verifier` deixar de depender dela | próxima atualização de Rust |
| `tiny-keccak` — CC0-1.0 | licença (por crate) | só compilação (`mongodb` → `mongodb-internal-macros` → `macro_magic` → `const-random-macro` → `tiny-keccak`): roda dentro do proc-macro `const-random-macro`, que gera constantes em tempo de compilação, e não é ligada ao binário | CC0-1.0 é a dedicação ao domínio público, sem restrição de uso, mas não estava na allowlist. Exceção por crate no `deny.toml` e no `about.toml` (o `cargo about` lista a crate, porque não distingue dependências só de compilação) | `mongodb` deixar de depender do `macro_magic`, ou o `const-random-macro` deixar de usar `tiny-keccak`, ou trocarmos de cliente | próxima atualização de Rust |
| `option-ext` — MPL-2.0 | licença (por crate) | runtime (`directories` → `dirs-sys` → `option-ext`, usado pelo histórico) | MPL-2.0 é copyleft fraco por arquivo; usamos a crate sem modificação e a fonte está disponível no crates.io; o texto vai no `THIRD-PARTY-LICENSES.md` | `directories`/`dirs-sys` deixarem de depender dela, ou trocarmos `directories` por código próprio | próxima atualização de Rust |
| RUSTSEC-2026-0620 — `curve25519-dalek` 4.1.3 | advisory | runtime (`age` → `x25519-dalek` → `curve25519-dalek`, usado na criptografia dos backups) | O problema só afeta o backend AVX-512 da crate, que não compilamos; a `age` usa apenas X25519, que o advisory marca como não afetado | `age` passar a usar uma versão corrigida do `curve25519-dalek` | próxima atualização de Rust |

O RUSTSEC-2026-0620 é o único advisory ignorado no `deny.toml`. Última revisão das exceções: Rust 1.101 (DB-36),
todas ainda necessárias.

A `age` está fixada na 0.11: a 0.12 traz os destinatários pós-quânticos/`tag`, que puxam
`p256` → `elliptic-curve` → `crypto-bigint` 0.5.5 (RUSTSEC-2026-0387, sem correção na 0.5). O formato
age v1 e as chaves X25519 são os mesmos nas duas versões. Subir para a 0.12 quando o `elliptic-curve`
deixar de depender do `crypto-bigint` afetado.

## Docker

| Controle | Evidência | Status |
| --- | --- | --- |
| Serviços de desenvolvimento só em loopback | `infra/docker/compose.yml` publica em `127.0.0.1` | ok |
| Sem segredos reais versionados | `.env` no `.gitignore`; `.env.example` com placeholders | ok |
| Testes isolados, sem volumes reais | Testcontainers com senha aleatória e portas dinâmicas (PostgreSQL, MySQL e MongoDB); E2E verifica ausência de containers `dbu-pg-*`; `password_never_…` verifica a remoção dos containers `dbu-my-*` e `dbu-mg-*` cancelados | ok |

## Riscos aceitos e limites

- **Checksum não autentica.** Quem altera o dump e o manifesto juntos gera um par válido. Com
  `--recipient` (DB-31), o conteúdo é protegido pelo age, mas o age não assina: quem tem a chave
  pública gera outro backup válido. Ver [`manifesto.md`](manifesto.md#limites).
- **Texto aberto em disco no backup e no restore criptografados (DB-31).** O dump é verificado em
  claro num `.partial` `0600` antes de ser criptografado, e o restore abre o conteúdo num diretório
  `0700` na pasta de dados enquanto roda. Quem lê como o mesmo usuário ou root vê esse arquivo nesse
  intervalo. Ver [`criptografia.md`](criptografia.md#limites).
- **Sem a chave privada, não há recuperação (DB-31).** Não existe chave mestra. O procedimento de chave
  de recuperação offline está em [`criptografia.md`](criptografia.md#recuperação).
- **TOCTOU no restore.** O checksum é calculado e depois o `pg_restore` relê o arquivo pelo caminho.
  As permissões exigidas da origem reduzem a janela, mas não a eliminam.
- **Runner Docker exige o socket do Docker.** Quem pode usar o Docker tem, na prática, privilégio de
  root na máquina. Para destinos locais, o container usa `--network host` para alcançar
  `localhost`. Em servidores onde isso não é aceitável, use `--runner native`.
- **`DBU_PG_PASSWORD` é visível** em `/proc/<pid>/environ` para o próprio usuário e o root.
  Prefira `--password-file`.
- **Dono do arquivo de senha não é conferido.** Só as permissões são.
- **Keychain desbloqueado é acessível ao mesmo usuário (DB-46).** Qualquer processo do usuário com a
  sessão desbloqueada lê a senha salva pelo `--save-password`. No Linux, um Secret Service bloqueado
  pode pedir a senha da sessão; sem sessão D-Bus, o recurso não funciona e o caminho é o
  `--password-file`. A CI não tem Secret Service, então só o armazenamento falso (`keyring-core`
  mock) e o caminho sem keychain são testados.
- **A senha do keychain passa por uma `String` da `keyring-core`** antes de virar `Password`, e essa
  cópia não é zerada.
- **Sem manifesto, arquivo desconhecido segue o `--engine` ou o perfil.** O restore e o verify reconhecem
  PostgreSQL, SQLite, MySQL e MongoDB pelo cabeçalho; um arquivo que não bate com nenhum deles segue o
  `--engine` (ou o perfil) e, sem eles, o caminho do PostgreSQL. Quem recusa o arquivo é a checagem do
  adaptador (`pg_restore --list`, cabeçalho do `mysqldump`, número mágico do archive), com código 10.
- **Perfil aponta para um caminho, não para um arquivo fixo.** Quem consegue trocar o arquivo nesse
  caminho troca a senha usada pelo perfil. As regras de permissão e de symlink valem a cada uso, e a
  proteção da pasta onde o arquivo fica é responsabilidade do usuário.
- **v0.1.0 sem avisos de terceiros.** O tarball publicado em 2026-10-21 não traz as notas de licença
  das dependências embutidas. Corrigido no workflow (DB-35); a v0.1.1 já inclui o arquivo. Use a v0.1.1 em vez da v0.1.0.
- **SQLite: `-wal`/`-shm` ao lado da origem.** Em modo WAL, o próprio SQLite cria esses arquivos
  ao lado da origem, mesmo numa abertura só para leitura, e eles podem ficar depois do backup. É o
  comportamento de qualquer leitor WAL e não altera os dados. Apagá-los seria pior: se a aplicação
  abrir o banco no meio, ela perde dados. A alternativa (`immutable=1`) daria leituras erradas com
  um escritor ativo. O `backup run` avisa quando os criou.
- **SQLite: limites da detecção de destino em uso.** A varredura de `/proc` só existe no Linux e só
  enxerga processos do mesmo usuário (ou todos, como root). No macOS, no Windows ou com a aplicação
  rodando como outro usuário, só a checagem de lock vale, e ela não vê uma conexão parada em modo
  rollback. Nesses casos, feche a aplicação antes do `--overwrite`. Ainda resta uma janela pequena
  entre a última checagem e a troca do arquivo.
- **Manifesto v2 não é lido pela v0.1.x.** A v0.1.x recusa com código 10 e mensagem clara, sem
  alterar nada. Use no restore uma versão igual ou mais nova que a do backup. O contrário é
  garantido e testado: a versão atual lê manifestos v1.
- **SQLite: escritores em modo rollback esperam.** Quando a cópia é reiniciada por escrita
  concorrente, o restante é copiado num passo só e, em modo rollback (não WAL), os escritores esperam
  até ele terminar. Em WAL, não.
- **`.partial` órfão recente.** Um `.partial` deixado por `kill -9` ou queda de energia só é
  removido pelo próximo `backup run` depois de 10 minutos parado. A espera protege um `.partial` de
  uma v0.1.x, que não usa lock, rodando no mesmo diretório. Até lá ele só ocupa espaço: nunca vira
  backup. Em sistemas de arquivos de rede, o `flock` pode não funcionar entre máquinas.
- **MySQL: consistência só para InnoDB.** O `--single-transaction` dá um snapshot consistente só de
  tabelas transacionais. Tabelas MyISAM, MEMORY etc. podem ficar inconsistentes entre si se houver
  escrita durante o backup. O `backup run` lista essas tabelas no log, no JSON e no manifesto
  (`non_transactional_tables`); não usamos `--lock-all-tables` porque ele bloqueia escritas no
  servidor inteiro.
- **MySQL: restore não transacional e sem sobrescrita.** O dump SQL é aplicado comando a comando;
  uma falha no meio deixa o banco parcial, que o restore apaga em seguida. Se o `DROP` falhar (por
  exemplo, sem permissão), a mensagem avisa que o banco incompleto ficou. Restaurar sobre um banco
  existente ainda não é possível.
- **MySQL: `DEFINER` e privilégios.** Triggers, views e rotinas levam o `DEFINER` da origem. Para
  recriá-los com outro usuário, o destino exige `SET_ANY_DEFINER` (MySQL 8.2+; `SET_USER_ID` antes)
  ou `SUPER`; com o binlog ligado (padrão), triggers e functions exigem `SUPER` ou
  `log_bin_trust_function_creators=1`. A sonda recusa o restore antes de carregar dados, mas a
  solução continua sendo conceder o privilégio ou restaurar com o usuário certo. O backup de eventos
  e rotinas exige `EVENT` e `SHOW_ROUTINE`.
- **MySQL: trigger ou evento com `;` no fim do corpo.** É um defeito do MySQL: o objeto criado por um
  cliente que envia vários comandos de uma vez gera um dump que o próprio `mysql` não reaplica. O
  `backup run` agora recusa esse dump (código 8) e diz qual objeto recriar. A detecção olha o fim
  do comando (últimos 32 bytes); uma variação que o `mysqldump` não gera hoje passaria despercebida
  e cairia na falha limpa do restore (código 11, banco apagado).
- **MySQL: chave RSA sem TLS em `localhost`.** Sem TLS (permitido só em `localhost`), o
  `caching_sha2_password` precisa da chave pública do servidor, pedida com
  `--get-server-public-key`. Ela não é validada, o que só é aceitável porque o tráfego não sai da
  máquina.
- **MySQL com `--allow-unverified` executa SQL de terceiros.** Um `.sql` sem checksum conhecido roda
  com as permissões do usuário informado, dentro do banco novo. As recusas de `USE`/`CREATE DATABASE`
  e os comandos do cliente desligados reduzem o alcance, mas não substituem a confiança na origem
  do arquivo: o SQL ainda pode, por exemplo, alterar outros bancos com nome qualificado se o usuário
  tiver permissão. Use um usuário de restore com privilégios só no banco de destino.
- **Senhas de exemplo no Compose de desenvolvimento.** Os perfis opcionais `mysql` e `mongodb` têm
  valores padrão (`dev-change-me`). Exigir as variáveis quebraria o `docker compose` de quem só usa
  o PostgreSQL, porque o Compose interpola até os serviços de perfis desativados. Os serviços escutam
  só em `127.0.0.1` e o `.env.example` define valores próprios.

- **MongoDB: sem instantâneo de um único instante.** O `mongodump` de um banco lê cada coleção por
  uma consulta própria, em paralelo, e o `--oplog` (o mecanismo de instantâneo) só existe para o
  dump do servidor inteiro. Escritas durante o backup podem deixar coleções inconsistentes entre si,
  em standalone e em replica set. A CLI avisa em todo backup; veja
  [`arquitetura.md`](arquitetura.md#mongodb-topologia-e-consistência).
- **MongoDB: restore não transacional e sem sobrescrita.** O `mongorestore` insere coleção a
  coleção; uma falha no meio deixa o banco parcial, que o restore apaga em seguida (`dropDatabase`,
  que exige o privilégio `dropDatabase`, por exemplo com `dbAdmin` ou `dbOwner`). Se o `dropDatabase`
  falhar, a mensagem avisa que o banco incompleto ficou. Restaurar sobre um banco existente não é
  possível.
- **MongoDB: janela entre a checagem do destino e a primeira escrita.** O MongoDB cria o banco na
  primeira escrita e não tem um `CREATE DATABASE` que falhe quando ele já existe. Se outro cliente
  criar o mesmo banco depois da checagem e antes de o `mongorestore` gravar, uma falha do restore
  apagaria o banco inteiro, inclusive o que esse cliente gravou. A janela dura o tempo de subir o
  container do runner Docker (segundos).
- **MongoDB: usuários e roles fora do backup.** O dump é de um banco sem `--dumpDbUsersAndRoles`:
  contas e permissões não são salvas nem restauradas.
- **MongoDB: `--bypassDocumentValidation` no restore.** Documentos legados que violam o validador
  da coleção são restaurados (o validador também é restaurado). Isso exige o privilégio
  `bypassDocumentValidation` no banco de destino, que `dbAdmin`, `dbOwner` e `restore` têm.
- **MongoDB: a senha fica copiada em `String` dentro do driver.** O `Credential` do driver guarda a
  senha sem zerar a memória durante a conexão. O `Password` do projeto zera os bytes, mas a cópia do
  driver não.
- **MongoDB com `--allow-unverified` grava dados de terceiros.** Um archive sem checksum conhecido
  grava os documentos, índices, validadores e pipelines de views dele no banco novo, com as
  permissões do usuário informado. O formato carrega dados e metadados, não comandos, e a leitura do
  archive confere a estrutura; o `mongorestore` ainda confere o CRC de cada coleção. Mesmo assim,
  use um usuário de restore com privilégios só no banco de destino.
- **MongoDB: Unauthorized (código 13) na conexão vira falha de autenticação (código 3).** É o mesmo
  critério do erro 1044 do MySQL, mesmo quando o usuário autenticou e só não enxerga o banco.
- **MongoDB: time series não são suportadas.** O `mongodump` grava os dados delas em
  `system.buckets.<nome>`. O backup roda o `mongodump` até o fim e só então recusa o archive (código
  8, nada é publicado); o restore de um archive assim sai com código 10. Não há como excluir a
  coleção do backup.
- **MongoDB: limites da senha.** O SCRAM-SHA-256 aplica o SASLprep: senhas com caracteres de controle
  ou fora do Unicode 3.2 (como emoji) não autenticam, e o próprio servidor não deixa criá-las.
- **MongoDB: IPv6 e `--host` com colchetes** não foram testados.
- **Docker: o cancelamento deixa volumes anônimos vazios.** O cancelamento remove o container com
  `docker rm --force`, sem `--volumes`. Imagens que declaram `VOLUME` (`postgres`, `mysql`, `mongo`)
  deixam um ou dois volumes anônimos vazios por cancelamento. Já existia para PostgreSQL e MySQL; o
  runner compartilhado (`process.rs`) não foi alterado no DB-21. Limpe com `docker volume prune`
  depois de conferir o que será apagado.

## Diferenças por sistema operacional

No macOS e no Windows a CI roda os testes unitários, o SQLite pela CLI e a abertura do app. Os SGBDs de
servidor, o keychain real e o cancelamento só são testados no Linux. Os pacotes desses dois sistemas não são
assinados por um desenvolvedor reconhecido.

| Tema | Linux (testado) | macOS | Windows |
| --- | --- | --- | --- |
| Permissões de backup e arquivo de senha | `0700`/`0600` aplicados e conferidos | mesmo modelo POSIX, esperado igual | sem modo POSIX: a CLI não confere permissões; proteger por ACL |
| Arquivo `.partial` em uso | `flock` no próprio arquivo | `flock` em um arquivo à parte, na pasta temporária (no próprio, trava o SQLite) | handle que impede apagar e renomear (um lock impediria a escrita) |
| Cancelamento | SIGINT (Ctrl+C) | SIGINT | Ctrl+C via console; sem `kill -INT` |
| Runner Docker com TLS | monta `/etc/ssl/certs` | Docker Desktop; caminho de certificados diferente | Docker Desktop; montagem de certificados não suportada hoje |
| Cofre de credenciais | arquivo de senha ou Secret Service (zbus, sem libdbus) | Keychain | Credential Manager |
| `--network host` | suportado | limitado no Docker Desktop | limitado no Docker Desktop |

## Como revalidar

```bash
cargo clippy --workspace --exclude database-backup-desktop --all-targets -- -D warnings   # inclui a proibição de unwrap/expect
cargo test --workspace --exclude database-backup-desktop                                  # Docker necessário para integração e E2E
DBU_REQUIRE_NATIVE=1 cargo test -p database-backup-cli --test e2e   # com pg_dump 17 instalado
docker run --rm -v "$PWD":/repo -w /repo rhysd/actionlint:latest -no-color
gh api repos/aqu1no1/database-backup-utility/branches/main/protection   # checks obrigatórios
```
