# EliDisk

Use o **Telegram como uma unidade de disco no Windows** — aplicativo desktop em
**Rust**, com UX/UI profissional, todas as funções do fluxo original e recursos
extras.

## O que faz (paridade com o original)

- Login no Telegram por **código**, **senha 2FA** e **QR Code**
- Arquivos/pastas guardados nas conversas (Mensagens salvas por padrão)
- Servidor **WebDAV local** (127.0.0.1, token Bearer) expondo o disco
- Montagem de letra via **rclone + WinFsp** (completa) ou `net use` (fallback)
- Backup/sync de pastas, busca de mudanças, reativar/pausar pasta
- Miniaturas/prévias, conversas, opções, sair, lixeira
- **Bandeja do sistema** com menu (abrir, montar/desmontar, abrir unidade, sair)
- **Fechar minimiza para a bandeja**; `--oculto` inicia direto na bandeja
- **Modo portátil** (`portable.txt` ou `PORTABLE_EXECUTABLE_DIR`)
- **Segredos cifrados** com DPAPI do Windows (`apiHashEnc`, `tokenEnc`)
- **Registro rotativo** em 1 MB, timers de busca (60s), sync (15min + 20s
  inicial) e verificação de pastas (2min + 10s inicial)
- Aviso ao sair com transferências em andamento; auto-instalação do WinFsp na
  primeira montagem

## Recursos extras do EliDisk

- Painel com estatísticas, barra de uso, recentes e conversas
- Explorador em **lista ou grade**, busca global, favoritos, tags de tipo
- Lixeira com restaurar/excluir definitivo, exportar arquivo
- Sincronização **automática** configurável (minutos), backup completo
- **Transferência entre drives** (remotes do rclone: Google Drive, OneDrive,
  Dropbox, S3…) com cópia server-side quando possível, opção de mover e
  troca rápida de origem/destino
- **Cópia entre contas do Telegram**: baixa da conta de origem e reenvia para
  as Mensagens salvas da conta de destino, com progresso em duas fases e
  cancelamento — útil para migrar ou duplicar arquivos entre contas
- Temas claro/escuro, log de atividades exportável, toasts de confirmação
- Pastas dedicadas por responsabilidade (ver `docs/ARQUITETURA.md`)

## Estrutura

```
EliDisk/
├─ Cargo.toml
├─ README.md
├─ docs/            ARQUITETURA.md · TELEGRAM-REAL.md
├─ resources/vendor/  (rclone.exe + winfsp.msi colocados pelo script de empacotamento)
└─ src/
   ├─ main.rs
   ├─ domain/       modelos, configuração, utilidades de caminho/tamanho
   ├─ infra/        índice persistente (JSON) + storage de blobs
   ├─ services/     telegram (trait+mock), webdav, mount (rclone/WinFsp), sync
   └─ ui/           login, dashboard, explorador, sync, configurações, logs, widgets
```

## Como rodar (dev)

```bat
cargo run
```

1. Na tela de login, use **Entrar em modo demonstração** (ou telefone
   `+5511999999999` + código `12345`; código `00000` simula a senha 2FA;
   QR é demonstrativo).
2. Em **Arquivos**, envie arquivos ou crie pastas.
3. Em **Sincronização**, adicione pastas locais para backup/sync.
4. No topo, **Montar X:** — requer WinFsp instalado e `rclone.exe`
   (o app detecta `resources\vendor\rclone.exe` ao lado do executável ou em
   `dist\resources\vendor\rclone.exe` durante o desenvolvimento).
5. Feche a janela: o EliDisk continua na bandeja; use o menu do ícone para
   reabrir, montar/desmontar ou sair.

Os dados ficam em `%LOCALAPPDATA%\EliDisk` (`config.json`, `index.json`, `storage/`).

## Como gerar o executável

```bat
cargo build --release
:: exe em target\release\elidisk.exe
:: copie para uma pasta com resources\vendor\rclone.exe (+ winfsp.msi) para distribuição
```

## Telegram real (MTProto)

A fronteira completa está em `src/services/telegram.rs` (trait
`TelegramService`) com implementação mock local. O passo a passo para ligar
a crate `grammers` com seu `api_id`/`api_hash` está em
`docs/TELEGRAM-REAL.md`. Nenhuma credencial vem embutida no código.

## Testes

```bat
cargo test
```

## Licença / uso

Projeto de estudo/interoperabilidade sobre software que você possui.
Use sua própria conta/disposição do Telegram com responsabilidade.
