# Ligar o Telegram real (MTProto/Grammers) no EliDisk

> Status nesta entrega: login **mock/local** implementado (tela, fluxo
> código→2FA→QR, conversas demonstrativas). Esta nota é o roteiro fechado
> para trocar o mock pelo cliente real sem mexer na UI nem nos outros serviços —
> a fronteira já é a trait `TelegramService` em `src/services/telegram.rs`.

## 1) Credenciais do usuário (nunca embutir no código)

1. Acesse https://my.telegram.org/apps e crie um app → `api_id` + `api_hash`
   (são do **usuário**, não vão para o repositório).
2. No EliDisk → Configurações → Telegram, preencher `api_id`, `api_hash`, `telefone`.
   Eles são salvos só na pasta de dados local (`%LOCALAPPDATA%\EliDisk\config.json`).

## 2) Dependência

```toml
[dependencies]
grammers = "0.10"   # cliente MTProto em Rust (async/tokio)
```

## 3) Adapter (novo arquivo `src/services/telegram_real.rs`)

Implementar `TelegramService` com `grammers_client::Client`:

| Método da trait | No Grammers |
|---|---|
| `iniciar_codigo(telefone)` | `client.request_login_code(telefone)` |
| `confirmar_codigo(codigo)` | `client.sign_in(code)` → se pedir 2FA, estado `AguardandoSenha` |
| `confirmar_senha(senha)` | `client.check_password(senha)` |
| `iniciar_qr()` | `client.qrlogin()` (token/URL p/ desenhar o QR com uma crate de QR) |
| `conversas()` | `client.iter_dialogs()` (Mensagens salvas primeiro) |
| enviar arquivo | `client.send_message(chat, arquivo)` com `InputMedia`/documento |
| baixar arquivo | mensagem de mídia → `download_media` para `storage/<id>.bin` |

- Sessão persistente: `SqliteSession` do grammers em `%LOCALAPPDATA%\EliDisk\session.session`.
- Runtime: tokio multi-thread iniciado no adapter (a UI continua síncrona,
  chamando o adapter via comandos/canal — padrão já usado pelo mock).

## 4) Trocar a implementação

Em `src/ui/mod.rs`, trocar `TelegramMock` por `TelegramGrammers`
(campos `config.api_id/api_hash`), escolhendo pela configuração
(ex.: se `api_id` vazio → mock; preenchido → real). Todos os fluxos de
UI (login, montar, sync, explorador) permanecem iguais.

## 5) Checklist de validação

- [ ] Login por código e por QR com conta real de teste
- [ ] Conta com 2FA: código → senha
- [ ] Enviar foto/documento grande (limites do Telegram p/ mídia)
- [ ] Montar letra e abrir arquivo grande pelo Explorador (rclone cache)
- [ ] Desmontar/sair limpa sessão e processo do rclone
