# CI, Pull Requests e automações

## Branches e Pull Requests

- Branch principal `main` protegida; não commitar diretamente, exceto setup inicial se preciso.
- Sempre criar a branch a partir da `main` atualizada (`git switch main && git pull --ff-only`).
- Padrão `<tipo>/<id-linear>-<descrição>` em inglês, por exemplo `feat/db-9-pg-dump-runner`;
  tipos `feat`, `fix`, `docs`, `test`, `chore`, `ci`, `refactor`, `perf`.
- Commits e títulos de PR em inglês no padrão Conventional Commits. Detalhes na seção
  "Branches, commits e Pull Requests" do `AGENTS.md`.
- Abra PR vinculando a issue Linear e preencha `.github/pull_request_template.md`.
- Após todos os checks relevantes passarem, usar **Squash & Merge**.
- Não exigir revisão externa se o projeto tiver apenas um mantenedor, mas exigir checks na main.

## Workflows

| Workflow | Gatilho | Escopo |
| --- | --- | --- |
| `.github/workflows/ci.yml` | PR e push na main | Rustfmt, Clippy, testes unitários, build, integração PostgreSQL e E2E de backup/restore; Angular quando disponível |
| `.github/workflows/audit.yml` | Semanal + manual | Advisories RustSec (`cargo deny check advisories`) para pegar alertas novos sem PR |
| `.github/workflows/release.yml` | **Apenas `workflow_dispatch`** | Validação, testes, build Linux, tag e GitHub Release |

O job `Rust / PostgreSQL Integration` roda `cargo test --workspace --tests` com o cliente
PostgreSQL 17 instalado e `DBU_REQUIRE_NATIVE=1`, então os cenários E2E rodam com os runners
`docker` e `native`. Se o job falhar, o artefato **`e2e-logs`** (retenção de 7 dias) traz stdout e
stderr de cada passo da CLI nos cenários que falharam. Os testes conferem que nenhuma senha aparece
nessas saídas antes de gravá-las. Apesar do nome, o mesmo `cargo test --workspace --tests` também roda
os testes de integração MySQL e MongoDB (Testcontainers, só com o runner Docker, porque o runner não
traz clientes compatíveis); o nome do job é mantido porque é um check obrigatório.

O job `Rust / Supply Chain` roda `cargo deny check` (advisories, licenças, bans e fontes, conforme o
`deny.toml`) em todo PR e push na `main`. Quando ele falhar, siga a triagem do §4.4 de
[`seguranca-rust.md`](seguranca-rust.md#44-triagem-de-achados): corrigir com a menor atualização
possível ou registrar a exceção (ID, motivo, condição de remoção) em `seguranca.md`. Nunca afrouxe o
`deny.toml` em silêncio.

O job `Tauri / Build & Smoke` compila o app desktop no Linux e confere que ele continua aberto. Os jobs
de Rust excluem essa crate, que exige o WebKitGTK.

Checks obrigatórios na `main`: `Rust / Quality & Unit`, `Rust / PostgreSQL Integration` e
`Rust / Supply Chain`. Angular só passa a ser exigido depois de implementado.

## Toolchain do Rust

A versão do Rust vem **só** do `rust-toolchain.toml` (canal exato e componentes `clippy` e
`rustfmt`). Todo job roda `rustup toolchain install`, que lê o arquivo; nenhum workflow fixa a versão
em outro lugar. Localmente, o `rustup` usa o mesmo arquivo automaticamente dentro do repositório.

Atualização deliberada, a cada nova Rust stable (~6 semanas, card recorrente no Linear) ou antes, se
houver advisory na toolchain:

1. Branch `chore/rust-1.NN` e trocar o `channel` no `rust-toolchain.toml`.
2. Verificação completa (`fmt`, `clippy --locked`, `build --locked`, `test --locked`, `cargo deny check`).
3. Lints novos do Clippy corrigidos no mesmo PR. Exceção localizada só com justificativa no PR.
4. Revisar as "Exceções ativas" de `seguranca.md`.
5. PR `chore: update Rust to 1.NN`, sem mudanças funcionais junto.

## Actions fixadas por SHA

Toda `uses:` aponta para um commit SHA, com a tag correspondente ao lado
(`actions/checkout@<sha> # v7.0.1`). Assim, uma tag movida ou comprometida no repositório da action
não muda o que roda aqui. Para atualizar:

```bash
gh api repos/actions/checkout/commits/v7 --jq .sha    # SHA atual da tag
```

Troque o SHA e a tag do comentário no mesmo commit. O Dependabot cobre `github-actions` e propõe
atualizações dos SHAs; confira também a tag no comentário durante a revisão. A instalação do Rust
continua lendo o `rust-toolchain.toml`, sem uma action que escolha outra versão.

## Dependabot

O `.github/dependabot.yml` cobre Cargo, npm (pnpm) e GitHub Actions, com verificações de versões
às segundas-feiras e limite de cinco PRs de versão por ecossistema. O fluxo segue o AcadFlow Web,
adaptado ao workspace Rust e ao desktop Angular: não há configuração de Docker porque o projeto
não tem Dockerfile. As imagens dos bancos no Compose e nos testes continuam com atualização manual.

As correções de segurança de Cargo e npm continuam agrupadas por ecossistema, separadas das
atualizações de versão. O limite de PRs de versão não desliga os PRs de segurança. Os commits usam
`chore(deps)` para pacotes e `ci(deps)` para Actions. Todos os PRs são para a `main`, passam pela CI
e exigem revisão; nada é mesclado automaticamente. A toolchain do Rust continua com atualização
deliberada pelo DB-36, não pelo Dependabot.

Os alertas e as atualizações de segurança são ligados em **Settings > Advanced Security**.

O `package.json` da raiz não tem dependências nem scripts: ele existe porque o Dependabot o exige ao
lado do `pnpm-lock.yaml`. As dependências do desktop continuam em `apps/desktop/package.json`.

O Dependabot propõe a correção; quem bloqueia o PR continua sendo o `cargo deny check`.

### Como verificar o funcionamento

Use uma conta com permissão administrativa no repositório para consultar as configurações:

```bash
gh api repos/aqu1no1/database-backup-utility/automated-security-fixes
gh api repos/aqu1no1/database-backup-utility/vulnerability-alerts
gh api 'repos/aqu1no1/database-backup-utility/dependabot/alerts?state=open'
```

O primeiro endpoint retorna `enabled: true` e `paused: false` quando as atualizações estão ativas.
O segundo responde sem corpo (HTTP 204) quando os alertas estão ativos. HTTP 404 também pode
indicar falta de permissão; não conclua que o recurso está desligado sem conferir a conta.

Em **Insights > Dependency graph > Dependabot**, confira as execuções por ecossistema e seus logs.
Uma execução com `security_update_not_possible` significa que o bot detectou o problema, mas as
restrições das dependências impedem a correção automática; mudar o agendamento não resolve isso.

Na verificação de 30/11/2026, os alertas e as atualizações de segurança estavam ativos. A execução
[1737484871](https://github.com/aqu1no1/database-backup-utility/actions/runs/46321360789)
falhou ao atualizar `glib`: a árvore GTK3/Tauri permite `0.18.5`, mas a correção do
GHSA-wrw7-89jp-8q8g começa em `0.20.0`. O alcance e a limitação estão em
[`seguranca.md`](seguranca.md#desktop-tauri). Não force uma versão incompatível nem dispense o alerta.

O catálogo do GitHub e o RustSec podem apresentar achados diferentes. Na mesma verificação,
o `cargo-deny` da CI apontava RUSTSEC-2026-0620 em `curve25519-dalek 4.1.3`, enquanto o alerta aberto
do Dependabot era o de `glib`. Mantenha o audit semanal e faça a triagem do §4.4 de
[`seguranca-rust.md`](seguranca-rust.md#44-triagem-de-achados); configurar o bot não corrige
automaticamente os achados existentes.

As mudanças no YAML só passam a valer depois de integradas na branch padrão. A validação local
da configuração não comprova uma execução futura do serviço.

## Primeira configuração do repositório

1. Adicione estes arquivos em uma branch via PR.
2. Execute `cargo generate-lockfile` localmente, faça commit de `Cargo.lock`.
3. Confirme um PR com CI verde e só então configure required checks.
4. Não habilite disparos por push de tag em `.github/workflows/release.yml`.

## Segurança

- `pull_request`, **não** `pull_request_target`, para executar código de contribuidores.
- Use permissões `contents: read` nos jobs de CI.
- Somente o job de release possui permissão `contents: write`.
- Não disponibilizar secrets em PRs de forks; testes usam credenciais efêmeras locais.
- No setup do repositório, confirme que o `GITHUB_TOKEN` tem permissão de criar releases/tags
  no repositório, e que as regras de tags permitem escrita do GitHub Actions.

Para publicar releases, consulte `docs/RELEASE_PROCESS.md`.
