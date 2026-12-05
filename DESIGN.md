# EliDisk — Design

Identidade visual e sistema de interface do EliDisk. A fonte de verdade executável é
`src/ui/design-system.css` (tokens + componentes), complementada por `src/ui/style.css`
(layout das telas) e detalhada em `docs/DESIGN_SYSTEM.md`. Este documento é o resumo
normativo — em caso de divergência, vale o CSS.

## Mundo visual

App desktop escuro, profissional, com acento neon ciano contido: fundos escuros em
camadas, bordas finas, sombras neutras de elevação (offset + blur, sem halo colorido
zero-offset) e cor reservada para ação, foco, seleção e estados. Modo *Operate*:
precisão e escaneabilidade acima de expressão.

## Tokens

| Token | Valor | Uso |
|---|---|---|
| `--fundo` | `#070b12` | fundo da janela |
| `--painel` / `--painel2` | `#0d1420` / `#111b2b` | cartões, trilhas, itens |
| `--borda` | `#1c2a40` | bordas e divisores |
| `--texto` / `--suave` | `#e6f1ff` / `#8ea3bf` | texto principal / secundário |
| `--ciano` (`--ds-acento`) | `#22e1ff` | ação, foco, links, seleção |
| `--verde` (`--ds-ok`) | `#3dff9a` | sucesso, destino válido |
| `--amarelo` (`--ds-aviso`) | `#ffd34d` | atenção importante |
| `--rosa` (`--ds-erro`) | `#ff4d7d` | erro, destrutivo, destino inválido |

- **Espaçamento:** escala `--ds-espaco-1..5` (4/8/12/16/24px).
- **Raios:** `--ds-raio-sm/md/lg/xl` (8/10/14/18px). Cartões 12–16px; pills só para controles pequenos/chips.
- **Sombras:** uma elevação declarada por elemento — sombra neutra com offset/desfoque **ou** borda, nunca as duas disputando. Modal: `0 24px 70px #000000b3`.
- **Camadas (z):** topo 60 · notificações 80 · popover de ajuda 90 · modal 200. O modal fica sempre acima do popover.
- **Foco:** anel único `0 0 0 3px #22e1ff33` em todo controle interativo.

## Tipografia

- Fonte: `"Segoe UI", system-ui, sans-serif` (consolas apenas para log/código).
- `h1` clamp(22px, 2.6vw, 30px); `h2` 16px em ciano; corpo 14px/1.45.
- **Títulos nunca quebram em 2 linhas**: `h1`/`h2` com `white-space: nowrap`, `overflow: hidden`, `text-overflow: ellipsis`.
- Números tabulares em estatísticas e metadados (`font-variant-numeric: tabular-nums`).

## Componentes (design system)

- **Botões** `.prim` / `.sec` / `.perigo` com estados hover, foco visível, `:disabled`, `.carregando` (spinner durante chamada ao backend) e `.feito` (flash de sucesso).
- **Janela modal** (`.janelaFundo`/`.janela`) — único mecanismo de diálogo, sempre via helpers `confirmar()`, `pedirTexto()`, `janelaInfo()` e `janelaConflito()` em `app.js`. **Proibido** `prompt()`/`confirm()`/`alert()` nativos. Destrutivo permanente exige `exigirTexto` (digitar a palavra).
- **Toast tipado** `.toast.ok|.erro|.aviso|.info` com ícone circular; todo toast vira notificação.
- **Sininho** (`.sino` + `.sinoBadge` pulsante) e **drawer de notificações** com filtros Todas/Erros/Avisos; itens navegam para a área do aviso.
- **Alertas importantes** no topo (`.alertaTopo`) para condições persistentes com ação (sem rede, WinFsp, rclone) — dispensável, sem duplicar o banner da própria tela.
- **Ajuda contextual**: botão `?` (`.ajudaBtn`) em todos os pontos que precisam de explicação. **Hover** abre popover do DS (`.ajudaPop`, título em 1 linha); **clique** abre o modal completo. Textos longos nunca ficam soltos na tela.
- **Explorador**: seleção múltipla (checkbox, linha `.sel`), barra de lote (`.bulkBar`), arrastar-e-soltar com `.dropOk`/`.dropNo`, soltar arquivos do Windows, modos Lista/Grade, atalhos Ctrl+C/V/Delete.
- **Superfícies do navegador no tema**: `::selection`, caret colorida, scrollbars finas escuras.

## Regras de interação (travas)

1. Nada é apagado direto: excluir = lixeira, com confirmação mostrando nome/caminho/tamanho.
2. Permanente exige digitação (`EXCLUIR`) e botão destrutivo.
3. Nada sobrescreve em silêncio: colisão abre Substituir / Manter os dois / Cancelar antes de tocar nos dados (backend devolve `CONFLITO:`).
4. Validação ao vivo nos formulários de nome/caminho (vazio, barras, nome existente) trava o botão confirmar.
5. Toda operação termina em feedback visível (toast/sininho) — nunca falha muda.
6. Ícones são SVG de traço consistente; nada de emoji/glifo Unicode como ícone de sistema. Texto informativo mora no “?”.
