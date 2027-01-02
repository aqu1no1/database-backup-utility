# Uso do desktop

O app desktop faz pela interface o mesmo que a CLI `dbu`: salva conexões, faz backup, verifica,
restaura e mostra o histórico. Ele usa o mesmo motor Rust e o mesmo histórico da CLI.

## Instalar

### Linux

O pacote é para x86_64, em `.deb`, compilado e testado no Ubuntu 24.04. Ele deve
funcionar em distribuições baseadas em Debian com glibc 2.39 ou mais nova. A partir da versão seguinte à v0.5.0, há também
pacotes para [macOS e Windows](#macos-e-windows).

```bash
VERSION=v0.5.0
BASE="https://github.com/aqu1no1/database-backup-utility/releases/download/$VERSION"
curl -LO "$BASE/database-backup-desktop-linux-x86_64-$VERSION.deb"
curl -LO "$BASE/SHA256SUMS.txt"
sha256sum --ignore-missing -c SHA256SUMS.txt        # precisa mostrar OK
sudo apt install "./database-backup-desktop-linux-x86_64-$VERSION.deb"
```

O app aparece no menu como **Database Backup Utility**. No terminal, o comando é
`database-backup-desktop`. O pacote também instala a CLI, em `/usr/bin/dbu`. Antes de remover o pacote,
desative o timer em **Agendamentos**. Para remover: `sudo apt remove database-backup-utility`. A remoção não apaga
backups, conexões nem histórico.

### macOS e Windows

Os pacotes **não são assinados** por um desenvolvedor reconhecido, então o sistema avisa ao abrir. Confira
antes o checksum no `SHA256SUMS.txt`.

- **macOS** (Apple Silicon): abra o `.dmg` e arraste o app para Aplicativos. Na primeira vez, o macOS
  bloqueia; libere em **Ajustes do Sistema → Privacidade e Segurança → Abrir Mesmo Assim**.
- **Windows** (x86_64): execute o `-setup.exe`. No aviso do SmartScreen, use **Mais informações → Executar
  assim mesmo**. A instalação é só para o seu usuário.

O que a CI testa nesses sistemas: instalar, abrir o app e fazer backup, verificação e restore de SQLite pela
CLI. PostgreSQL, MySQL, MariaDB e MongoDB só são testados no Linux. Outras diferenças:

- a CLI vem em um pacote separado, e o timer dos agendamentos é configurado à mão
  ([Agendamento](agendamento.md));
- no macOS, um app aberto pelo Finder não vê programas instalados pelo Homebrew; se a ferramenta não for
  encontrada, use o Docker em Configurações;
- no Windows, as permissões dos arquivos de senha não são conferidas.

## Antes de começar

- **Ferramentas do banco:** PostgreSQL, MySQL, MariaDB e MongoDB precisam das ferramentas oficiais
  instaladas ou do Docker. Escolha qual usar em **Configurações → Executor das ferramentas**; o padrão é
  o nativo. O SQLite não precisa de nada. Versões em [Uso da CLI](uso.md#requisitos-por-sgbd).
- **Keychain:** a senha fica no keychain do sistema (Secret Service no Linux, como o GNOME Keyring ou o
  KWallet). Sem ele, o app não salva conexões de servidor. Nesse caso, use a CLI com `--password-file`.

## Fazer e restaurar um backup

Teste primeiro com um banco descartável.

1. **Conexões → Nova conexão:** escolha o SGBD, preencha os dados e use **Testar e salvar**. No SQLite,
   basta o nome e o arquivo.
2. **Ver backups → Novo backup:** escolha compressão zstd (exceto no PostgreSQL, que já comprime) e
   criptografia age, se quiser. O arquivo vai para `<pasta de backups>/<conexão>/`.
3. **Verificar:** confere checksum, estrutura e manifesto.
4. **Restaurar…:** o padrão é um **banco separado**, que precisa ainda não existir.

**Sobrescrever a origem** só existe no PostgreSQL e no SQLite, e pede o nome exato do banco ou do
arquivo. A versão atual é mantida: `<banco>__previous_<data>` no PostgreSQL e
`<arquivo>.previous-<data>` no SQLite. Apague essa cópia quando não precisar mais dela.

> **Chave age:** sem o arquivo da chave privada, um backup criptografado não pode ser recuperado. Guarde
> uma cópia fora da máquina. Ver [Compressão e criptografia](criptografia.md).

## Aparência e idioma

Em **Configurações** ficam o tema (escuro, padrão, ou claro), o idioma (`pt-BR` ou `en-US`, sem
reiniciar), o executor das ferramentas e a pasta padrão de backups.

## Agendamentos e S3

Em **Agendamentos**, crie, pause e remova backups recorrentes. Em **Configurações**, cadastre e teste
armazenamentos S3; a chave secreta fica no keychain. Um agendamento pode enviar cada backup ao S3, e o
detalhe de um backup tem o envio manual.

## Limites atuais

- Até duas operações ao mesmo tempo e uma por banco; as demais esperam na fila. Fechar o app interrompe o
  que estiver em andamento.
- Os agendamentos só rodam depois de ativar o timer do sistema em **Agendamentos**, o que exige Linux com
  systemd (ver [agendamento](agendamento.md)). O app usa o fuso do sistema; outro fuso ou janela, só pela CLI.
- Em **Backups → Backups no S3** dá para listar, baixar, restaurar e limpar os backups do bucket (ver
  [armazenamento S3](armazenamento-s3.md)). O download entra na lista de backups da conexão escolhida, com a
  data em que foi baixado. Envios e downloads podem ser cancelados, mas não mostram porcentagem.
- O restore mostra as etapas, mas não uma porcentagem.
- Sem atualização automática: instale o `.deb` da versão nova por cima.
