# EliDisk — Design System

Fonte da verdade visual e de interação da interface (`src/ui/design-system.css`).
Toda tela nova ou editada deve usar estes tokens e componentes — nada de
`prompt()`, `confirm()` ou `alert()` nativos do navegador.

## Tokens

Definidos em `:root` no CSS do design system (com alias para as variáveis
legadas de `style.css`):

| Token | Uso |
|---|---|
| `--ds-fundo`, `--ds-painel`, `--ds-painel2`, `--ds-borda` | superfícies e bordas |
| `--ds-texto`, `--ds-suave` | texto principal / secundário |
| `--ds-acento` (ciano) | ação primária, foco, seleção |
| `--ds-ok` (verde) | sucesso, destino válido no arrastar |
| `--ds-aviso` (amarelo) | atenção importante |
| `--ds-erro` (rosa) | erro, ação destrutiva, destino inválido |
| `--ds-espaco-1..5` | escala de espaçamento (4/8/12/16/24) |
| `--ds-raio-sm/md/lg/xl` | raios (8/10/14/18) |
| `--ds-z-modal`, `--ds-z-sino`, `--ds-z-topo` | camadas: modal 100, notificações 80, topo 60 |

Foco visível único: `box-shadow: var(--ds-foco)` em todo elemento interativo.

## Componentes

### Botões
Classes existentes mantidas: `.prim` (ação principal), `.sec` (neutro),
`.perigo` (destrutiva). Estados: `:disabled`, `.carregando` (spinner, aplicado
por `chamarBruto` durante a chamada ao backend) e `.feito` (flash de sucesso).

### Janela modal (`.janelaFundo` / `.janela`)
Único mecanismo de diálogo. Sempre via helpers em `app.js`:

- `confirmar({ titulo, texto, detalhe, confirmarTexto, perigo, exigirTexto })` → `Promise<boolean>`
  - Ações destrutivas/permanentes usam `perigo: true`.
  - Operações irreversíveis usam `exigirTexto` (digitar a palavra para habilitar o botão).
- `pedirTexto({ titulo, rotulo, valor, dica, validar, confirmarTexto, tipo })` → `Promise<string|null>`
  - `validar(v)` retorna `true` ou a mensagem de erro exibida na hora; o botão Salvar fica travado enquanto inválido.
- `janelaInfo(titulo, corpoHtml)` — avisos informativos.
- `janelaConflito(nomes, destino)` → `'renomear' | 'substituir' | 'cancelar'`
  - Usada sempre que a operação colidiria com um nome existente. **Nada sobrescreve sem esta janela.**

Teclas: `Esc`/clique fora cancela; `Enter` confirma quando válido.

### Toast (`.toast ok|erro|aviso|info`)
`toast(msg, tipo)` — tipo `'ok' | 'erro' | 'aviso' | 'info'` (legado `true` = erro).
Todo toast também vira notificação no sininho.

### Sininho e painel de notificações
- Botão `.sino` na barra lateral com `.sinoBadge` (não lidos = erros/avisos do
  servidor + eventos locais erro/aviso). Pulso interrompido ao zerar.
- Painel `.painelNotificacoes` (drawer à direita) com filtros
  Todas/Erros/Avisos; itens `.notifItem` por nível, marcados `nova` quando não
  lidos. Clicar num item navega para a tela da área (montagem→Unidade,
  sync→Sincronizar, bots/drive/clone/mcp→Ferramentas, resto→Registro).
- “Marcar tudo como lido” grava `elidisk.avisosVistos` (localStorage com
  fallback em memória para a origem `data:`).

### Alertas importantes (`.alertaTopo`)
Faixa no topo do conteúdo para condições persistentes que exigem ação:
sem rede, WinFsp ausente, rclone ausente. Dispensável com × (memória da sessão).

### Explorador de arquivos
- Seleção múltipla por checkbox (`.selBox`), linha `.sel`, barra de lote
  `.bulkBar` (Mover/Copiar/Favoritar/Excluir/Limpar).
- Arrastar interno: linhas `.linhaT` arrastáveis; destinos válidos ganham
  `.dropOk`, inválidos `.dropNo`. Soltar = mover; **Ctrl = copiar**.
  Destinos: linhas de pasta, trilha de navegação e a própria lista (pasta atual).
- Soltar arquivos do Windows: `.dropArquivos` na lista; importação via
  `importarBytes` até 25 MB/arquivo (maiores pelo botão “Adicionar arquivos”).
- Modos Lista/Grade (`.modoGrade`), preferência em `elidisk.visao`.
- Atalhos: Ctrl+C (copiar seleção), Ctrl+V (colar), Delete (lixeira com confirmação).

## Travas de segurança (regras de produto)

1. **Nada é apagado direto**: excluir move para a lixeira, sempre com janela
   de confirmação mostrando nome, caminho e tamanho.
2. **Permanente exige digitação**: esvaziar lixeira exige digitar `EXCLUIR`.
3. **Nada sobrescreve em silêncio**: importar, colar, copiar e mover primeiro
   verificam o destino no backend; havendo colisão, a operação para e a
   `janelaConflito` oferece **Manter os dois** (renomeia com `(2)`, `(3)`…)
   ou **Substituir** explícito. Cancelar não toca em nada.
4. **Validação na hora**: renomear/criar pasta/mover validam nome vazio,
   barras, nome igual e nome já existente na pasta antes de habilitar o botão.
5. **Sem clique duplo**: botões chamando o backend são travados com spinner
   (`.carregando`) até a resposta; clonagem em andamento trava o botão Iniciar
   na UI e no backend.
6. **Feedback sempre**: toda operação termina em toast tipado (ou erro inline
   no cartão) e, quando relevante, notificação no sininho.

## Onde mexer

- Tokens/componentes visuais: `src/ui/design-system.css`
- Layout das telas: `src/ui/style.css` + `src/ui/index.html`
- Comportamento (modal, sininho, arrastar): `src/ui/app.js`
- Travas de dados: handlers em `src/app.rs` (prefixo de erro `CONFLITO:`) e `src/infra/store.rs`
