# Sistema visual Eli — EliDisk

Este é o primeiro app da família Eli a adotar a interface compartilhada. A captura do EliSSH fornecida pelo usuário define a direção: um console desktop compacto, escuro, preciso e dividido em áreas de trabalho.

## Direção

- Barra superior contínua com marca, ações frequentes, busca e notificações.
- Trilho estreito de ícones para a navegação global.
- Painel contextual ao lado da navegação para conta, unidade e atalhos da tela atual.
- Área principal ampla, com painéis lado a lado quando o fluxo pede comparação ou transferência.
- Barra de status fixa para conexão, atividade, tráfego e componentes do sistema.
- Verde Eli para ações e estados positivos; ciano para informação e atividade; vermelho para erro e ações destrutivas.
- Superfícies planas, bordas finas e foco visível. Sem blur decorativo, brilho constante ou gradientes em texto.

## Tokens

Os valores estruturados também estão em `design-tokens.json`.

| Token | Valor | Uso |
|---|---|---|
| `--fundo` | `#080d17` | fundo da área de trabalho |
| `--painel` | `#101a2b` | barra superior e superfícies principais |
| `--painel2` | `#15233a` | controles e estados elevados |
| `--borda` | `#203552` | bordas e divisores |
| `--texto` | `#e6efff` | texto principal |
| `--suave` | `#8da4c7` | texto secundário |
| `--ds-texto-compacto` | `#8298bb` | microtexto em superfícies escuras; contraste acima de 4.5:1 |
| `--verde` | `#18d6a0` | ação principal, conexão e sucesso |
| `--ciano` | `#40c9d6` | informação, tráfego e detalhes |
| `--rosa` | `#ff687c` | erro e destruição |
| `--amarelo` | `#f2ca67` | aviso e pasta |

Campos e botões padrão usam altura de 36 px e raio de 6 px; ações compactas usam 28 px e botões somente com ícone usam 34 px. Campos usam superfície plana; foco e validação distinguem ação e erro.

## Layout desktop

- Topbar: 62 px.
- Trilho global: 54 px.
- Painel contextual: 286 px acima de 1180 px de largura.
- Conteúdo: ocupa o espaço restante e mantém rolagem própria.
- Statusbar: 30 px no rodapé.
- Abaixo de 1180 px, o painel contextual se recolhe; os atalhos ficam acessíveis pelo trilho e pela tela.

## Marca

`src/ui/logo.svg` é a fonte vetorial da marca Eli: janela de terminal, prompt `>_` e dois indicadores de estado. `src/ui/icon.png` é a versão raster para o executável e a bandeja; gere novamente com `python scripts/generate_icon.py` depois de alterar a marca. O shell embute os dois ativos no HTML, sem depender de caminhos externos.

## Componentes e interação

- `src/ui/design-system.css`: tokens de interação, foco, estados, modal, toast, notificações e player.
- `src/ui/style.css`: shell, layout e componentes visuais do EliDisk.
- `src/ui/index.html`: estrutura e regiões acessíveis.
- `src/ui/app.js`: navegação e estado da interface.
- `docs/DESIGN_SYSTEM.md`: contratos de interação e uso dos componentes.
- `design-preview.html`: amostra independente do shell compartilhado.

Regras mantidas: excluir move para a lixeira; exclusão permanente exige confirmação explícita; colisões nunca sobrescrevem em silêncio; ações terminam com feedback visível; foco por teclado mantém contraste e estado reconhecível.

## Rollout para os apps Eli

Aplicar a mesma estrutura, tokens, tipografia, marca e estados nos outros apps Eli. Cada app preserva seus fluxos e componentes próprios dentro do shell compartilhado. O rollout nos demais repositórios ainda não foi iniciado.
