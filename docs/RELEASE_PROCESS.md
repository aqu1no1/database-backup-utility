# Processo de release manual

**Decisão invariável:** releases são publicadas **somente** em GitHub → Actions → Release →
**Run workflow**, selecionando a branch `main` e a versão `vX.Y.Z`.
Não há push de tag como gatilho e merges na `main` não publicam automaticamente.

## Preparar a release (via Pull Request)

1. Concluir e validar os requisitos da milestone no Linear.
2. Atualizar `[workspace.package].version` em `Cargo.toml` e `version` em `apps/desktop/package.json`.
   O release falha se uma delas for diferente da versão pedida.
3. Garantir que `Cargo.lock` esteja versionado (`cargo generate-lockfile`, se necessário).
4. Transferir entradas implementadas e verificadas de `[Unreleased]` para uma seção como:

```markdown
## [X.Y.Z] - AAAA-MM-DD

### Added
- Mudança implementada e verificada.
```

O bloco acima é **apenas um exemplo**. Não registre funcionalidades ainda não implementadas.
O `[Unreleased]` fica vazio acima da nova seção, e o comentário de instruções fica dentro dele:
o script extrai o texto da seção da versão até o fim do arquivo, então nada além das notas
pode vir depois dela.

5. Validar localmente com os mesmos passos do job de release:

```bash
python3 -m unittest discover -s .github/scripts -p 'test_*.py'
python3 .github/scripts/release_notes.py --version vX.Y.Z      # confere versão de todos os membros do workspace e o changelog
cargo fmt --all -- --check
cargo clippy --workspace --exclude database-backup-desktop --all-targets --locked -- -D warnings
cargo test --workspace --exclude database-backup-desktop --lib --bins --locked
cargo test --workspace --exclude database-backup-desktop --tests --locked                         # Docker necessário
cargo build --locked --release -p database-backup-cli --bin dbu
./target/release/dbu --version                                  # deve mostrar X.Y.Z
cargo deny check                                                # se instalado
cargo about generate --locked about.hbs > /tmp/THIRD-PARTY-LICENSES.md   # cargo-about 0.9.2 com --features cli
```

6. Enviar via PR e fazer merge na `main` quando os checks passarem.

## Ensaio

Rode o workflow com `dry_run` marcado (é o padrão). Ele valida a versão e o changelog, compila, roda os
testes, empacota e testa o pacote, sem criar tag nem release. Aceita qualquer branch, então dá para
ensaiar o PR de release antes do merge. Os artefatos ficam 7 dias na página da execução.

## Publicação (somente manual)

1. Acesse `Actions > Release > Run workflow` no GitHub.
2. Selecione `main`, informe, por exemplo, `v0.1.0` e **desmarque `dry_run`**.
3. `Validar` confere a versão do workspace, a seção do changelog, a ausência de tag e release e se a
   CI deste commit na `main` está verde.
4. `CLI / Compilar e testar o pacote` roda formatação, Clippy, testes unitários, integração e o build da
   CLI. Depois extrai o tarball e faz backup, verify e restore de um SQLite com o binário empacotado.
5. `Desktop / Compilar e testar o .deb` roda lint, testes e build do Angular, gera o `.deb`, instala o
   pacote, abre o app e desinstala.
6. `macOS` e `Windows / Compilar e testar os pacotes` geram a CLI e o app para cada sistema, testam o
   pacote da CLI com um SQLite e abrem o app a partir do pacote instalado.
7. `Reunir artefatos e checksums` junta os seis pacotes e gera o `SHA256SUMS.txt`.
8. `Publicar`, o único job com permissão de escrita, confere os checksums, cria a **tag anotada na SHA
   validada** e publica o GitHub Release com as notas, os seis pacotes e o SHA256SUMS.

### Publicar um commit anterior

Se a `main` já recebeu mudanças da versão seguinte, informe em `commit` o SHA completo do último commit
que faz parte da versão. Continue selecionando a branch `main`. O job `Validar` recusa um commit que não
esteja na `main` ou sem CI verde, e tudo é compilado, testado e marcado com a tag nesse commit.

Se o GitHub recusar a criação da tag porque os workflows daquele commit são diferentes dos atuais, nada é
publicado. Nesse caso, pare e decida a recuperação manual antes de tentar de novo.

## Depois de publicar

1. Baixar o tarball, o `.deb` e o `SHA256SUMS.txt` do Release e rodar `sha256sum -c SHA256SUMS.txt`.
2. Extrair e conferir `dbu --version` e o link `database-backup -> dbu`.
3. Mover o card de release para Done no Linear e fechar o milestone.

## Observações de segurança

- A primeira publicação só deve ocorrer quando a CLI realmente realizar backup/restore.
- Não inclua `.env`, senhas, dumps, logs privados nem arquivos temporários nos artefatos.
- A publicação só roda na `main`; em outra branch, só o ensaio funciona.
- Se o upload da release falhar **depois** de criar a tag, a tag já existirá; não force-push
  nem reescreva tags. Investigue e faça recuperação manual controlada.
- Se regras de branch/tag impedirem criação de tags pelo GitHub Actions, configure
  explicitamente a permissão exigida no repositório.
- Os pacotes de Windows e macOS não têm assinatura de um desenvolvedor reconhecido. Assinar exige um
  certificado de assinatura de código (Windows) e uma conta paga do Apple Developer Program (macOS).
