# Desktop (Angular)

O app desktop fica em `apps/desktop`: Angular 22 standalone, TypeScript estrito, sem SSR,
gerenciado por PNPM no workspace da raiz (`pnpm-workspace.yaml` e `pnpm-lock.yaml`). Já existem o
design system (Tailwind CSS v4, tema escuro e claro, componentes compartilhados) e o shell com a
sidebar (DB-26), o i18n com Transloco (DB-25), o contrato com o backend (DB-52 e DB-24), o Tauri
(DB-45) e as telas Configurações, Painel, Histórico, Agendamentos, Conexões (DB-48), Backups (DB-49)
e Restauração (DB-50).

O design de referência fica no repositório de designs, em `database-backup-utility/` (telas em
`design-source/`, tokens em `angular/`).

## Estrutura

```text
apps/desktop/
├── public/                     # Arquivos estáticos copiados para o build
├── src/
│   ├── app/
│   │   ├── core/theme/         # ThemeService: tema escuro (padrão) ou claro, salvo em dbu-theme
│   │   ├── layout/
│   │   │   ├── shell/          # Sidebar + <router-outlet>
│   │   │   └── sidebar/        # Marca, navegação, idioma, Configurações e conexão ativa
│   │   ├── features/
│   │   │   └── dashboard/      # Painel, carregado sob demanda
│   │   ├── shared/
│   │   │   ├── ui/             # Componentes do design system
│   │   │   ├── pipes/          # fileSize, duration, dateTime, shortKey
│   │   │   └── utils/          # Funções puras: formatação e validação de chave age
│   │   ├── app.config.ts       # Providers globais (router, erros, tema)
│   │   ├── app.routes.ts       # Rotas de topo; cada feature com loadComponent/loadChildren
│   │   └── app.ts              # Componente raiz, só renderiza o shell
│   ├── index.html
│   ├── main.ts
│   └── styles.css              # Tailwind, tokens de cor dos dois temas, fontes e utilities
├── .postcssrc.json             # Plugin do Tailwind CSS v4 para o build do Angular
├── angular.json
├── eslint.config.js
└── package.json
```

| Diretório | Responsabilidade | Situação |
| --- | --- | --- |
| `src/app/layout/` | Estrutura do app: shell e sidebar | Criado (`shell`, `sidebar`) |
| `src/app/features/<nome>/` | Páginas, componentes, serviços e modelos de uma funcionalidade | Criado (`dashboard`, `history`, `settings`, `schedules`, `connections`) |
| `src/app/core/` | Tema, i18n, configuração global, mapeamento de erros e bridge Tauri | Criado (`theme`); i18n no DB-25, backend no DB-52 |
| `src/app/shared/` | UI, pipes e funções puras usadas por mais de uma feature | Criado (`ui`, `pipes`, `utils`) |
| `public/i18n/` | Traduções `pt-BR.json` e `en-US.json` | Criar com o Transloco (DB-25) |
| `src-tauri/` | App Rust/Tauri, capabilities e comandos | Criado (DB-45); comandos de leitura e configurações no DB-24 |

Regras:

- Pastas só nascem com o primeiro arquivo que as usa; não há diretórios vazios reservados.
- Cada feature é carregada sob demanda a partir de `app.routes.ts`. Uma feature não importa outra;
  o que for usado por duas ou mais vai para `shared/`.
- Os `*.spec.ts` ficam ao lado do arquivo testado.
- O seletor dos componentes usa o prefixo `app-` (verificado pelo ESLint).
- O frontend não contém regra de backup ou restore; ele chama comandos Tauri e mostra o estado.

## Estilo e tema

- **Tailwind CSS v4** pelo PostCSS (`.postcssrc.json`). A paleta padrão do Tailwind é removida
  (`--color-*: initial`): só existem os tokens do design, como `bg-surface`, `text-fg-muted`,
  `border-border` e `bg-danger-bg`.
- **Tema:** escuro é o padrão. O claro é ligado por `data-theme="light"` no `<html>`, que redefine
  as mesmas variáveis. O `ThemeService` aplica o tema na inicialização e guarda a escolha em
  `localStorage` (`dbu-theme`), que é uma preferência não sensível. Não há opção "seguir o sistema".
- **Fontes:** IBM Plex Sans (texto) e JetBrains Mono (dados, IDs, caminhos) vêm dos pacotes
  `@fontsource`, só com os subconjuntos latin e latin-ext. Elas entram no build como arquivos
  locais, sem Google Fonts, porque o app precisa funcionar offline e o CSP do Tauri bloqueia origem
  externa.
- **Utilities do projeto** (em `styles.css`): `overline` (sobretítulo em mono), `card` (superfície
  com borda), `card-inset` (fundo do canvas), `control` (campo de 44 px) e a classe `data-table`
  para tabelas.
- **Movimento:** a barra de progresso indeterminada para de animar com
  `prefers-reduced-motion: reduce`.

## Componentes (`shared/ui`)

Nenhum componente tem texto fixo: rótulos e mensagens chegam por input ou por conteúdo projetado,
para o i18n (DB-25) entregar as traduções. Estados desabilitados sempre mostram o motivo.

| Componente | Uso |
| --- | --- |
| `button[appButton]`, `a[appButton]` | Variantes `primary`, `secondary`, `destructive` e `text`; tamanho `sm` para tabelas |
| `app-status-badge` | Status `success`, `running`, `warning`, `danger` e `planned`; o símbolo é decorativo |
| `app-tag` | Etiqueta com contorno: criptografado, comprimido, SGBD |
| `app-stepper` | Etapas numeradas; a atual com `aria-current="step"` |
| `app-field` + `appControl` | Rótulo, campo, ajuda e erro, ligados por `for`, `aria-describedby` e `aria-invalid` |
| `app-check` | Checkbox com rótulo e motivo quando desabilitado |
| `app-option-card` | Card de opção com rádio: selecionado, normal ou desabilitado com motivo |
| `app-segmented` | Escolha entre poucas opções (`aria-pressed`), como barra ou como filtros em pílula, com a dica da opção escolhida |
| `app-file-picker` | Caminho escolhido e botão; só emite `pick`, quem usa abre o diálogo |
| `app-public-key-list` | Lista editável de chaves públicas age, com validação de formato e duplicata |
| `app-metric-card`, `app-info-card`, `app-note` | Cards de métrica, de informação e nota tracejada |
| `app-alert` | Erro (`role="alert"`, com o `code` estável) ou atenção |
| `app-error-alert` | Falha de uma operação: traduz o `code` do `AppError`; outro erro vira mensagem genérica |
| `app-progress` | Progresso determinado ou indeterminado (texto da etapa e dos bytes gravados) |
| `app-dialog` | Modal sobre o `<dialog>` nativo (foco preso, Esc fecha) |
| `app-page-header` | Sobretítulo, `h1` e ações da página |

Os pipes `fileSize`, `duration` e `dateTime` formatam pelo idioma do `LanguageService`. `shortKey` encurta chaves públicas (12 primeiros e 6 últimos caracteres).

## Tauri

`src-tauri/` (Tauri 2, crate `database-backup-desktop`) abre o build do Angular numa janela.
O instalador só é gerado pelo workflow Release (ver [Pacote](#pacote)).

- **Capabilities** (`capabilities/main.json`): `dialog:allow-open`, `dialog:allow-save` e os comandos
  do app (`allow-history-list`, `allow-connections-list`, `allow-connections-add`,
  `allow-connections-test`, `allow-connections-remove`, `allow-engines-capabilities`,
  `allow-artifacts-list`, `allow-backup-start`, `allow-backup-cancel`, `allow-backup-verify`,
  `allow-keys-generate`, `allow-keys-public`, `allow-settings-get` e `allow-settings-set`) na janela
  `main`. O `build.rs` declara os comandos no `AppManifest`, então um
  comando novo só funciona depois de entrar na capability. Sem `core:default`, shell ou filesystem. O `tauri-plugin-dialog` depende do
  `tauri-plugin-fs`, que não é registrado nem tem permissão. A cópia da chave pública (K1) usará
  `navigator.clipboard`, sem plugin.
- **CSP:** nenhuma origem externa, script só do app. `style-src` aceita `'unsafe-inline'` porque o
  Angular insere os estilos dos componentes em execução; `dangerousDisableAssetCspModification` em
  `style-src` impede o Tauri de acrescentar um nonce, que anularia essa permissão. O `inlineCritical`
  do Angular fica desligado porque depende de um handler inline, que a CSP bloqueia. A `devCsp`, usada
  só no `tauri dev`, libera também o script inline e o WebSocket do `ng serve`.
- **Ícones:** gerados de `icons/icon.svg` do repositório de designs com `pnpm tauri icon`.
- **Linux:** compilar exige `libwebkit2gtk-4.1-dev` e `libgtk-3-dev`. Por isso os comandos Cargo do
  workspace usam `--exclude database-backup-desktop`, e a CI compila o app no job `Tauri / Build & Smoke`.
  Esse job confirma que o processo continua aberto por 20 s; não confere o conteúdo da tela.

### Pacote

O workflow Release gera um `.deb` com `src-tauri/tauri.release.conf.json`, que só é usado ali; o
`tauri.conf.json` mantém `bundle.active` desligado. O pacote é compilado no Ubuntu 24.04, para aceitar uma
glibc mais antiga que a da imagem padrão da CI, e leva as licenças de terceiros do Rust, do JavaScript e
das fontes. O `smoke_deb.sh` instala o pacote, abre o app, confere que a tela inicial leu o histórico e
desinstala.

Não há AppImage: para gerá-lo, o empacotador do Tauri baixa o `linuxdeploy-plugin-appimage` da tag móvel
`continuous`, sem conferir checksum, o que não atende à política de dependências fixadas do projeto.

## Bridge Angular ↔ Rust (DB-24)

| Comando Tauri | Método do `Backend` | O que faz |
| --- | --- | --- |
| `history_list` | `listHistory()` | Backups e restaurações do histórico local, do mais novo ao mais antigo (até 200) |
| `connections_list` | `listConnections()` | Perfis salvos pela CLI (`dbu connection add`) |
| `schedules_list` | `listSchedules()` | Agendamentos com a próxima execução e o último resultado |
| `schedules_set_enabled` | `setScheduleEnabled(name, enabled)` | Pausa ou reativa um agendamento e devolve a lista atualizada |
| `schedules_add` | `addSchedule(schedule)` | Cria um agendamento no fuso do sistema e devolve a lista atualizada |
| `schedules_remove` | `removeSchedule(name)` | Remove um agendamento, sem apagar backups |
| `remotes_list` | `listRemotes()` | Armazenamentos S3 salvos, sem credenciais |
| `remotes_add` | `addRemote(remote)` | Testa, se pedido, e salva; a chave secreta vai para o keychain |
| `remotes_test` | `testRemote(name)` | Testa o acesso ao bucket |
| `remotes_remove` | `removeRemote(name)` | Remove o cadastro e a chave secreta; recusa se um agendamento usar |
| `remotes_upload` | `uploadBackup(remote, backup)` | Envia um backup do histórico e confere a integridade |
| `settings_get` | `getSettings()` | Executor (`native` ou `docker`) e pasta padrão de backups; sem nada salvo, `native` e `backups/` na pasta de dados |
| `settings_set` | `saveSettings()` | Grava as duas configurações na tabela `settings` do histórico (migration `0008_settings.sql`); a pasta precisa ser um caminho absoluto |
| `connections_add` | `addConnection()` | Valida a conexão no Rust, guarda a senha no keychain, testa quando `test` é `true` e só então grava o perfil (servidor em `profiles`, SQLite em `file_profiles`) |
| `connections_test` | `testConnection()` | Testa um perfil salvo: autenticação, consulta, versão do servidor (MySQL × MariaDB conferido) e a ferramenta pelo executor das Configurações; marca o perfil como validado |
| `connections_remove` | `removeConnection()` | Remove o perfil e, se a senha estava no keychain, apaga a senha |
| `engines_capabilities` | `listCapabilities()` | A matriz de `DatabaseEngine::capabilities` (operação e suporte) |
| `artifacts_list` | `listArtifacts()` | Backups de uma conexão salva (mesmo SGBD, banco, host e porta), com status e as marcas de comprimido e criptografado lidas do manifesto |
| `backup_start` | `startBackup()` | Backup full a partir da conexão salva, com a senha do keychain, o executor e a pasta das Configurações (`<pasta>/<conexão>/`), zstd e destinatários age opcionais; o ID do job, o estado na fila, a etapa e os bytes gravados chegam por um `Channel` (`{ kind: 'job' \| 'stage' \| 'bytes' }`) |
| `backup_cancel` | `cancelBackup(job)` | Cancela o job informado, na fila ou em andamento; a saída parcial é apagada e nada é publicado |
| `backup_verify` | `verifyBackup()` | Checksum, estrutura e manifesto, como o `dbu verify`; backup criptografado exige o caminho da chave privada |
| `restore_check` | `checkRestore()` | Confere o backup antes do wizard avançar, sem mudar nada: arquivo, checksum, estrutura, SGBD da conexão e chave privada |
| `restore_start` | `startRestore()` | Restaura um backup do histórico na conexão de origem. O destino é `{ kind: 'separate', target }` (banco ou arquivo novo) ou `{ kind: 'overwrite', confirmation }`; o job e a etapa chegam por um `Channel` (`{ kind: 'job' \| 'stage' }`) |
| `restore_cancel` | `cancelRestore(job)` | Cancela o job informado, na fila ou em andamento, pelo mesmo caminho da CLI |
| `keys_generate` | `generateKey()` | Gera uma chave age no caminho escolhido (0600, sem sobrescrever) e devolve só a pública |
| `keys_public` | `publicKeys()` | Chave pública de um arquivo de chave privada |
| `plugin:dialog\|save` | `chooseSaveFile()` | Diálogo nativo de salvar arquivo (onde gravar a chave privada) |
| `plugin:dialog\|open` | `chooseFile()` | Diálogo nativo de abrir arquivo, chamado direto pelo `invoke`, sem o pacote JS do plugin; devolve o caminho ou `null` |

- A conversão do histórico para o formato da interface fica em `crates/operations/src/desktop/mod.rs`, e as
  conexões em `crates/operations/src/desktop/connections.rs`. O teste de conexão é o mesmo módulo
  `crates/operations/src/connection.rs` que reaproveita a conexão e a detecção de ferramenta do backup. Os
  comandos em `src-tauri/src/commands.rs` só abrem o histórico numa thread de bloqueio
  (`spawn_blocking`) e chamam essas funções.
- O SGBD sai como `postgresql` (nome usado pela interface), e não `postgres`. Backup com checksum
  aparece como `verified`, sem checksum como `completed`, restauração concluída como `completed` e
  operação cancelada como `cancelled`, com o código de erro `cancelled`.
- Erros chegam como `{ code, params }`, sem mensagem técnica nem caminho: falha ao abrir ou ler o
  histórico vira `internal`, e dado inválido vira `invalid_input` com o campo em `params.field`.
- **Contrato:** os arquivos em `src/app/core/tauri/contract/` são lidos pelos dois lados. Os testes de
  `desktop/` conferem que o Rust gera exatamente esse JSON e que todo `ErrorCode` está em
  `error-codes.json`; o `tauri-backend.spec.ts` confere que o Angular aceita os mesmos arquivos e que
  `ERROR_CODES` é igual à lista.
- O `TauriBackend` (`src/app/core/tauri/`) valida cada resposta antes de entregá-la à tela; resposta
  fora do formato vira `AppError('internal')`.
- **Backend simulado fora da produção:** `provideBackend()` usa o `TauriBackend` dentro do Tauri e o
  `MockBackend` no navegador (`ng serve` e testes). O build de produção troca esse arquivo por
  `backend.providers.production.ts` (`fileReplacements` no `angular.json`), que só conhece o
  `TauriBackend`, e a CI falha se um dado do mock aparecer em `apps/desktop/dist`.

## Conexões (DB-48)

| Tela | Rota | O que mostra |
| --- | --- | --- |
| C1 Conexões | `/connections` | Cada conexão com SGBD, endereço ou arquivo, usuário, banco de autenticação (MongoDB), TLS e status: "Validada" depois de um teste que passou, "Não testada" ou "Arquivo local" (SQLite). Remover pede confirmação |
| C2 Nova conexão | `/connections/new` | Campos por SGBD; porta padrão muda com o tipo; senha só no formulário, enviada uma vez ao Rust; SQLite escolhe o arquivo pelo diálogo nativo. "Testar e salvar" mostra o erro (C4) sem perder o que foi digitado |
| C3 / C4 Teste | `/connections/:name/test` | Verificações e capacidades do SGBD, ou o erro por `code` com o endereço e o usuário, nunca a senha |

- Conexões SQLite salvas pelo desktop ficam em `file_profiles` e ainda não aparecem no
  `dbu connection list`, que lista só perfis de servidor.
- Sem keychain disponível, salvar uma conexão de servidor falha com `keychain_unavailable`. O desktop
  ainda não oferece arquivo de senha.
- "Ver backups" leva para `/backups?connection=<nome>`, que a DB-49 implementa.

## Backups (DB-49)

| Tela | Rota | O que mostra |
| --- | --- | --- |
| B1 Backups | `/backups?connection=<nome>` | Conexão, armazenamento, capacidades e a tabela de backups (proteção, status, verificar e restaurar) |
| B2, B3 e B5 Novo backup | `/backups/new?connection=<nome>` | Resumo e opções (zstd desabilitado no PostgreSQL com o motivo; age por lista de chaves ou arquivo), depois as etapas com bytes gravados e "Cancelar com segurança", ou a falha por `code` com a etapa em que parou |
| B4 Backup | `/backups/:id?connection=<nome>` | Dados do backup e a verificação; backup que falhou mostra o código e não oferece restauração |
| K1 Chaves age | diálogo aberto pela B2 | Gera um par ou consulta a chave pública de um arquivo; a chave privada só aparece pelo caminho |

- Backups e restaurações passam pela fila de jobs (DB-29, ver [arquitetura](arquitetura.md#fila-de-jobs)):
  até dois ao mesmo tempo e um por banco. Enquanto espera, a tela mostra "Na fila" e aceita o cancelamento.
- Sair da tela não cancela o job. Ele segue até o fim e aparece no Histórico.
- A abertura de backups comprimidos ou criptografados (`crates/operations/src/sealing.rs`) e a
  conferência de estrutura do verify (`crates/operations/src/verification.rs`) saíram da CLI para a
  crate compartilhada; a CLI usa os mesmos módulos, com os mesmos códigos de saída.
- O backup roda numa thread de bloqueio com o runtime do Tauri, porque o histórico (rusqlite) não pode
  ser compartilhado entre threads enquanto o backup espera o dump.

## Restauração (DB-50)

Uma tela só, `/restores?connection=<nome>&backup=<id>`, com quatro etapas:

| Etapa | O que mostra |
| --- | --- |
| R1 Backup | Só backups com checksum conferido. Backup criptografado pede o arquivo da chave privada, conferida logo depois da escolha. Se o backup pedido na URL não puder ser restaurado, a tela avisa e não escolhe outro no lugar |
| R2 Destino | "Banco separado" (ou "Arquivo novo" no SQLite), com nome editável, ou "Sobrescrever a origem", habilitado conforme `engines_capabilities`. Banco separado vai direto para a R4 |
| R3 Confirmação | Pede o nome exato do banco, ou do arquivo no SQLite, e diz com que nome a versão atual fica guardada |
| R4 Restauração | Etapa em andamento e cancelamento; no fim, objetos, duração, destino, ferramenta e a versão anterior, ou a falha por `code` |

- A regra fica em `crates/operations/src/desktop/restores.rs`, que chama o mesmo `prepare`/`run` de cada
  SGBD usado pela CLI, com o mesmo registro no histórico. O Rust confere de novo o suporte à
  sobrescrita e a confirmação.
- Destino que já existe volta como `invalid_input` com `field = "target"` e `reason = "exists"`, e a
  tela retorna à R2. `DEFINER` recusado pelo MySQL ou MariaDB usa `reason = "definer"`.
- O restore não informa bytes nem porcentagem, porque as ferramentas não informam um total.
- No MySQL, MariaDB e MongoDB, a sobrescrita salva o banco atual em um backup na pasta da conexão, testa e
  recria o banco (ver [`uso.md`](uso.md#sobrescrever-no-mysql-mariadb-e-mongodb)).
- No PostgreSQL, a sobrescrita mantém o banco atual como `<banco>__previous_<data>`. O texto da R3 diz
  isso, diferente do design, que afirma que o conteúdo não poderá ser recuperado.

## Comandos

A partir da raiz do repositório:

```bash
pnpm install --frozen-lockfile
pnpm --dir apps/desktop run start         # servidor de desenvolvimento em http://localhost:4200
pnpm --dir apps/desktop tauri dev            # app Tauri com o servidor de desenvolvimento
pnpm --dir apps/desktop run lint          # ESLint (angular-eslint), inclusive acessibilidade dos templates
pnpm --dir apps/desktop run test:ci       # Vitest + TestBed, uma execução
pnpm --dir apps/desktop run build         # build de produção em apps/desktop/dist
pnpm --dir apps/desktop run format:check  # Prettier
```

A CI (`Angular / Lint, Test & Build`) roda lint, testes e build com PNPM 10 e Node 24. Use PNPM 10
localmente (`npx pnpm@10`) para o lockfile continuar no formato que a CI lê. Se o `node_modules`
tiver sido instalado por outra versão do PNPM, rode `npx pnpm@10 install --frozen-lockfile` antes.
Os scripts de build de `esbuild`, `lmdb`, `msgpackr-extract` e `@parcel/watcher` ficam desligados
(`ignoredBuiltDependencies`); o build usa os binários pré-compilados de cada plataforma.
