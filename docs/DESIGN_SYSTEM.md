# EliDisk — Design System

Fonte da verdade visual e de interação da interface (`src/ui/design-system.css`).
Toda tela nova ou editada deve usar estes tokens e componentes — nada de
`prompt()`, `confirm()` ou `alert()` nativos do navegador.

## Shell compartilhado Eli

O shell segue a captura do EliSSH: barra superior de ações, trilho global estreito,
painel contextual, área de trabalho e statusbar fixa. No EliDisk, o painel contextual
mostra conta/unidade ou atalhos do explorador. Telas de comparação usam painéis lado
a lado com borda sutil e cabeçalhos compactos.

Paleta-base: fundo `#080d17`, superfícies `#101a2b` e `#15233a`, borda `#203552`,
texto `#e6efff`, texto secundário `#8da4c7`, verde Eli `#18d6a0` e ciano `#40c9d6`.
Verde comunica ação ou sucesso; ciano comunica informação e atividade; âmbar alerta;
rosa comunica erro ou ação destrutiva. Labels técnicos podem usar caixa alta e fonte
monoespaçada; títulos de leitura e instruções permanecem em caixa normal.

`design-tokens.json` é a exportação portátil para os outros apps. `DESIGN.md` registra
o racional e os breakpoints. `design-preview.html` mostra o shell sem dependências. A
marca vetorial está em `src/ui/logo.svg`; gere o PNG de bandeja/executável com
`python scripts/generate_icon.py`.

## Tokens

Definidos em `:root` no CSS do design system (com alias para as variáveis
legadas de `style.css`):

| Token | Uso |
|---|---|
| `--ds-fundo`, `--ds-painel`, `--ds-painel2`, `--ds-borda` | superfícies e bordas |
| `--ds-texto`, `--ds-suave` | texto principal / secundário |
| `--ds-texto-compacto` | microtexto em superfícies escuras (contraste mínimo ≥ 4.5:1) |
| `--ds-acento` (verde Eli) | ação primária, foco, seleção |
| `--ds-info` (ciano Eli) | informação, tráfego de saída e atividade |
| `--ds-ok` (verde) | sucesso, destino válido no arrastar |
| `--ds-aviso` (amarelo) | atenção importante |
| `--ds-erro` (rosa) | erro, ação destrutiva, destino inválido |
| `--ds-espaco-1..5` | escala de espaçamento (4/8/12/16/24) |
| `--ds-raio-sm/md/lg/xl` | raios (8/10/14/18) |
| `--ds-controle-altura`, `--ds-controle-altura-compacta`, `--ds-raio-controle` | dimensões consistentes para campos e ações |
| `--ds-z-modal`, `--ds-z-sino`, `--ds-z-topo` | camadas: modal 200, notificações 80, topo 60 |

Foco visível: `box-shadow: var(--ds-foco)` nos controles interativos; campos inválidos
com `aria-invalid="true"` usam o anel de erro para manter o estado explícito.

### Leitura e alvos de interação

- Microtexto sobre superfícies escuras usa `--ds-texto-compacto`, com contraste acima de 4.5:1.
- Abas e ações da barra contextual, além dos botões de fechar diálogos, mantêm alvo de 40 px.
- Números que mudam usam algarismos tabulares para não deslocar os elementos ao lado.
- Com movimento reduzido, indicadores indeterminados continuam visualmente indeterminados; não devem parecer 100% concluídos.

## Componentes

### Botões
Classes existentes mantidas: `.prim` (ação principal), `.sec` (neutro),
`.danger` / `.perigo` (destrutiva). Estados: `:disabled`, `.carregando` (spinner, aplicado
por `chamarBruto` durante a chamada ao backend) e `.feito` (flash de sucesso).
Botões herdam a fonte e o foco do DS; ações criadas por `criarBtn` e expansores
definem `type="button"` para evitar submissões acidentais.

### Campos e seletores
Campos de texto, busca e número, seletores e áreas de texto compartilham altura,
superfície, borda, foco e estados desabilitados. Checkboxes e rádios mantêm seu
controle nativo com o verde Eli como cor de seleção.

### Transferências e tráfego
Badges de direção usam ícones SVG: ciano para saída/upload e verde para entrada/download.
O estado da tarefa aparece em um badge separado (andamento, pausa, conclusão ou erro),
com percentual e volume junto da barra de progresso. A statusbar mostra as taxas de
upload e download separadamente; vermelho fica reservado para erro ou ação destrutiva.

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
- A última pasta, busca, categoria, filtros, ordenação e modo de visualização são
  restaurados da preferência local `elidisk.arquivos.workspace`.
- Listagens grandes criam linhas em lotes de 150 conforme a lista entra na área
  visível. A geração antiga é cancelada quando uma busca ou navegação nova começa.
- `Ctrl+Z` desfaz até 32 ações reversíveis (mover, renomear, criar pasta e
  Lixeira/restauração); substituições e exclusão permanente não entram no histórico.
- `Espaço` abre imagem ou texto na prévia rápida. `←`/`→` navegam entre itens;
  áudio e vídeo usam o player existente.
- Atalhos restantes: Ctrl+C (copiar seleção), Ctrl+V (colar), Delete (Lixeira
  com confirmação).

### Prévia rápida (`.quickLook`)

Usa `<dialog>` com semântica modal, fundo próprio e retorno de foco. Imagens são
limitadas a 16 MiB e texto a 1 MiB. SVG e HTML são exibidos como texto; formatos
não suportados ou grandes demais não são carregados na prévia.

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
