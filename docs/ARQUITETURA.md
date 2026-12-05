# Arquitetura do EliDisk

```
┌────────────────────────────── UI (egui/eframe) ──────────────────────────────┐
│ login · dashboard · explorador · sincronização · lixeira · config · logs    │
│ widgets (tema, cartões, selos, toasts)                                      │
└───────────────┬───────────────────────────────┬──────────────────────────────┘
                │ ações                          │ estado/arquivos
┌───────────────▼───────────────┐   ┌────────────▼─────────────────────────────┐
│ services                      │   │ infra/store (IndexStore)                 │
│ ├ telegram.rs  trait+mock     │   │ ├ index.json (metadados)                 │
│ ├ webdav.rs    servidor local │◄──┤ └ storage/<id>.bin (blobs)               │
│ ├ mount.rs     rclone/net use │   │                                          │
│ └ sync.rs      backup/mudanças│   └──────────────────────────────────────────┘
└───────────────┬───────────────┘
                │ spawn(processo externo)
        rclone mount :webdav: X:  ──►  WinFsp ──► Explorador do Windows
```

## Camadas

- **domain/** — tipos puros (`Arquivo`, `Pasta`, `PastaSync`, `Config`),
  utilidades de caminho virtual (`/Fotos/2026/a.jpg`), tamanho humano, datas.
  Não conhece UI nem rede.
- **infra/** — persistência: índice JSON + blobs em `storage/`, hash simples
  FNV-1a para detectar mudanças, lixeira (soft-delete) e estatísticas.
- **services/** — efeitos colaterais, cada um com responsabilidade única:
  - `telegram.rs`: fronteira MTProto (`TelegramService`) + `TelegramMock`.
  - `webdav.rs`: servidor HTTP próprio (std TcpListener + threads) com
    OPTIONS/PROPFIND/GET/HEAD/PUT/DELETE/MKCOL/MOVE e Bearer token.
  - `mount.rs`: detecção WinFsp/rclone, `rclone mount` ou `net use`,
    processo filho encerrado no desmontar e na saída do app.
  - `sync.rs`: listar locais, comparar com o índice (hash+tamanho),
    importar novos/alterados.
- **ui/** — uma tela por arquivo; `mod.rs` concentra estado (`EliApp`) e as
  ações (montar, sincronizar, sair), para a UI só desenhar e disparar.

## Fluxo principal

1. Login (código/2FA/QR) → `TelegramService::Conectado`
2. Usuário envia arquivos / sincroniza pastas → índice + storage preparados
3. **Montar** → sobe o WebDAV local (porta efêmera) → rclone monta
   `:webdav:` na letra com WinFsp (cache configurável), ou `net use`
4. Leitura/escrita pela letra batem no WebDAV, que lê/grava no índice+storage
   (no adapter real, o storage passa a ser mídia nas conversas do Telegram)

## Decisões

- **egui/eframe** (Rust puro, sem webview): build simples, UI responsiva.
- **Sem dependências nativas pesadas** (sem rusqlite/chrono): JSON + std.
- **Trait de Telegram**: o mock mantém o app inteiro usável/testável sem
  credenciais; o adapter Grammers pluga sem tocar UI/serviços (ver
  `TELEGRAM-REAL.md`).
