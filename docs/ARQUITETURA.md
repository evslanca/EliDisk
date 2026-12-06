# Arquitetura do EliDisk

```text
┌────────────────── Desktop: winit + wry / WebView2 ───────────────────┐
│ HTML · CSS · JS (src/ui)                                              │
│ Eli shell · explorador · player · ferramentas                        │
└──────────────────────────────┬───────────────────────────────────────┘
                               │ IPC JSON
┌──────────────────────────────▼───────────────────────────────────────┐
│ app.rs — comandos, estado, ações e coordenação                       │
└──────────────┬────────────────────────┬─────────────────────────────┘
               │                        │
┌──────────────▼─────────────┐  ┌───────▼─────────────────────────────┐
│ services                    │  │ infra/store — IndexStore           │
│ Telegram · WebDAV · rclone  │  │ index.json + storage/<id>.bin       │
│ sync · bots · montagem      │  │ lixeira e caminhos virtuais         │
└─────────────────────────────┘  └─────────────────────────────────────┘
```

## Camadas

- **domain/** — tipos (`Arquivo`, `Pasta`, `Config`) e utilidades de caminho,
  data e tamanho. Não conhece a interface nem a rede.
- **infra/** — índice JSON, blobs em `storage/`, hash FNV-1a e lixeira.
- **services/** — Telegram, montagem, sincronização, rclone, WebDAV, bots,
  clonagem, diagnóstico e transferência.
- **app.rs** — recebe comandos IPC, mantém o estado da sessão e liga serviços
  ao índice.
- **ui/** — HTML, design system, CSS, JavaScript, player e ponte IPC. `mod.rs`
  embute os ativos no executável para não depender de arquivos externos.

## Fluxo de montagem

1. Login → adapter Telegram real ou mock.
2. Importação/sincronização → `IndexStore` e blobs locais.
3. Montagem → servidor WebDAV em `127.0.0.1` e `rclone mount`, com WinFsp;
   o modo nativo do Windows permanece como fallback.
4. O Explorador do Windows lê e grava pela unidade montada.

## Recursos e limites

- O WebDAV usa 8 workers fixos e uma fila limitada a 64 conexões. Conexões
  acima da capacidade recebem `503`; cabeçalhos e corpos de metadados também
  têm limites explícitos.
- O token do WebDAV é aleatório e fica cifrado com DPAPI no `config.json`; o
  estado enviado à interface expõe apenas a porta local.
- O player recebe uma URL de leitura limitada a um arquivo, renovada nas
  requisições de mídia, expirada após uma hora sem requisições e revogada ao
  fechar. O servidor atende `Range` em blocos, sem criar um `Blob` com o arquivo
  inteiro. Há no máximo 32 concessões; CORS é aplicado somente a essas URLs.
- `PUT` grava o corpo em um arquivo temporário em blocos de 64 KiB, sem
  reservar a memória do processo proporcional ao tamanho do upload. O limite
  por pedido é 128 GiB. O temporário é removido em sucesso, falha ou parada.
- As prévias rápidas leem apenas extensões de imagem conhecidas ou formatos de
  texto permitidos, com limite de 16 MiB para imagem e 1 MiB para texto.
- O histórico de desfazer é em memória, limitado a 32 ações reversíveis. Ações
  com substituição de destino e exclusão permanente não entram no histórico.

## Interface e identidade

- `src/ui/design-system.css`: tokens e componentes globais.
- `src/ui/style.css`: shell do EliDisk, layout e componentes específicos.
- `src/ui/logo.svg`: marca vetorial Eli.
- `scripts/generate_icon.py`: rasteriza o ícone de bandeja/executável com
  Python padrão, sem bibliotecas externas.
- `DESIGN.md`, `design-tokens.json`, `design-preview.html` e
  `docs/ROLLOUT_DESIGN_SYSTEM_ELI.md`: contrato compartilhado e plano para os
  outros apps Eli.
