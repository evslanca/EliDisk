# Telegram real (MTProto/Grammers) no EliDisk — implementado

> Status: **adapter real implementado** (`src/services/telegram_grammers.rs`,
> crate `grammers` 0.12). O login por código, a senha 2FA (SRP interno da lib)
> e o QR Code (`auth.exportLoginToken`/`importLoginToken`) já passam pelo
> MTProto real quando a conta ativa tem `api_id`/`api_hash` configurados.
> Sem credenciais, o app usa o mock de demonstração (`TelegramMock`) — a UI
> não muda. Envio e download de mídia pelo MTProto já funcionam em partes de
> 512 KB, com progresso, cancelamento, retomada e respeito a FloodWait
> (`src/services/transferencia.rs`). Pastas = canais e sincronização de
> diálogos seguem na fila.

## Como ativar (usuário)

1. Acesse https://my.telegram.org/apps e crie um app → `api_id` + `api_hash`
   (são do **usuário**, nunca vão para o repositório).
2. No EliDisk → **Ferramentas → Contas → API** (na conta ativa): informe
   `api_id` e `api_hash`. Eles ficam salvos só neste computador, cifrados com
   DPAPI (`config.json` guarda apenas as versões `*Enc`).
3. Faça login pela aba **Telefone** (o código chega no Telegram Desktop/noutro
   aparelho já conectado) ou pelo **QR Code** lido por um celular já conectado.

## Como funciona a implementação

| Fluxo | No Grammers 0.12 |
|---|---|
| `iniciar_codigo` | `client.request_login_code(telefone, api_hash)` (token opaco guardado no adapter) |
| `confirmar_codigo` | `client.sign_in(&token, código)` → `PasswordRequired` vira estado `AguardandoSenha` |
| `confirmar_senha` | `client.check_password(password_token, senha)` (SRP interno da lib) |
| `iniciar_qr` | RPC cru `auth.exportLoginToken` → URL `tg://login?token=…` desenhada como QR |
| `confirmar_qr` (polling do tick) | RPC cru `auth.importLoginToken` a cada ~2,5s |
| `restaurar_sessao` | `client.is_authorized()` sobre a sessão persistida |
| `sair` | `client.sign_out()` + `disconnect()` e remoção do arquivo de sessão |
| envio em chunks | `upload.saveBigFilePart`/`saveFilePart` (512 KB) + `InputFile`/`InputFileBig` → `messages.sendMedia`, com diário de partes para retomar |
| download em chunks | `client.iter_download`/`getFile` (512 KB) com `.part` no destino e `skip_chunks` para retomar |

- **Runtime**: tokio multi-thread (2 workers) dedicado do adapter; login continua
  síncrono via `block_on`, mas cada transferência roda em thread própria e não
  trava o laço de eventos da UI.
- **Sessão persistente própria** (`sessions/<conta>.session`, JSON): home DC +
  chaves de autenticação por DC, implementada sobre a trait `Session` do
  grammers-session **sem** o storage sqlite/libsql (evita compilar C de terceiros).
  As chaves MTProto são credenciais — o arquivo fica só na pasta de dados local.
- **Multi-conta real** (item 4): cada conta com credenciais tem seu próprio
  `TelegramGrammers` instanciado em `sessions/<conta_id>.session`. O backend
  mantém um `HashMap<conta_id, Box<dyn TelegramService>>` — a conta ativa é
  `config.conta_ativa`. Trocar de conta (`conta_selecionar`) mantém a conta
  anterior conectada (a sessão dela continua válida) e restaura a nova sem
  reiniciar o app. O logout real só acontece em **Sair da conta**.
  Contas sem credenciais usam `TelegramMock`.
- **Cópia entre contas** (item 2 da sequência): `contaTransferir` baixa o
  arquivo da conta de origem para um temporário e reenvia pelas Mensagens
  salvas da conta de destino, com progresso em duas fases e cancelamento. Se a
  conta ainda não estiver conectada, o backend tenta restaurar a sessão salva
  automaticamente (`garantir_conta_conectada`).
- **Seleção do adapter**: conta ativa com `api_id` válido + `api_hash` →
  `TelegramGrammers`; caso contrário, `TelegramMock`. Trocar de conta ou salvar
  credenciais na conta ativa troca o adapter na hora (`atualizar_servico_conta`).
- **Erros RPC** traduzidos para PT-BR (código inválido/expirado, FloodWait com
  segundos, banido, api_id/hash inválidos etc.) na tela e no registro.

## Dependências

```toml
grammers-client = "0.12"
grammers-session = { version = "0.12", default-features = false } # sem libsql
grammers-tl-types = "0.12"
tokio = { version = "1", features = ["full"] }
```

## Checklist de validação (com credenciais reais do usuário)

- [ ] Login por código com conta real de teste
- [ ] Login por QR Code com celular conectado
- [ ] Conta com 2FA: código → senha (dica da senha preservada p/ retry)
- [ ] Reiniciar o app e reconectar sozinho (sessão persistida)
- [ ] Sair limpa a sessão local e encerra o cliente
- [ ] Enviar arquivo grande (upload em chunks com diário de retomada)
- [ ] Baixar arquivo grande (download em chunks com `.part` e retomada)
- [ ] Cancelar no meio e retomar de onde parou
- [ ] Adicionar 2ª conta com credenciais diferentes
- [ ] Trocar conta ativa na UI (Ferramentas → Contas) sem reiniciar
- [ ] Verificar que a sessão da conta anterior persiste ao voltar
- [ ] Enviar/baixar arquivos em cada conta independentemente
- [ ] Copiar um arquivo entre duas contas (origem → destino) e verificar o
      progresso em duas fases, cancelamento e retomada
- [ ] (Próximo item) Pastas = canais privados reais e sync de conversas
