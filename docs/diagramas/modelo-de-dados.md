# Modelo do histórico interno

Schema aplicado pelas migrations `crates/history/migrations/0001_initial.sql`, `0002_restores.sql`,
`0003_restore_checksum_verified.sql`, `0004_restore_targets.sql`, `0005_profiles.sql`, `0006_mariadb.sql`, `0007_profile_keyring.sql`, `0008_settings.sql`, `0009_desktop_profiles.sql`, `0010_jobs.sql`, `0011_schedules.sql` e `0012_remotes.sql`. Datas em UTC no formato RFC 3339 e IDs UUID v7.

```mermaid
erDiagram
    CONNECTIONS ||--o{ BACKUP_JOBS : possui
    BACKUP_JOBS ||--o{ BACKUP_EXECUTIONS : executa
    BACKUP_EXECUTIONS ||--o{ BACKUP_ARTIFACTS : gera
    BACKUP_ARTIFACTS |o--o{ RESTORE_EXECUTIONS : restaurado_em
    PROFILES ||--o| PROFILE_VALIDATIONS : validado_em
    CONNECTIONS {
        text id PK
        text display_name UK
        text engine
        text host
        integer port
        text database_name
        text username
        text secret_ref
        text created_at
        text updated_at
    }
    BACKUP_JOBS {
        text id PK
        text connection_id FK
        text name
        text backup_type
        text created_at
    }
    BACKUP_EXECUTIONS {
        text id PK
        text job_id FK
        text status
        text started_at
        text finished_at
        integer duration_ms
        text error_message
    }
    BACKUP_ARTIFACTS {
        text id PK
        text execution_id FK
        text location
        text format
        integer size_bytes
        text checksum_sha256
        text tool_version
        text created_at
    }
    RESTORE_EXECUTIONS {
        text id PK
        text artifact_id FK
        text source_location
        text source_sha256
        integer checksum_verified
        text target_host
        integer target_port
        text target_database
        text mode
        text previous_database
        text status
        text started_at
        text finished_at
        integer duration_ms
        text error_message
    }
    PROFILES {
        text name PK
        text engine
        text host
        integer port
        text database_name
        text username
        text tls
        text auth_database
        text password_file
        integer keyring
    }
    JOBS {
        text id PK
        text kind
        text origin
        text connection
        text schedule
        text status
        text queued_at
        text started_at
        text finished_at
        text error_code
    }
    SCHEDULES {
        text name PK
        text connection
        int minute_of_day
        int weekdays
        text timezone
        int window_minutes
        text runner
        text output_dir
        int compress
        text recipients
        text recipients_file
        int enabled
        text next_run_at
        text last_run_at
        text created_at
        text remote
    }
    REMOTES {
        text name PK
        text bucket
        text region
        text prefix
        text endpoint
        text access_key_id
        text credential_file
        int keyring
    }
    SETTINGS {
        text key PK
        text value
    }
    FILE_PROFILES {
        text name PK
        text path
    }
    PROFILE_VALIDATIONS {
        text name PK
        text validated_at
    }
```

| Tabela | Guarda |
| --- | --- |
| `connections` | Dados não sensíveis da conexão. `secret_ref` aponta para onde a senha está (ex.: `env:DBU_PG_PASSWORD`), nunca a senha. |
| `backup_jobs` | Definição de um backup de uma conexão. Por enquanto só `full`. |
| `backup_executions` | Cada execução: `running`, `succeeded`, `failed` ou `canceled`, com duração e erro já sanitizado. |
| `backup_artifacts` | Arquivos gerados: local, formato, tamanho, SHA-256 e versão da ferramenta. |
| `restore_executions` | Cada restore: arquivo de origem (e o artefato, quando conhecido), se o checksum foi conferido com uma referência (`checksum_verified = 0` quando veio de `--allow-unverified`), destino sem senha, modo `create`/`overwrite`, banco anterior mantido, status, duração e erro saneado. |
| `profiles` | Perfis de conexão do `dbu connection add`, sem relação com as outras tabelas. `password_file` é só o caminho do arquivo de senha; `keyring` (0 ou 1) marca que a senha está no keychain do sistema, nunca junto com `password_file`; `auth_database` só existe no MongoDB. |
| `jobs` | Fila de backups e restaurações do desktop e dos agendamentos: `queued`, `running`, `succeeded`, `failed` ou `canceled`, com o nome da conexão e o código do erro. Registra também o que falhou antes de virar execução. |
| `schedules` | Agendamentos: conexão, horário, dias (bits, segunda = 1), fuso, janela, opções do backup e próxima execução. Só chaves públicas age, nunca senha. Sem chave estrangeira: os `jobs` guardam o nome e continuam depois da remoção. |
| `remotes` | Armazenamentos S3: bucket, região, prefixo, endpoint e access key ID. A chave secreta fica num arquivo (só o caminho é salvo) ou no keychain. |
| `settings` | Configurações do desktop (`runner` e `backup_directory`), uma linha por chave; outras chaves são recusadas. |
| `file_profiles` | Conexões SQLite salvas pelo desktop: só o nome e o caminho absoluto do arquivo. Um nome nunca existe aqui e em `profiles` ao mesmo tempo (triggers ignoram o insert duplicado). |
| `profile_validations` | Quando o último teste de um perfil de servidor passou (status "Validada" no desktop). Some junto com o perfil. |

- Tabelas `STRICT`, chaves estrangeiras ativas e `ON DELETE CASCADE`.
- Nenhuma coluna guarda senha ou token; um teste verifica isso (`profiles.password_file` é um caminho, a única exceção ao nome).
- Para identificar um artefato sem o histórico, o backup (DB-10) vai gravar um arquivo de metadados ao lado do dump.
