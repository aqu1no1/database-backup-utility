# Armazenamento S3

`dbu remote` envia backups já prontos para um bucket S3 compatível (AWS, Cloudflare R2, entre outros). É
sempre opcional: o backup continua sendo gerado e publicado primeiro no disco local.

## Configurar

```bash
install -m 600 /dev/null ~/.config/dbu/s3.pass     # e cole a chave secreta no arquivo
dbu remote add nuvem --bucket meus-backups --region us-east-1 --access-key AKIA... --secret-file ~/.config/dbu/s3.pass
dbu remote add r2 --bucket backups --region auto --endpoint https://<conta>.r2.cloudflarestorage.com --access-key ... --save-secret
dbu remote test nuvem
```

| Opção | Uso |
| --- | --- |
| `--bucket`, `--region` | Obrigatórios. O bucket precisa existir |
| `--prefix` | Pasta dentro do bucket (padrão `database-backup-utility`); nunca vazia |
| `--endpoint` | `https://host[:porta]` de um serviço compatível. `http` só em `localhost` |
| `--access-key` | Access key ID; fica no histórico local, como o usuário de uma conexão |
| `--secret-file` | Arquivo com a chave secreta (permissão `600` ou `400`); só o caminho é salvo |
| `--save-secret` | Pede a chave secreta, ou lê `DBU_S3_SECRET_ACCESS_KEY`, e guarda no keychain do sistema |

`add` testa o acesso antes de salvar; `--no-test` pula o teste. A credencial precisa de `s3:ListBucket` no
bucket e de `s3:GetObject`, `s3:PutObject`, `s3:DeleteObject` e `s3:AbortMultipartUpload` no prefixo. Sem
retenção, dá para tirar o `s3:DeleteObject`; nesse caso, um envio com tamanho divergente não é apagado.

## Enviar, listar e baixar

```bash
dbu remote upload nuvem app-20261201T053000Z.dump
dbu remote backups nuvem
dbu remote download nuvem app-20261201T053000Z.dump -o /srv/restaurar
dbu schedule add noite prod --at 02:30 --remote nuvem
```

- **Envio em partes:** o arquivo é lido aos poucos, em partes de 8 MiB (maiores quando o arquivo passa de
  70 GiB), com até quatro ao mesmo tempo. Falha ou cancelamento aborta o envio.
- **Integridade:** cada parte leva um SHA-256, que o serviço confere. O SHA-256 do arquivo inteiro é
  comparado com o manifesto antes de concluir o envio, e o tamanho do objeto é conferido depois.
- **Publicação:** o `.meta.json` sobe por último. Um objeto sem manifesto é um envio incompleto e não
  aparece na lista.
- **Download:** o SHA-256 é conferido antes de o arquivo aparecer com o nome final.
- **Sem sobrescrita:** um backup com o mesmo nome é recusado (código 2).
- Num agendamento com `--remote`, a credencial é lida antes do dump. Se o envio falhar, a execução é
  marcada como falha e o backup local continua salvo; envie depois com `remote upload`.

O conteúdo sobe como está no disco. Para o serviço não ter acesso aos dados, criptografe o backup com age
(ver [criptografia](criptografia.md)).

Uma queda de energia no meio do envio pode deixar partes ocupando espaço, invisíveis na listagem. Crie no
bucket uma regra de ciclo de vida para abortar envios incompletos.

## Retenção

Nada é apagado sozinho. `prune` só mostra o que sairia:

```bash
dbu remote prune nuvem --keep-last 7
dbu remote prune nuvem --keep-last 7 --older-than 30 --apply      # pede o nome; -y confirma
```

- Os `--keep-last` mais recentes de cada banco (SGBD, host, porta e nome) sempre ficam; o mínimo é 1.
- `--older-than` limita a remoção aos que passaram da idade, em dias.
- Só entram backups com manifesto válido e tamanho certo, direto no prefixo. Subpastas, outros prefixos e
  arquivos desconhecidos são ignorados e contados na saída.
- Os backups locais não são afetados.

## Erros

| Código de saída | Motivo |
| --- | --- |
| 2 | Configuração ou credencial ausente, ou nome repetido |
| 3 | Credencial recusada ou sem permissão |
| 5 | Serviço inacessível |
| 10 | Backup não encontrado, sem manifesto ou corrompido |
| 13 | Outra falha do armazenamento |

As mensagens não trazem a resposta original do serviço, que pode conter a access key.
