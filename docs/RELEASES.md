# Roadmap de versões (planejamento)

> Este documento não substitui o `CHANGELOG.md`. Nada aqui implica publicação.

| Versão | Objetivo | Escopo planejado |
| --- | --- | --- |
| `v0.1.0` | PostgreSQL CLI — **implementada, publicação pelo DB-14** | Conexões, backup full local com streaming, verificação, restore testado, histórico SQLite, manifesto versionado, testes E2E e CI |
| `v0.1.1` | Correção da v0.1.0 | Mesmo código da v0.1.0 com Tokio 1.54.1 (RUSTSEC-2026-0384); tarball com `THIRD-PARTY-LICENSES.md` (avisos de licença das dependências) |
| `v0.2.0` | Multi-DBMS — **publicação pelo DB-32** | MySQL, MongoDB e SQLite, matriz de capacidades, testes por SGBD e binário `dbu` com comandos curtos |
| `v0.3.0` | CLI amigável — **publicação pelo DB-33** | SGBD inferido do arquivo, perfis de conexão sem senha e modo guiado no terminal (DB-40 a DB-42), MariaDB (DB-37), compressão zstd e criptografia age (DB-31). Planejada como v0.2.1; virou minor por trazer SGBD e manifesto novos |
| `v0.4.0` | Desktop — **publicação pelo DB-34** | App com conexões, backups, restauração, histórico e configurações; senha no keychain; pacote `.deb` para Linux; Tauri, Angular standalone, Tailwind CSS v4, Transloco `pt-BR`/`en-US` |
| `v0.5.0` | Agendamento e S3 — **publicação pelo DB-43** | Agendamento independente do desktop, fila de jobs, S3 compatível e retenção. Notificações Slack ficaram fora, sem versão definida |
| `v1.0.0` | Distribuição estável (sem milestone no Linear ainda) | Compatibilidade, verificações, instaladores, documentação e suporte |
| `v2.0.0` | Capacidades avançadas | Incremental/diferencial/PITR **onde houver suporte real** |

Projetos/milestones no Linear: https://linear.app/db-backup-utility/project/database-backup-utility-575328110532
