# EliDisk — Produto

## O que é

O **EliDisk** é um aplicativo desktop para Windows (Rust, winit + wry/WebView2) que usa o **Telegram como uma unidade de disco**: os arquivos ficam guardados num canal privado da própria conta do usuário e aparecem no Windows como uma letra de unidade (ex.: `X:`), via servidor WebDAV local + rclone/WinFsp (modo completo) ou WebDAV nativo do Windows (limitado a 50 MB/arquivo).

A interface é a experiência familiar do fluxo original de apps desse tipo (login → canal privado criado → unidade montada), reconstruída em Rust com recursos extras profissionais.

## Quem usa

Usuário de Windows que já tem conta no Telegram e quer tratar o Telegram como um HD/filmoteca: guardar, organizar e abrir arquivos grandes sem ocupar disco local.

**Modo de interface:** *Operate* — app UI orientada a tarefa (escanear, organizar, montar, sincronizar), não página de marketing.

## Jornada principal

1. **Entrar** — por código de telefone (funciona sem câmera: o código chega em cliente já conectado, inklusive o Telegram Desktop deste PC) ou por QR Code lido por um celular já conectado; senha de duas etapas quando a conta tem. Depois do primeiro login, a sessão fica salva (cifrada com DPAPI) e os acessos seguintes são automáticos.
2. **Unidade montada** — letra escolhida, montagem automática após login (com auto-instalação do WinFsp na primeira vez), bandeja do sistema para montar/desmontar/reabrir/sair.
3. **Arquivos** — explorador interno (pastas = canais privados, categorias, tags, favoritos, lixeira, busca inteligente, arrastar-e-soltar, seleção múltipla) espelhado na letra montada.
4. **Sincronizar** — conversas marcadas viram `EliDisk\Telegram\<conversa>\<tipo>`; pastas locais configuradas fazem backup/sync (busca a cada 60s, sync automática a cada 15 min).

## Capacidades além do fluxo principal

- **Multi-conta** de Telegram (sessões separadas, troca com um clique).
- **Clonagem** de conversas, grupos, canais e da conta inteira (com jobs acompanháveis e canceláveis).
- **Bots** da Bot API: CRUD completo, teste de token (getMe), envio de teste e registro de comandos (setMyCommands).
- **Google Drive → Telegram** via rclone (navegar e copiar pastas/arquivos para o índice).
- **Servidor MCP** (stdio, `--mcp`) com ferramentas para arquivos, contas, bots, clonagem, Drive, montagem, logs e diagnóstico.
- **Diagnóstico do ambiente** (WinFsp, rclone, WebView2, rede, pasta de dados) e registro inteligente com filtros, exportação e rotação.

## Limitações conhecidas (verdade atual)

- **Modo demonstração por padrão**: sem `api_id`/`api_hash` do usuário (my.telegram.org), o login MTProto roda em modo local simulado (código `12345`, `00000` simula 2FA, QR conecta sozinho). O adapter real (Grammers) usa a mesma trait — ver `docs/TELEGRAM-REAL.md`.
- **WinFsp é necessário** para arquivos > 50 MB; sem ele, a unidade usa o WebDAV nativo limitado.
- **rclone** é necessário para o modo completo e para o Google Drive (o pacote inclui `rclone.exe`/`winfsp.msi` em `resources\vendor`).
- Dados locais em `%LOCALAPPDATA%\EliDisk` (ou `EliDisk-dados` ao lado do exe no modo portátil/fallback gravável). Segredos cifrados com DPAPI; nenhum token/credencial vai para o repositório.
- Token de bot (Bot API) **não** substitui login de conta pessoal.

## Princípios de produto

- **Nada destrutivo sem decisão explícita**: excluir vai para a lixeira com confirmação; apagar permanente exige digitar `EXCLUIR`; nada sobrescreve arquivo/pasta sem a janela Substituir/Manter os dois/Cancelar.
- **Feedback sempre**: toda operação confirma resultado (toast tipado, spinner no botão, flash de sucesso) e avisos importantes vão para o sininho.
- **Texto sob demanda**: explicações moram no “?” (popover no hover, modal no clique); a tela mostra só o essencial.
- **Mesma unidade em qualquer PC** com a mesma conta: o índice é salvo no canal privado e reconciliado entre computadores.
