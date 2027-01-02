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
| `.github/workflows/release.yml` | **Apenas `workflow_dispatch`** | Validação, testes, build da CLI e do desktop para Linux, macOS e Windows, teste dos pacotes e, fora do ensaio, tag e GitHub Release |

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

Check obrigatório na `main`: **`CI OK`**. Ele espera todos os outros jobs, aceita os que foram pulados
de propósito e falha se algum falhar ou for cancelado. `Rust / Supply Chain` nunca é pulado.

### Jobs pulados

Em um PR, o job `Áreas alteradas` lê os arquivos do diff e o `.github/scripts/ci_changes.py` decide o
que roda:

| Mudança | Jobs de Rust | Angular | Tauri |
| --- | --- | --- | --- |
| Só documentação (`docs/`, `*.md`, licenças) | não | não | não |
| Só Angular (`apps/desktop`, lockfile do pnpm) | não | sim | sim |
| Só Rust (`crates/`, `apps/cli`, `src-tauri`, `Cargo.*`) | sim | não | sim |
| Contrato da bridge, workflows ou caminho desconhecido | sim | sim | sim |

Na `main` tudo roda sempre, em cada merge. Só execuções de PR são canceladas por um push mais novo.

### Cache do Cargo

`Swatinem/rust-cache` guarda as dependências compiladas em três caches: `quality`, `integration` e
`tauri`. Os jobs de integração dividem o mesmo cache, gravado só pelo job do PostgreSQL, que compila o
workspace inteiro. A chave inclui a toolchain e o `Cargo.lock`. O workflow Release não usa cache, para
que o binário publicado saia de uma compilação limpa.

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

Troque o SHA e a tag do comentário no mesmo commit. O `dtolnay/rust-toolchain` é fixado no SHA da
branch `stable` e recebe `toolchain: stable` explicitamente, porque fixado por SHA ele não deduz o
toolchain pelo nome da ref. O Dependabot não cobre `github-actions`.

## Dependabot

O `.github/dependabot.yml` cobre Cargo e npm (pnpm) só com **atualizações de segurança**: o
`open-pull-requests-limit: 0` desliga as atualizações de versão, que continuam manuais. As correções
vêm agrupadas por ecossistema em PRs para a `main`, que passam pela CI e pela revisão normal; nada é
mesclado automaticamente. Os alertas e as atualizações de segurança são ligados em **Settings >
Advanced Security**.

O `package.json` da raiz não tem dependências nem scripts: ele existe porque o Dependabot o exige ao
lado do `pnpm-lock.yaml`. As dependências do desktop continuam em `apps/desktop/package.json`.

O Dependabot propõe a correção; quem bloqueia o PR continua sendo o `cargo deny check`.

## Primeira configuração do repositório

1. Adicione estes arquivos em uma branch via PR.
2. Execute `cargo generate-lockfile` localmente, faça commit de `Cargo.lock`.
3. Confirme um PR com CI verde e só então configure required checks.
4. Não habilite disparos por push de tag em `.github/workflows/release.yml`.

## Segurança

- `pull_request`, **não** `pull_request_target`, para executar código de contribuidores.
- Use permissões `contents: read` nos jobs de CI.
- Somente o job `Publicar` do workflow Release possui permissão `contents: write`.
- Não disponibilizar secrets em PRs de forks; testes usam credenciais efêmeras locais.
- No setup do repositório, confirme que o `GITHUB_TOKEN` tem permissão de criar releases/tags
  no repositório, e que as regras de tags permitem escrita do GitHub Actions.

Para publicar releases, consulte `docs/RELEASE_PROCESS.md`.
