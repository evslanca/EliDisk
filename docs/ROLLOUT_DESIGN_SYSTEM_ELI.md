# Rollout do sistema visual Eli

## Estado

O EliDisk é a primeira implementação de referência e segue a captura do EliSSH.
Os outros repositórios ainda não foram modificados. Este guia permite aplicar o
shell sem trocar as telas e operações específicas de cada produto.

## Contrato compartilhado

- Identidade: wordmark do produto + marca Eli em terminal `>_`, verde Eli e ciano.
- Estrutura desktop: topbar, trilho global, painel contextual, workspace e
  statusbar. Abaixo de 1180 px, recolher o painel contextual mantendo acesso às
  ações; abaixo de 760 px, reduzir rótulos e controles sem esconder funções.
- Superfícies: fundo `#080d17`, painel `#101a2b`, painel elevado `#15233a`, borda
  `#203552` e texto `#e6efff`.
- Estados: verde `#18d6a0` para ação/sucesso, ciano `#40c9d6` para informação,
  âmbar `#f2ca67` para aviso e rosa `#ff687c` para erro/destruição.
- Interação: foco visível, contraste legível, navegação por teclado, estado
  vazio/carregando/erro, confirmação para ação destrutiva e feedback após ação.
- Cada app mantém sua navegação, nomenclatura de domínio e fluxo dentro dessas
  regiões; não criar um explorador de arquivos genérico em apps que não lidam com
  arquivos.

## Ativos de referência

- `design-tokens.json`: cores, tipografia, espaçamento, raios e layout.
- `src/ui/logo.svg`: fonte vetorial da marca Eli. O wordmark do app pode variar;
  o símbolo e as cores compartilhadas permanecem.
- `scripts/generate_icon.py`: geração do PNG de ícone em Python padrão, sem
  bibliotecas externas.
- `design-preview.html`: shell de demonstração sem dependências.
- `DESIGN.md` e `docs/DESIGN_SYSTEM.md`: direção visual e regras de interação.

## Etapas por repositório

1. Mapear stack, pontos de entrada, navegação e estados atuais antes de mover
   componentes. Preservar o comportamento funcional existente.
2. Exportar tokens para CSS ou tema nativo do framework, mantendo a tabela do
   JSON como fonte dos valores.
3. Criar topbar, trilho, painel contextual, workspace e statusbar como estrutura
   reutilizável do próprio app.
4. Integrar a marca vetorial e gerar ícones específicos nos formatos exigidos
   pelo sistema operacional e pelo empacotador.
5. Migrar componentes e telas em etapas pequenas, acrescentando estados de foco,
   erro, carregamento e vazio; manter labels técnicos compactos e texto de leitura
   em caixa normal.
6. Revisar tamanhos compactos, teclado e contraste. Fazer build e revisão visual
   em cada repositório antes de marcar o rollout como concluído.
7. Registrar diferenças justificadas por plataforma ou produto, sem criar cópias
   divergentes dos tokens compartilhados.

## Limite deste rollout

Este ciclo atualiza somente o EliDisk e prepara o contrato acima. Aplicar o tema
em outros repositórios é a próxima etapa, após inventariar cada app e sua stack.
