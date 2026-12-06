// Interface do EliDisk (sem Node: só window.api via ponte IPC do Rust)
const $ = (id) => document.getElementById(id);
const api = window.api;
// Diagnóstico: erros da UI vão para o registro (tela Registro / arquivo de log).
window.__logJs = (m) => { try { api.logJs(String(m)); } catch (e) {} };
window.addEventListener('error', (e) => { try { window.__logJs('erro JS: ' + (e.message || e.error || 'desconhecido')); } catch (err) {} });
let estado = null;
let telaAtual = 'unidade';
let aba = 'tel';
let qrPedido = false;
// Ordenação da tabela de arquivos
let arqSort = { col: 'nome', dir: 'asc' }; // col: 'nome' | 'tamanho' | 'data' | 'tags'

// armazenamento local tolerante (página data: pode bloquear localStorage)
const memoriaLocal = {};
const lsGet = (k) => { try { return localStorage.getItem(k); } catch (e) { return memoriaLocal[k] ?? null; } };
const lsSet = (k, v) => { try { localStorage.setItem(k, v); } catch (e) { memoriaLocal[k] = v; } };
let workspaceArquivosSalvo = {};
try { workspaceArquivosSalvo = JSON.parse(lsGet('elidisk.arquivos.workspace') || '{}') || {}; } catch (e) {}
if (['nome', 'tamanho', 'data', 'tags'].includes(workspaceArquivosSalvo.sort?.col)
  && ['asc', 'desc'].includes(workspaceArquivosSalvo.sort?.dir)) arqSort = workspaceArquivosSalvo.sort;
const esc = (s) => String(s ?? '').replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;').replace(/'/g, '&#39;');

const fmt = (b) => {
  if (!b) return '0 B';
  const u = ['B', 'KB', 'MB', 'GB', 'TB', 'PB'];
  const i = Math.min(Math.floor(Math.log(b) / Math.log(1024)), u.length - 1);
  return (b / 1024 ** i).toFixed(i ? 1 : 0).replace('.', ',') + ' ' + u[i];
};

const quando = (t) => (t ? new Date(t).toLocaleString('pt-BR', { dateStyle: 'short', timeStyle: 'short' }) : '');

// ---------- Estado vazio unificado ----------
const ICONES_VAZIO = {
  arquivos: '<svg aria-hidden="true" focusable="false" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5"><path d="M3 7.5A2.5 2.5 0 0 1 5.5 5H9l2 2.2h7.5A2.5 2.5 0 0 1 21 9.7v7.8a2.5 2.5 0 0 1-2.5 2.5h-13A2.5 2.5 0 0 1 3 17.5Z"/></svg>',
  pastas: '<svg aria-hidden="true" focusable="false" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5"><path d="M3 7.5A2.5 2.5 0 0 1 5.5 5H9l2 2.2h7.5A2.5 2.5 0 0 1 21 9.7v7.8a2.5 2.5 0 0 1-2.5 2.5h-13A2.5 2.5 0 0 1 3 17.5Z"/><path d="M12 11v5M9.5 13.5h5"/></svg>',
  contas: '<svg aria-hidden="true" focusable="false" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5"><path d="M17 21v-2a4 4 0 0 0-4-4H5a4 4 0 0 0-4 4v2"/><circle cx="9" cy="7" r="4"/><path d="M23 21v-2a4 4 0 0 0-3-3.87"/><path d="M16 3.13a4 4 0 0 1 0 7.75"/></svg>',
  transferencias: '<svg aria-hidden="true" focusable="false" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5"><path d="M12 16V4"/><path d="m7 9 5-5 5 5"/><path d="M20 16v3a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2v-3"/></svg>',
  bots: '<svg aria-hidden="true" focusable="false" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5"><rect x="2" y="4" width="20" height="16" rx="2"/><path d="M12 4v4M8 14h8M8 18h8"/></svg>',
  drives: '<svg aria-hidden="true" focusable="false" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5"><rect x="2.5" y="6.5" width="19" height="11" rx="2.5"/><path d="M6 12h.01M9.5 12h.01"/><path d="M15 12h4.5"/></svg>',
  notificacoes: '<svg aria-hidden="true" focusable="false" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5"><path d="M18 8A6 6 0 0 0 6 8c0 7-3 9-3 9h18s-3-2-3-9"/><path d="M13.73 21a2 2 0 0 1-3.46 0"/></svg>',
  padrao: '<svg aria-hidden="true" focusable="false" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5"><circle cx="12" cy="12" r="10"/></svg>'
};
function renderVazioEstado(tipo, titulo, descricao, acaoPrimaria, semBorda) {
  const ico = ICONES_VAZIO[tipo] || ICONES_VAZIO.padrao;
  const classe = semBorda ? 'vazioEstado sem-borda' : 'vazioEstado';
  const estadoVazio = document.createElement('div');
  estadoVazio.className = classe;
  const icone = document.createElement('div');
  icone.className = 'vazioIco';
  icone.setAttribute('aria-hidden', 'true');
  icone.innerHTML = ico;
  estadoVazio.appendChild(icone);
  if (titulo) {
    const tituloEl = document.createElement('div');
    tituloEl.className = 'vazioTitulo';
    tituloEl.textContent = titulo;
    estadoVazio.appendChild(tituloEl);
  }
  if (descricao) {
    const descricaoEl = document.createElement('div');
    descricaoEl.className = 'vazioDesc';
    descricaoEl.textContent = descricao;
    estadoVazio.appendChild(descricaoEl);
  }
  if (acaoPrimaria) {
    const acoes = document.createElement('div');
    acoes.className = 'acoes';
    if (acaoPrimaria instanceof HTMLElement) acoes.appendChild(acaoPrimaria);
    else acoes.textContent = String(acaoPrimaria);
    estadoVazio.appendChild(acoes);
  }
  return estadoVazio;
}

function atualizarEstadoAbas(seletor, chave, selecionada) {
  document.querySelectorAll(seletor).forEach((tab) => {
    const ativa = tab.dataset[chave] === selecionada;
    tab.classList.toggle('ativo', ativa);
    tab.setAttribute('aria-selected', String(ativa));
    tab.tabIndex = ativa ? 0 : -1;
  });
}

function configurarNavegacaoAbas(lista, seletor, selecionar) {
  if (!lista) return;
  lista.addEventListener('keydown', (e) => {
    const abas = [...lista.querySelectorAll(seletor)];
    const atual = abas.indexOf(e.target.closest('[role="tab"]'));
    if (atual < 0) return;
    let proximo = atual;
    if (e.key === 'ArrowRight') proximo = (atual + 1) % abas.length;
    else if (e.key === 'ArrowLeft') proximo = (atual + abas.length - 1) % abas.length;
    else if (e.key === 'Home') proximo = 0;
    else if (e.key === 'End') proximo = abas.length - 1;
    else return;
    e.preventDefault();
    selecionar(abas[proximo]);
    abas[proximo].focus();
  });
}

function elementosFocaveis(conteiner) {
  return [...conteiner.querySelectorAll(
    'a[href], button:not(:disabled), input:not([type="hidden"]):not(:disabled), select:not(:disabled), textarea:not(:disabled), [tabindex]:not([tabindex="-1"]), [contenteditable="true"]'
  )].filter((el) => el.getClientRects().length > 0);
}

function manterFocoNoConteiner(e, conteiner) {
  if (e.key !== 'Tab') return;
  const focaveis = elementosFocaveis(conteiner);
  if (!focaveis.length) {
    e.preventDefault();
    conteiner.focus();
    return;
  }
  const primeiro = focaveis[0];
  const ultimo = focaveis[focaveis.length - 1];
  const focoAtual = document.activeElement;
  const indiceAtual = focaveis.indexOf(focoAtual);
  if (e.shiftKey && indiceAtual <= 0) {
    e.preventDefault();
    ultimo.focus();
  } else if (!e.shiftKey && (indiceAtual < 0 || focoAtual === ultimo)) {
    e.preventDefault();
    primeiro.focus();
  }
}

// ---------- notificações locais + toast do design system ----------
const notifsLocais = [];
// Rastreia transferências já notificadas para evitar toasts duplicados.
const transferenciasNotificadas = new Set();
function nivelToast(t) {
  if (t === true || t === 'erro') return 'erro';
  if (t === 'aviso' || t === 'info' || t === 'ok') return t;
  return 'ok';
}
function registrarNotificacao(nivel, mensagem, area) {
  notifsLocais.unshift({ quando: Date.now(), nivel, area: area || 'app', mensagem: String(mensagem), local: true, lida: false });
  if (notifsLocais.length > 60) notifsLocais.length = 60;
  renderSino();
}
function toast(msg, tipo, opcoes) {
  const nivel = nivelToast(tipo);
  const t = $('toast');
  const ico = { ok: '✓', erro: '!', aviso: '!', info: 'i' }[nivel];
  let html = '<span class="toastIco"></span><span class="toastMsg"></span>';
  if (opcoes?.acao) {
    html += `<button class="toastAcao btn prim sm" data-toast-acao="${opcoes.acao}">${opcoes.label || 'Ação'}</button>`;
  }
  t.innerHTML = html;
  t.querySelector('.toastIco').textContent = ico;
  t.querySelector('.toastMsg').textContent = msg;
  t.className = 'toast ' + nivel;
  if (opcoes?.acao) {
    t.querySelector('[data-toast-acao]').onclick = (e) => {
      e.stopPropagation();
      opcoes.fn?.();
      t.classList.add('oculto');
    };
  }
  clearTimeout(toast.t);
  toast.t = setTimeout(() => t.classList.add('oculto'), nivel === 'erro' ? 10000 : 5000);
  registrarNotificacao(nivel, msg);
}

async function chamarBruto(botao, fn, ...args) {
  if (botao) { botao.disabled = true; botao.classList.add('carregando'); }
  try {
    if (!api || typeof api[fn] !== 'function') {
      const erro = `A ação “${fn}” não está disponível nesta versão do aplicativo.`;
      window.__logJs(erro);
      return { ok: false, error: erro };
    }
    const r = await api[fn](...args);
    if (!r || !r.ok) return { ok: false, error: (r && r.error) || 'Resposta inválida do aplicativo.' };
    return { ok: true, data: r.data === undefined ? true : r.data };
  } catch (e) {
    window.__logJs(`Falha ao chamar ${fn}: ${e?.message || e}`);
    return { ok: false, error: `Não foi possível concluir a ação “${fn}”. Tente novamente.` };
  } finally {
    if (botao) { botao.disabled = false; botao.classList.remove('carregando'); }
  }
}

async function chamar(botao, fn, ...args) {
  const erroEl = botao && botao.closest('.cartao') ? botao.closest('.cartao').querySelector('.erro-inline') : null;
  if (erroEl) erroEl.classList.add('oculto');
  const r = await chamarBruto(botao, fn, ...args);
  if (!r.ok) { toast(r.error, 'erro'); if (erroEl) { erroEl.textContent = r.error; erroEl.classList.remove('oculto'); } return null; }
  if (botao) { botao.classList.add('feito'); setTimeout(() => botao.classList.remove('feito'), 1300); }
  return r.data;
}

// ---------- janela modal do design system ----------
// Substitui TODOS os prompt/confirm/alert nativos. Trava anti duplo clique:
// o botão confirma fecha na hora; operações destrutivas pedem decisão explícita.
let janelaEstado = null;
let janelaXHandler = null;
let janelaFundoHandler = null;
function fecharJanela(valor) {
  const est = janelaEstado;
  if (!est) return;
  try { window.__logJs('fecharJanela valor=' + valor); } catch (e) {}
  janelaEstado = null;
  document.removeEventListener('keydown', est.tecla, true);
  $('janelaFundo').classList.add('oculto');
  $('janelaRodape').innerHTML = '';
  $('janelaCampoWrap').classList.add('oculto');
  try {
    if (est.invoker?.isConnected && est.invoker.getClientRects().length) est.invoker.focus();
    else $('main')?.focus();
  } catch (e) {}
  est.resolve(valor);
}
function abrirJanela(opts) {
  try { esconderAjudaPop(); } catch (e) {}
  return new Promise((resolve) => {
    const fundo = $('janelaFundo');
    const input = $('janelaCampo');
    const wrap = $('janelaCampoWrap');
    const erroEl = $('janelaCampoErro');
    $('janelaTitulo').textContent = opts.titulo || '';
    const corpo = $('janelaCorpo');
    corpo.innerHTML = '';
    if (opts.corpoHtml) corpo.innerHTML = opts.corpoHtml;
    else if (opts.texto) { const p = document.createElement('p'); p.textContent = opts.texto; corpo.appendChild(p); }
    if (opts.detalhe) { const d = document.createElement('div'); d.className = 'detalhe'; d.textContent = opts.detalhe; corpo.appendChild(d); }
    const campo = opts.campo || null;
    let botaoConfirmar = null;
    if (campo) {
      wrap.classList.remove('oculto');
      $('janelaRotulo').textContent = campo.rotulo || '';
      input.value = campo.valor ?? '';
      input.type = campo.tipo || 'text';
      input.placeholder = campo.placeholder || '';
      $('janelaCampoDica').textContent = campo.dica || '';
      erroEl.classList.add('oculto');
    } else {
      wrap.classList.add('oculto');
    }
    const rodape = $('janelaRodape');
    rodape.innerHTML = '';
    for (const b of opts.botoes || []) {
      const btn = document.createElement('button');
      btn.textContent = b.texto;
      btn.className = b.tipo || 'sec';
      if (b.valor === 'ok') botaoConfirmar = btn;
      btn.onclick = () => {
        if (btn.disabled) return;
        fecharJanela(campo && b.valor === 'ok' ? input.value : b.valor);
      };
      rodape.appendChild(btn);
    }
    const validarAgora = () => {
      if (!campo || !campo.validar || !botaoConfirmar) return true;
      const r = campo.validar(input.value);
      const msg = r === true ? '' : String(r);
      erroEl.textContent = msg;
      erroEl.classList.toggle('oculto', !msg);
      botaoConfirmar.disabled = !!msg;
      return !msg;
    };
    input.oninput = validarAgora;
    input.onkeydown = (e) => { if (e.key === 'Enter' && botaoConfirmar && !botaoConfirmar.disabled) botaoConfirmar.click(); };
    const janela = fundo.querySelector('[role="dialog"]');
    const tecla = (e) => {
      if (e.key === 'Escape') { e.preventDefault(); fecharJanela(null); return; }
      manterFocoNoConteiner(e, janela);
    };
    janelaEstado = { resolve, tecla, invoker: document.activeElement };
    document.addEventListener('keydown', tecla, true);
    // Use addEventListener with stored handlers for proper cleanup
    if (!janelaXHandler) {
      janelaXHandler = () => fecharJanela(null);
      $('janelaX').addEventListener('click', janelaXHandler);
    }
    if (!janelaFundoHandler) {
      janelaFundoHandler = (e) => { if (e.target === fundo) fecharJanela(null); };
      fundo.addEventListener('click', janelaFundoHandler);
    }
    fundo.classList.remove('oculto');
    validarAgora();
    setTimeout(() => {
      if (janelaEstado?.resolve !== resolve) return;
      if (campo) { input.focus(); input.select(); }
      else if (botaoConfirmar) botaoConfirmar.focus();
      else janela.focus();
    }, 30);
  });
}
async function confirmar(opts) {
  const r = await abrirJanela({
    titulo: opts.titulo,
    texto: opts.texto,
    corpoHtml: opts.corpoHtml,
    detalhe: opts.detalhe,
    campo: opts.exigirTexto ? {
      rotulo: `Digite ${opts.exigirTexto} para confirmar`,
      placeholder: opts.exigirTexto,
      validar: (v) => (v === opts.exigirTexto ? true : `Digite ${opts.exigirTexto} exatamente para continuar.`),
    } : null,
    botoes: [
      { texto: 'Cancelar', tipo: 'sec', valor: 'cancelar' },
      { texto: opts.confirmarTexto || 'Confirmar', tipo: opts.perigo ? 'perigo' : 'prim', valor: 'ok' },
    ],
  });
  return r === 'ok';
}
async function pedirTexto(opts) {
  const r = await abrirJanela({
    titulo: opts.titulo,
    texto: opts.texto,
    detalhe: opts.detalhe,
    campo: {
      rotulo: opts.rotulo || 'Valor',
      valor: opts.valor ?? '',
      tipo: opts.tipo || 'text',
      placeholder: opts.placeholder || '',
      dica: opts.dica || '',
      validar: opts.validar || (() => true),
    },
    botoes: [
      { texto: 'Cancelar', tipo: 'sec', valor: 'cancelar' },
      { texto: opts.confirmarTexto || 'Salvar', tipo: 'prim', valor: 'ok' },
    ],
  });
  return typeof r === 'string' ? r.trim() : null;
}
async function janelaInfo(titulo, corpoHtml) {
  await abrirJanela({ titulo, corpoHtml, botoes: [{ texto: 'Entendi', tipo: 'prim', valor: 'ok' }] });
}
async function janelaConflito(nomes, destino) {
  return abrirJanela({
    titulo: 'Já existe na pasta de destino',
    corpoHtml: `<p>Já existe <b>${esc(nomes)}</b> em <b>${esc(destino)}</b>.</p><p class="dica">Substituir apaga a versão que está lá (arquivo ou pasta inteira). Manter os dois salva com “(2)”, “(3)”…</p>`,
    botoes: [
      { texto: 'Cancelar', tipo: 'sec', valor: 'cancelar' },
      { texto: 'Manter os dois', tipo: 'sec', valor: 'renomear' },
      { texto: 'Substituir', tipo: 'perigo', valor: 'substituir' },
    ],
  });
}

// ---------- barra de status + paleta Ctrl+K ----------
let sbAmostras = [];
let sbUltimoTotal = -1;
let sbUltimoTs = Date.now();
function definirTextoSeMudou(elemento, texto) {
  if (elemento && elemento.textContent !== texto) elemento.textContent = texto;
}

function atualizarChipStatus(id, texto, estado) {
  const chip = $(id);
  if (!chip) return;
  const rotulo = chip.querySelector('.sbChipTxt');
  definirTextoSeMudou(rotulo, texto);
  for (const classe of ['on', 'off', 'warn']) {
    if (chip.classList.contains(classe) !== (estado === classe)) chip.classList.toggle(classe, estado === classe);
  }
  if (chip.getAttribute('aria-label') !== texto) chip.setAttribute('aria-label', texto);
  if (chip.title !== texto) chip.title = texto;
}

function renderStatusBar(s) {
  const led = $('sbLed');
  if (!led) return;
  const rot = { desconectado: 'Desconectado', 'aguardando-qr': 'Aguardando QR', 'aguardando-codigo': 'Aguardando código', 'aguardando-senha': 'Aguardando 2FA', reconectando: 'Reconectando…', conectado: 'Conectado', montado: 'Unidade montada' };
  definirTextoSeMudou($('sbStatus'), rot[s.status] || s.status);

  // LED de status
  const isReal = s.user && s.user.mtproto === true;
  let classeLed;
  if (s.status === 'conectado' || s.status === 'montado') {
    classeLed = 'sbLed ' + (isReal ? 'verde' : 'amarelo');
  } else if (s.status === 'reconectando' || s.status === 'aguardando-qr' || s.status === 'aguardando-codigo' || s.status === 'aguardando-senha') {
    classeLed = 'sbLed amarelo';
  } else {
    classeLed = 'sbLed cinza';
  }
  if (led.className !== classeLed) led.className = classeLed;

  const ats = s.activity || [];
  const trs = s.transferencias || [];
  const trsRodando = trs.filter((t) => t.status === 'rodando');
  const enviando = trs.filter((t) => t.direcao === 'enviar' && t.status === 'rodando');
  const baixando = trs.filter((t) => t.direcao === 'receber' && t.status === 'rodando');
  definirTextoSeMudou($('sbAtiv'), trsRodando.length ? `${trsRodando.length} transferência(s)` : ats.length ? `${ats.length} atividade(s)` : s.sync && s.sync.rodando ? 'Sincronizando' : 'Ocioso');

  // Setas de tráfego
  const upEl = $('sbSetaUp');
  const downEl = $('sbSetaDown');
  const upRate = $('sbSetaUpRate');
  const downRate = $('sbSetaDownRate');
  const upWrap = $('sbSetaUpWrap');
  const downWrap = $('sbSetaDownWrap');
  const upTip = $('sbSetaUpTip');
  const downTip = $('sbSetaDownTip');
  if (upEl && downEl) {
    const upVel = enviando.reduce((a, t) => a + (t.velocidadeBps || 0), 0);
    const downVel = baixando.reduce((a, t) => a + (t.velocidadeBps || 0), 0);
    const upTxt = `${fmt(upVel)}/s`;
    const downTxt = `${fmt(downVel)}/s`;
    upEl.className = 'sbSeta up' + (upVel > 0 ? ' ativo' : '');
    downEl.className = 'sbSeta down' + (downVel > 0 ? ' ativo' : '');
    if (upWrap) upWrap.classList.toggle('ativo', upVel > 0);
    if (downWrap) downWrap.classList.toggle('ativo', downVel > 0);
    definirTextoSeMudou(upRate, upTxt);
    definirTextoSeMudou(downRate, downTxt);
    definirTextoSeMudou(upTip, `Upload: ${upTxt}`);
    definirTextoSeMudou(downTip, `Download: ${downTxt}`);
    if (upWrap) { upWrap.setAttribute('aria-label', `Upload: ${upTxt}`); upWrap.title = `Upload (saída): ${upTxt}`; }
    if (downWrap) { downWrap.setAttribute('aria-label', `Download: ${downTxt}`); downWrap.title = `Download (entrada): ${downTxt}`; }
  }

  atualizarChipStatus('sbWinfsp', `WinFsp ${s.winfsp ? 'OK' : 'ausente'}`, s.winfsp ? 'on' : 'warn');
  const rcloneOk = !!(s.drive && s.drive.rcloneOk);
  atualizarChipStatus('sbRclone', `rclone ${rcloneOk ? 'OK' : 'ausente'}`, rcloneOk ? 'on' : 'warn');
  const mcpAtivo = !!(s.mcp && s.mcp.ativo);
  atualizarChipStatus('sbMcp', `MCP ${mcpAtivo ? 'ativo' : 'off'}`, mcpAtivo ? 'on' : '');
  definirTextoSeMudou($('sbVersao'), s.versao ? 'v' + s.versao : '');
  const agora = Date.now();
  const total = trs.reduce((acc, t) => acc + (t.feito || 0), 0) + ats.reduce((acc, b) => acc + (b.done || 0), 0);
  if (sbUltimoTotal < 0) { sbUltimoTotal = total; sbUltimoTs = agora; return; }
  const dt = (agora - sbUltimoTs) / 1000;
  if (dt >= 0.9) {
    const taxa = Math.max(0, (total - sbUltimoTotal) / dt);
    sbAmostras.push(taxa);
    if (sbAmostras.length > 36) sbAmostras.shift();
    sbUltimoTotal = total;
    sbUltimoTs = agora;
    desenharSpark();
  }
}
function desenharSpark() {
  const cv = $('sbSpark');
  if (!cv) return;
  const ctx = cv.getContext('2d');
  const W = cv.width, H = cv.height;
  ctx.clearRect(0, 0, W, H);
  const max = Math.max(1, ...sbAmostras);
  ctx.fillStyle = '#3dff9a';
  sbAmostras.forEach((v, i) => {
    const h = Math.max(1, (v / max) * (H - 2));
    ctx.fillRect(i * 2, H - h, 1.5, h);
  });
  const ult = sbAmostras[sbAmostras.length - 1] || 0;
  definirTextoSeMudou($('sbTaxaTxt'), fmt(ult) + '/s');
}
let statusBarInterval = null;
function iniciarStatusBarLoop() {
  if (statusBarInterval) return;
  statusBarInterval = setInterval(() => { if (estado) renderStatusBar(estado); }, 1000);
}
function pararStatusBarLoop() {
  if (statusBarInterval) { clearInterval(statusBarInterval); statusBarInterval = null; }
}
function sincronizarStatusBarLoop() {
  if (document.visibilityState === 'visible') {
    sbUltimoTotal = -1;
    sbUltimoTs = Date.now();
    if (estado) renderStatusBar(estado);
    iniciarStatusBarLoop();
  } else {
    pararStatusBarLoop();
  }
}
document.addEventListener('visibilitychange', sincronizarStatusBarLoop);
sincronizarStatusBarLoop();

const ACOES_PALETA = [
  { t: 'Montar unidade', d: 'Unidade', f: () => $('btMontar').click() },
  { t: 'Desmontar unidade', d: 'Unidade', f: () => $('btDesmontar').click() },
  { t: 'Abrir unidade no Explorer', d: 'Unidade', f: () => api.abrirUnidade() },
  { t: 'Nova pasta', d: 'Arquivos', f: () => $('btNovaPasta').click() },
  { t: 'Adicionar arquivos', d: 'Arquivos', f: () => $('btImportar').click() },
  { t: 'Ir para Arquivos', d: 'Navegação', f: () => irParaTela('arquivos') },
  { t: 'Ir para Sincronizar', d: 'Navegação', f: () => irParaTela('sync') },
  { t: 'Sincronizar agora', d: 'Sincronização', f: () => $('btSincronizar').click() },
  { t: 'Ir para Ferramentas', d: 'Navegação', f: () => irParaTela('ferramentas') },
  { t: 'Ir para Opções', d: 'Navegação', f: () => irParaTela('opcoes') },
  { t: 'Salvar opções', d: 'Opções', f: () => $('btSalvarOpc').click() },
  { t: 'Ir para Registro', d: 'Navegação', f: () => irParaTela('registro') },
  { t: 'Exportar registro', d: 'Registro', f: () => $('btLogExportar').click() },
  { t: 'Rodar diagnóstico', d: 'Sistema', f: () => $('btDiag')?.click() },
  { t: 'Instalar WinFsp', d: 'Sistema', f: () => instalarWinfspUI() },
  { t: 'Abrir pasta de dados', d: 'Sistema', f: () => api.abrirDados() },
  { t: 'Ver notificações', d: 'Sistema', f: () => $('btSino').click() },
  { t: 'Sobre o EliDisk', d: 'Sistema', f: () => abrirSobreModal() },
];
let paletaSel = 0;
function itensPaleta(q) {
  const alvo = (q || '').trim().toLowerCase();
  return ACOES_PALETA.filter((a) => !alvo || (a.t + ' ' + a.d).toLowerCase().includes(alvo));
}
function desenharPaleta(q) {
  const lista = $('paletaLista');
  if (!lista) return;
  const itens = itensPaleta(q);
  paletaSel = Math.min(paletaSel, Math.max(0, itens.length - 1));
  lista.innerHTML = '';
  if (!itens.length) { lista.innerHTML = '<p class="vazio">Nenhuma ação encontrada.</p>'; return; }
  itens.forEach((a, i) => {
    const b = document.createElement('button');
    b.className = 'paletaItem' + (i === paletaSel ? ' sel' : '');
    b.innerHTML = '<b></b><span></span>';
    b.querySelector('b').textContent = a.t;
    b.querySelector('span').textContent = a.d;
    b.onclick = () => { fecharJanela(null); setTimeout(() => a.f(), 30); };
    lista.appendChild(b);
  });
}
async function abrirPaleta() {
  paletaSel = 0;
  const prom = abrirJanela({
    titulo: 'Buscar ação',
    corpoHtml: '<div id="paletaLista" class="paletaLista"></div>',
    campo: { rotulo: 'O que você quer fazer?', valor: '', placeholder: 'montar, nova pasta, diagnóstico…' },
    botoes: [{ texto: 'Fechar', tipo: 'sec', valor: 'cancelar' }],
  });
  desenharPaleta('');
  const input = $('janelaCampo');
  input.oninput = () => { paletaSel = 0; desenharPaleta(input.value); };
  input.onkeydown = (e) => {
    const itens = itensPaleta(input.value);
    if (e.key === 'ArrowDown') { e.preventDefault(); paletaSel = Math.min(itens.length - 1, paletaSel + 1); desenharPaleta(input.value); }
    else if (e.key === 'ArrowUp') { e.preventDefault(); paletaSel = Math.max(0, paletaSel - 1); desenharPaleta(input.value); }
    else if (e.key === 'Enter') { const a = itens[paletaSel]; if (a) { fecharJanela(null); setTimeout(() => a.f(), 30); } }
  };
  await prom;
}
document.addEventListener('keydown', (e) => {
  if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'k' && !janelaEstado && !notificacoesEstado && !$('midiaModal')) {
    e.preventDefault();
    abrirPaleta();
  }
});
$('btPaleta').onclick = () => abrirPaleta();

// ---------- ajudas contextuais (?): explicações fora da tela, sob demanda ----------
const AJUDAS = {
  arquivos: {
    titulo: 'Como usar o explorador',
    html: '<p><b>Organizar:</b> arraste itens para uma pasta (ou para a trilha acima) para <b>mover</b>; segure <b>Ctrl</b> durante o soltar para <b>copiar</b>. Se já existir algo com o mesmo nome, o EliDisk pergunta antes — nada é sobrescrito em silêncio.</p><p><b>Importar:</b> solte arquivos do Windows sobre a lista (até 25 MB por arquivo) ou use <b>Adicionar arquivos</b> para qualquer tamanho. Limitado a 50 MB sem o WinFsp.</p><p><b>Selecionar vários:</b> marque os quadradinhos e use a barra que aparece (mover, copiar, favoritar, excluir).</p><p><b>Atalhos:</b> Ctrl+C copia a seleção, Ctrl+V cola na pasta atual, Delete move a seleção para a lixeira (com confirmação).</p><p><b>Lixeira:</b> excluir apenas move para cá — dá para restaurar. “Esvaziar lixeira” apaga de vez e pede digitar <b>EXCLUIR</b> para confirmar.</p>',
  },
  'sync-pastas': {
    titulo: 'Como fica na unidade',
    html: '<p>Cada conversa marcada vira <b>EliDisk\\Telegram\\Nome da conversa</b>, com os arquivos separados em Fotos, Vídeos, Músicas, Documentos, Programas, Compactados e Outros.</p><p>Apagar um arquivo dessa pasta tira ele <b>só da unidade</b> — a mensagem original continua no Telegram. Figurinhas, GIFs, áudios de voz e vídeos redondos ficam de fora.</p>',
  },
  'sync-canais': {
    titulo: 'Pastas = canais privados',
    html: '<p>Cada pasta criada na unidade (fora da pasta Telegram) vira um <b>canal privado</b> com o mesmo nome, e os arquivos dela ficam guardados lá.</p><p>E cada canal privado criado no Telegram — até pelo celular — vira uma pasta aqui. O que você enviar no canal aparece na pasta; o que apagar no canal some da pasta. Renomear a pasta renomeia o canal.</p><p>Apagar a pasta inteira só tira ela da unidade: o canal continua no Telegram, com tudo, e pode voltar com “Trazer de volta”.</p>',
  },
  'sync-conversas': {
    titulo: 'Conversas para sincronizar',
    html: '<p>Marque as conversas de onde trazer os arquivos (vão para a pasta Telegram, separados por tipo).</p><p>Seus canais privados <b>não</b> aparecem aqui porque já viram pastas da unidade. “Só os meus” marca Mensagens Salvas e canais que você criou.</p><p>Depois de marcar, clique em <b>Salvar escolha</b> ou direto em <b>Sincronizar agora</b>.</p>',
  },
  'sync-outros': {
    titulo: 'Usar em outro computador',
    html: '<p>Instale o EliDisk no outro computador e entre com a <b>mesma conta</b> do Telegram. A unidade aparece igual, com as mesmas pastas e arquivos.</p><p>O que você muda em um computador aparece no outro em cerca de 1 minuto — ou na hora com <b>Buscar mudanças agora</b>.</p>',
  },
  contas: {
    titulo: 'Várias contas e modo real',
    html: '<p>Cadastre várias contas e troque com um clique (botão <b>Ativar</b>). Cada conta mantém a própria sessão e a própria unidade — os arquivos de uma não se misturam com os da outra.</p><p>Para o Telegram <b>real</b> (MTProto), informe <b>api_id</b> e <b>api_hash</b> gerados em <b>my.telegram.org</b> (Apps). Sem isso, o login roda em modo demonstração local.</p><p>As credenciais ficam salvas só neste computador, cifradas com o DPAPI do Windows.</p>',
  },
  'conta-demo': {
    titulo: 'Modo demonstração',
    html: '<p>No modo demonstração (sem api_id/api_hash), o login por telefone aceita o código <b>12345</b>; o código <b>00000</b> simula a senha de verificação em duas etapas.</p><p>O QR Code de demonstração conecta sozinho após alguns segundos.</p>',
  },
  'conta-transferir': {
    titulo: 'Transferir entre contas',
    html: '<p>Copie um arquivo que já está no Telegram de uma conta para as <b>Mensagens salvas</b> de outra. O EliDisk baixa o arquivo da conta de <b>origem</b> para um temporário e reenvia pela conta de <b>destino</b>.</p><p>As duas contas precisam estar <b>conectadas</b> (a de destino precisa ter feito login neste computador). O progresso aparece abaixo, com opção de cancelar; a origem não é apagada.</p><p>Se o arquivo ainda não foi enviado ao Telegram (sem mensagem associada), envie-o primeiro pela aba Arquivos.</p>',
  },
  'busca-operadores': {
    titulo: 'Operadores de busca inteligente',
    html: '<p>A busca aceita texto livre (nome, caminho) e operadores especiais:</p><ul style="margin:8px 0 0 18px;line-height:1.7"><li><b>tipo:video</b> · <b>tipo:imagem</b> · <b>tipo:audio</b> · <b>tipo:documento</b> · <b>tipo:arquivo</b> — filtra por tipo MIME</li><li><b>tag:trabalho</b> — busca tags atribuídas ao arquivo</li><li><b>conversa:@canal</b> ou <b>conversa:Nome do Grupo</b> — filtra pela conversa de origem</li><li><b>antes:2026-01-15</b> / <b>depois:2026-06-01</b> — intervalo de data (formato YYYY-MM-DD)</li><li><b>maior:10MB</b> / <b>menor:500KB</b> — tamanho do arquivo</li><li><b>favorito:sim</b> / <b>favorito:nao</b> — itens favoritados</li></ul><p>Combine vários operadores: <code>tipo:video tag:curso maior:50MB antes:2026-06-01</code>.</p><p><b>Dica:</b> digite parte do nome sem operador para busca por correspondência parcial.</p>',
  },
  atalhos: {
    titulo: 'Atalhos de teclado',
    html: '<table style="width:100%;border-collapse:collapse;font-size:13px"><thead><tr style="text-align:left;border-bottom:1px solid var(--borda)"><th style="padding:6px 8px">Ação</th><th style="padding:6px 8px">Atalho</th></tr></thead><tbody>' +
      '<tr><td style="padding:6px 8px">Abrir paleta de comandos</td><td style="padding:6px 8px"><kbd>Ctrl</kbd>+<kbd>K</kbd></td></tr>' +
      '<tr><td style="padding:6px 8px">Desfazer a última ação em Arquivos</td><td style="padding:6px 8px"><kbd>Ctrl</kbd>+<kbd>Z</kbd></td></tr>' +
      '<tr><td style="padding:6px 8px">Abrir prévia do item selecionado</td><td style="padding:6px 8px"><kbd>Espaço</kbd></td></tr>' +
      '<tr><td style="padding:6px 8px">Navegar entre prévias</td><td style="padding:6px 8px"><kbd>←</kbd> <kbd>→</kbd></td></tr>' +
      '<tr><td style="padding:6px 8px">Fechar modal / cancelar</td><td style="padding:6px 8px"><kbd>Esc</kbd></td></tr>' +
      '<tr><td style="padding:6px 8px">Buscar arquivos (na aba Arquivos)</td><td style="padding:6px 8px"><kbd>Enter</kbd> no campo</td></tr>' +
      '<tr><td style="padding:6px 8px">Copiar seleção</td><td style="padding:6px 8px"><kbd>Ctrl</kbd>+<kbd>C</kbd></td></tr>' +
      '<tr><td style="padding:6px 8px">Colar na pasta atual</td><td style="padding:6px 8px"><kbd>Ctrl</kbd>+<kbd>V</kbd></td></tr>' +
      '<tr><td style="padding:6px 8px">Mover para lixeira</td><td style="padding:6px 8px"><kbd>Delete</kbd></td></tr>' +
      '<tr><td style="padding:6px 8px">Mover arrastando / Copiar com Ctrl</td><td style="padding:6px 8px">Drag & drop / <kbd>Ctrl</kbd>+drag</td></tr>' +
      '<tr><td style="padding:6px 8px">Navegar paleta / listas</td><td style="padding:6px 8px"><kbd>↑</kbd> <kbd>↓</kbd> / <kbd>Enter</kbd></td></tr>' +
      '<tr><td style="padding:6px 8px">Focar campo de busca (qualquer tela)</td><td style="padding:6px 8px"><kbd>/</kbd> (barra)</td></tr>' +
      '<tr><td style="padding:6px 8px">Abrir notificações</td><td style="padding:6px 8px">Clique no sininho / <kbd>Alt</kbd>+<kbd>N</kbd></td></tr>' +
      '</tbody></table>' +
      '<p style="margin-top:10px;color:var(--suave);font-size:12px">Dica: a paleta (<kbd>Ctrl</kbd>+<kbd>K</kbd>) lista todas as ações disponíveis com descrição.</p>',
  },
  clone: {
    titulo: 'Como funciona a clonagem',
    html: '<p>Copia mensagens e mídias de uma origem (conversa, grupo, canal ou a conta inteira) para um destino.</p><p>No modo demonstração o progresso é simulado. Com o adapter MTProto real, a mesma tarefa baixa o histórico da origem e reenvia no destino — por isso contas grandes demoram e a clonagem pede confirmação antes de começar.</p>',
  },
  bots: {
    titulo: 'Cadastrar um bot',
    html: '<p>1) Fale com o <b>@BotFather</b> no Telegram e crie o bot com <b>/newbot</b>.<br>2) Copie o <b>token</b> que ele entrega.<br>3) Cole aqui e clique em <b>Testar</b>.</p><p>O EliDisk valida o token (getMe), pode enviar uma mensagem de teste para o chat padrão e registra os comandos com <b>setMyCommands</b> (botão Comandos).</p><p>O token fica salvo cifrado (DPAPI) e nunca é exibido inteiro de volta.</p>',
  },
  drive: {
    titulo: 'Google Drive → Telegram',
    html: '<p>O EliDisk usa o <b>rclone</b> para navegar no seu Google Drive e copiar arquivos/pastas para o índice do Telegram.</p><p>Configure uma vez o remote do tipo <b>drive</b> (botão <i>Abrir rclone config</i> — é o assistente oficial do rclone, com login do Google). Depois escolha o remote, liste a pasta e copie.</p><p>A cópia baixa para um cache temporário, importa para o índice e limpa o cache. Arquivos grandes podem demorar.</p>',
  },
  'drive-transferir': {
    titulo: 'Transferir entre drives',
    html: '<p>Move arquivos entre <b>remotes do rclone</b> (Google Drive, OneDrive, Dropbox, S3, etc.) sem passar pelo Telegram.</p><p>Escolha o remote e o caminho de <b>origem</b> e de <b>destino</b>; deixe o caminho vazio para usar a raiz. Marque <b>Mover</b> para remover da origem em vez de copiar.</p><p>Quando origem e destino são do mesmo provedor, o rclone faz a cópia <b>server-side</b> (rápida, sem baixar). Provedores diferentes transmitem pelo PC. Para outros remotes, use <i>Abrir rclone config</i>.</p>',
  },
  mcp: {
    titulo: 'Servidor MCP',
    html: '<p>O EliDisk inclui um servidor <b>MCP (stdio)</b> completo: arquivos, contas, bots, clonagem, Google Drive, montagem, logs e diagnóstico ficam acessíveis para agentes de IA (OpenCode, Claude Desktop etc.).</p><p>Copie o JSON acima e adicione em <b>mcpServers</b> na configuração do agente. O comando abre o EliDisk em modo servidor, sem janela.</p><p>Desligue em Opções se não for usar.</p>',
  },
  cache: {
    titulo: 'Cache local (rclone)',
    html: '<p>Guarda cópias dos arquivos abertos recentemente para eles reabrirem rápido, sem baixar de novo.</p><p>Mudança neste valor vale na <b>próxima montagem</b> da unidade. Não confunda com o “cache de carregamento” logo abaixo (prévias de miniatura, máx. 1 GB).</p>',
  },
  previas: {
    titulo: 'Cache de carregamento (prévias)',
    html: '<p>Guarda só o <b>começo de cada arquivo</b> (o que o Windows usa para miniaturas, ícones e propriedades), para as pastas abrirem rápido sem baixar os arquivos inteiros. Ao abrir uma pasta, o EliDisk já busca as prévias dela sozinho. Limite: 1 GB, com descarte dos mais antigos.</p><p>Limpar não perde nada: tudo é reconstruído ao abrir as pastas. O volume em uso aparece abaixo.</p>',
  },
  miniaturas: {
    titulo: 'Ícones e miniaturas',
    html: '<p>Prepara aos poucos, em segundo plano e sem atrapalhar, os ícones de programas e as miniaturas de fotos, vídeos, PDF, livros e documentos de toda a unidade.</p><p>O Windows guarda o resultado, então as pastas já abrem prontas — até depois de reiniciar. A pasta que você está vendo passa na frente da fila.</p>',
  },
  'login-sem-celular': {
    titulo: 'Entrar sem celular por perto',
    html: '<p>Se o <b>Telegram Desktop já está conectado neste PC</b>, você não precisa de câmera: na aba Telefone, informe seu número — o código de login chega na conversa com o Telegram <b>no próprio Desktop</b> (ou em outro aparelho já conectado). Copie o código e cole na tela seguinte.</p><p>Sem nenhum aparelho/sessão já conectada, não há como entrar: o Telegram exige provar a posse da conta com um código (chega em um cliente já conectado) ou com QR lido por um celular já conectado. É uma proteção da sua conta, não do EliDisk.</p><p>Depois do primeiro login, a sessão fica salva e os próximos acessos são automáticos.</p>',
  },
  'codigo-colar': {
    titulo: 'Colar o código copiado',
    html: '<p>Copiou a mensagem de código do Telegram Desktop (ou de outro lugar)? Clique em <b>Colar código copiado</b>: o EliDisk lê a área de transferência <b>só nesse momento</b>, extrai os números do código e preenche o campo para você conferir.</p><p>Nada é lido da área de transferência sem o seu clique.</p>',
  },
  'qr-sem-celular': {
    titulo: 'QR Code neste PC',
    html: '<p>O QR Code precisa ser lido pela <b>câmera de um celular</b> com o Telegram já conectado (Configurações → Dispositivos → Conectar dispositivo). Não dá para “escanear” a própria tela com o mesmo aparelho sem câmera.</p><p>Se o Telegram está só neste PC, use a aba <b>Telefone</b>: o código chega no Telegram Desktop daqui mesmo.</p>',
  },
  'unidade-geral': {
    titulo: 'A unidade EliDisk',
    html: '<p>É a letra de unidade (ex.: <b>X:</b>) onde seus arquivos do Telegram aparecem no Windows, como um HD comum.</p><p><b>Montar</b> conecta pelo rclone+WinFsp (modo completo) ou pelo WebDAV nativo (limitado a 50 MB/arquivo). <b>Abrir no Explorador</b> abre a letra no Explorer. <b>Desmontar</b> encerra a letra sem apagar nada.</p>',
  },
  'unidade-letra': {
    titulo: 'Letra da unidade',
    html: '<p>Escolha uma letra <b>livre</b> (C–Z). A escolhida fica salva como padrão para as próximas montagens.</p><p>Com a unidade montada, a letra fica travada — desmonte para trocar.</p>',
  },
  transferencias: {
    titulo: 'Transferências',
    html: '<p>Agora os envios e downloads usam o <b>MTProto real</b>, em partes de 512 KB, com barra de progresso, velocidade e botão <b>Cancelar</b>.</p><p>Ao cancelar (ou se a conexão cair), o EliDisk mantém o arquivo <b>.part</b> do download e o diário de partes do envio: ao tentar de novo, continua de onde parou. Limites de velocidade do Telegram (FloodWait) são respeitados automaticamente.</p>',
  },
  winfsp: {
    titulo: 'Por que instalar o WinFsp?',
    html: '<p>O cliente WebDAV nativo do Windows não aceita arquivos grandes: <b>acima de 50 MB a cópia falha</b>.</p><p>Com WinFsp + rclone (modo completo), a letra se comporta como um disco de verdade, sem esse limite. O instalador já vem no pacote do EliDisk — o Windows pede permissão (UAC) ao instalar.</p>',
  },
  'sync-geral': {
    titulo: 'Sincronizar',
    html: '<p>Traz para a unidade os arquivos que você já tem no Telegram, organizados por conversa e por tipo — sem reenviar nada e sem ocupar espaço extra na nuvem.</p><p>As pastas que você cria na unidade viram canais privados: veja a ajuda em <b>Pastas = canais privados</b>.</p>',
  },
  'ferramentas-geral': {
    titulo: 'Ferramentas',
    html: '<p>Recursos extras do EliDisk: <b>Contas</b> (várias contas do Telegram), <b>Clonagem</b> (copiar conversas/canais), <b>Bots</b> (Bot API), <b>Google Drive</b> (via rclone) e <b>MCP</b> (controle por agentes de IA).</p><p>Cada cartão tem um “?” com a explicação completa.</p>',
  },
  'opcoes-geral': {
    titulo: 'Opções',
    html: '<p>Preferências salvas neste computador: montagem automática, iniciar com o Windows (minimizado na bandeja), caches, nível do registro e MCP.</p><p>Mudanças de cache valem na próxima montagem da unidade.</p>',
  },
  'registro-tela': {
    titulo: 'Registro',
    html: '<p>Log inteligente com níveis (erro, aviso, ok, info) e áreas (Telegram, montagem, sync, bots, Drive…).</p><p>Use os filtros para achar erros rápido, <b>Exportar</b> para guardar o arquivo completo e <b>Diagnóstico</b> para testar WinFsp, rclone, WebView2, rede e a pasta de dados.</p><p>Os mesmos avisos aparecem no <b>sininho</b> da barra lateral.</p>',
  },
  sobre: {
    titulo: 'Sobre o EliDisk',
    html: '<p>Versão, componentes detectados (WinFsp, rclone, WebView2), caminhos dos dados/índice/registro e links úteis (rclone, WinFsp, Bot API, MCP, my.telegram.org).</p>',
  },
  'duas-etapas': {
    titulo: 'Verificação em duas etapas',
    html: '<p>Sua conta do Telegram tem senha de nuvem além do código por mensagem. Digite-a para concluir o login.</p><p>Após várias tentativas erradas, o Telegram bloqueia por alguns minutos — sem pressa.</p>',
  },
  reconexao: {
    titulo: 'Entrando de novo',
    html: '<p>O EliDisk achou um login salvo e está reconectando sozinho — <b>não precisa escanear QR nem digitar código</b>.</p><p>Sem rede, ele tenta de novo sozinho quando a conexão voltar. “Entrar com outra conta” abandona a sessão salva deste PC.</p>',
  },
  'conta-dados': {
    titulo: 'Conta e dados',
    html: '<p>Os arquivos ficam no seu canal privado <b>EliDisk</b> no Telegram. O índice (nomes e pastas) também é salvo lá, fixado — é ele que faz a unidade aparecer igual em outro computador.</p><p><b>Salvar índice no Telegram agora</b> força esse backup. <b>Sair da conta</b> desmonta a unidade e apaga a sessão salva só deste PC (os arquivos continuam no Telegram).</p>',
  },
  'registro-opcoes': {
    titulo: 'Registro e MCP',
    html: '<p><b>Nível do registro</b>: mínimo de severidade exibido na tela Registro (o arquivo guarda tudo, com rotação de 1 MB).</p><p><b>Servidor MCP</b>: libera o EliDisk como servidor MCP por linha de comando (--mcp) para agentes de IA. Detalhes na aba Ferramentas → MCP.</p>',
  },
  'bots-token': {
    titulo: 'Token do bot',
    html: '<p>Chave que o <b>@BotFather</b> entrega ao criar o bot (formato 123456:ABC…). Quem tem o token controla o bot.</p><p>Fica salvo cifrado (DPAPI) e nunca é exibido inteiro de volta. Ao editar um bot, deixar vazio mantém o token atual.</p>',
  },
  'conta-api': {
    titulo: 'api_id e api_hash (MTProto real)',
    html: '<p>Credenciais da <b>sua</b> aplicação em <b>my.telegram.org → Apps</b>, necessárias para o login real via MTProto.</p><p>Ficam salvas só neste computador, cifradas com o DPAPI do Windows. Sem elas, o EliDisk roda em modo demonstração local.</p>',
  },
};
document.addEventListener('click', (e) => {
  const b = e.target.closest('[data-ajuda]');
  if (!b) return;
  e.preventDefault();
  esconderAjudaPop();
  const a = AJUDAS[b.dataset.ajuda];
  if (a) janelaInfo(a.titulo, a.html);
});

// Passe o mouse no "?" -> popover de ajuda do DS (sem precisar clicar).
const ajudaPop = document.createElement('div');
ajudaPop.className = 'ajudaPop oculto';
ajudaPop.id = 'ajuda-contextual';
ajudaPop.setAttribute('role', 'tooltip');
ajudaPop.innerHTML = '<div class="ajudaPopTitulo"></div><div class="ajudaPopCorpo"></div>';
document.body.appendChild(ajudaPop);
let ajudaTimer = null;
let ajudaHideTimer = null;
let ajudaAtual = null;
function limparDescricaoAjuda(btn) {
  if (!btn) return;
  const ids = (btn.getAttribute('aria-describedby') || '').split(/\s+/).filter((id) => id && id !== ajudaPop.id);
  if (ids.length) btn.setAttribute('aria-describedby', ids.join(' '));
  else btn.removeAttribute('aria-describedby');
}
function mostrarAjudaPop(btn) {
  if (janelaEstado) return; // modal aberto: popover nunca por cima dele
  const a = AJUDAS[btn.dataset.ajuda];
  if (!a) return;
  if (ajudaAtual && ajudaAtual !== btn) limparDescricaoAjuda(ajudaAtual);
  ajudaPop.querySelector('.ajudaPopTitulo').textContent = a.titulo;
  ajudaPop.querySelector('.ajudaPopCorpo').innerHTML = a.html;
  const ids = new Set((btn.getAttribute('aria-describedby') || '').split(/\s+/).filter(Boolean));
  ids.add(ajudaPop.id);
  btn.setAttribute('aria-describedby', [...ids].join(' '));
  ajudaAtual = btn;
  ajudaPop.classList.remove('oculto');
  const r = btn.getBoundingClientRect();
  const pw = ajudaPop.offsetWidth;
  const ph = ajudaPop.offsetHeight;
  const x = Math.min(Math.max(8, r.left), Math.max(8, window.innerWidth - pw - 8));
  let y = r.bottom + 8;
  if (y + ph > window.innerHeight - 8) y = Math.max(8, r.top - ph - 8);
  ajudaPop.style.left = x + 'px';
  ajudaPop.style.top = y + 'px';
}
function esconderAjudaPop() {
  clearTimeout(ajudaTimer);
  limparDescricaoAjuda(ajudaAtual);
  ajudaPop.classList.add('oculto');
  ajudaAtual = null;
}
function agendarAjuda(btn) {
  clearTimeout(ajudaHideTimer);
  clearTimeout(ajudaTimer);
  ajudaTimer = setTimeout(() => mostrarAjudaPop(btn), 250);
}
function agendarEsconderAjuda() {
  clearTimeout(ajudaTimer);
  ajudaHideTimer = setTimeout(esconderAjudaPop, 180);
}
document.addEventListener('mouseover', (e) => {
  if (janelaEstado) return;
  const b = e.target.closest && e.target.closest('[data-ajuda]');
  if (!b) return;
  if (ajudaAtual === b) clearTimeout(ajudaHideTimer);
  else agendarAjuda(b);
});
document.addEventListener('mouseout', (e) => {
  const b = e.target.closest && e.target.closest('[data-ajuda]');
  if (!b) return;
  const rt = e.relatedTarget;
  if (rt && (b.contains(rt) || ajudaPop.contains(rt))) return;
  agendarEsconderAjuda();
});
ajudaPop.addEventListener('mouseenter', () => clearTimeout(ajudaHideTimer));
ajudaPop.addEventListener('mouseleave', agendarEsconderAjuda);
document.addEventListener('focusin', (e) => {
  const b = e.target.closest && e.target.closest('[data-ajuda]');
  if (b) agendarAjuda(b);
});
document.addEventListener('focusout', (e) => {
  const b = e.target.closest && e.target.closest('[data-ajuda]');
  if (!b || (e.relatedTarget && b.contains(e.relatedTarget))) return;
  agendarEsconderAjuda();
});

// ---------- avisos da bandeja (janelas do DS, nunca diálogos nativos) ----------
window.__mostrarAvisoBandeja = async () => {
  window.__logJs('__mostrarAvisoBandeja inicio');
  const r = await confirmar({
    titulo: 'O EliDisk continua na bandeja',
    texto: 'Ao fechar a janela, o EliDisk continua rodando aqui na bandeja — a unidade segue montada e as sincronizações continuam.',
    detalhe: 'Para reabrir: clique no ícone da bandeja. Para sair de verdade: ícone da bandeja → Sair.',
    confirmarTexto: 'Continuar na bandeja',
  });
  window.__logJs('__mostrarAvisoBandeja resolveu=' + r);
  // Confirmou ou fechou no X: o aviso já foi dado — esconde de vez.
  api.ocultarJanela();
};
window.__confirmarSaida = async () => {
  const ok = await confirmar({
    titulo: 'Envio em andamento',
    texto: 'Há arquivos sendo enviados ou recebidos do Telegram. Se sair agora, eles serão retomados na próxima vez que a unidade for montada.',
    confirmarTexto: 'Sair mesmo assim',
    perigo: true,
  });
  if (ok) api.sairApp();
};
window.__avisoTray = (msg) => janelaInfo('EliDisk', `<p>${esc(msg)}</p>`);

// ---------- sininho inteligente ----------
function vistosMs() { return Number(lsGet('elidisk.avisosVistos') || 0); }
function avisosServidor() { return (estado && estado.avisos) || []; }
function contarNaoLidos() {
  const v = vistosMs();
  const srv = avisosServidor().filter((a) => a.quando > v).length;
  const loc = notifsLocais.filter((n) => !n.lida && (n.nivel === 'erro' || n.nivel === 'aviso')).length;
  return srv + loc;
}
function renderSino() {
  const badge = $('sinoBadge');
  if (!badge) return;
  const n = contarNaoLidos();
  badge.textContent = n > 99 ? '99+' : String(n);
  badge.classList.toggle('oculto', n === 0);
}
let notifFiltro = 'todas';
let notificacoesEstado = null;
const AREA_ROTULO = { app: 'Aplicativo', telegram: 'Telegram', montagem: 'Montagem', sync: 'Sincronização', bots: 'Bots', drive: 'Google Drive', clone: 'Clonagem', mcp: 'MCP' };
function renderNotificacoes() {
  const lista = $('listaNotificacoes');
  if (!lista) return;
  const v = vistosMs();
  const itens = [
    ...avisosServidor().map((a) => ({ ...a, nova: a.quando > v })),
    ...notifsLocais.map((n) => ({ ...n, nova: !n.lida })),
  ].filter((a) => notifFiltro === 'todas' || a.nivel === notifFiltro)
   .sort((a, b) => b.quando - a.quando).slice(0, 60);
  lista.innerHTML = '';
  if (!itens.length) { lista.replaceChildren(renderVazioEstado('notificacoes', 'Nenhuma notificação', 'Todas as notificações aparecem aqui quando houver algo novo.')); return; }

  // Agrupar por dia
  const grupos = new Map();
  const hoje = new Date(); hoje.setHours(0,0,0,0);
  const ontem = new Date(hoje); ontem.setDate(ontem.getDate() - 1);
  for (const a of itens) {
    const d = new Date(a.quando);
    d.setHours(0,0,0,0);
    const key = d.getTime();
    if (!grupos.has(key)) grupos.set(key, { data: d, itens: [] });
    grupos.get(key).itens.push(a);
  }

  const ico = { ok: '✓', erro: '!', aviso: '!', info: 'i' };
  for (const [, grupo] of grupos) {
    // Cabeçalho do dia (sticky)
    const header = document.createElement('div');
    header.className = 'notifDia';
    let label;
    if (grupo.data.getTime() === hoje.getTime()) label = 'Hoje';
    else if (grupo.data.getTime() === ontem.getTime()) label = 'Ontem';
    else label = grupo.data.toLocaleDateString('pt-BR', { weekday: 'long', day: 'numeric', month: 'long' });
    header.textContent = label.charAt(0).toUpperCase() + label.slice(1);
    lista.appendChild(header);

    for (const a of grupo.itens) {
      const b = document.createElement('button');
      b.className = 'notifItem ' + a.nivel + (a.nova ? ' nova' : '');
      b.innerHTML = '<span class="notifIco"></span><span class="notifCorpo"><span class="notifMsg"></span><span class="notifMeta"></span></span>';
      b.querySelector('.notifIco').textContent = ico[a.nivel] || 'i';
      b.querySelector('.notifMsg').textContent = a.mensagem;
      b.querySelector('.notifMeta').textContent = `${AREA_ROTULO[a.area] || a.area || 'EliDisk'} · ${a.quando ? new Date(a.quando).toLocaleTimeString('pt-BR', { hour: '2-digit', minute: '2-digit' }) : ''}`;
      b.onclick = () => { fecharNotificacoes(false); irParaAreaNotificacao(a.area); $('main').focus(); };
      lista.appendChild(b);
    }
  }
}
function irParaAreaNotificacao(area) {
  const ferr = { bots: 'bots', drive: 'drive', clone: 'clone', mcp: 'mcp' };
  if (ferr[area]) { irParaTela('ferramentas'); mostrarFerramenta(ferr[area]); return; }
  const mapa = { montagem: 'unidade', sync: 'sync', telegram: 'unidade', app: 'registro' };
  irParaTela(mapa[area] || 'unidade');
}
function fecharNotificacoes(restaurarFoco = true) {
  const est = notificacoesEstado;
  notificacoesEstado = null;
  if (est) document.removeEventListener('keydown', est.tecla, true);
  $('fundoNotificacoes').classList.add('oculto');
  $('btSino').setAttribute('aria-expanded', 'false');
  $('btSino').setAttribute('aria-label', 'Abrir notificações');
  if (!restaurarFoco) return;
  const alvo = est?.invoker;
  if (alvo?.isConnected && alvo.getClientRects().length) alvo.focus();
  else $('btSino').focus();
}
function abrirNotificacoes() {
  if (notificacoesEstado || janelaEstado || $('midiaModal')) return;
  renderNotificacoes();
  const fundo = $('fundoNotificacoes');
  const painel = fundo.querySelector('[role="dialog"]');
  const tecla = (e) => {
    if (e.key === 'Escape') { e.preventDefault(); fecharNotificacoes(); return; }
    manterFocoNoConteiner(e, painel);
  };
  notificacoesEstado = { invoker: document.activeElement, tecla };
  fundo.classList.remove('oculto');
  $('btSino').setAttribute('aria-expanded', 'true');
  $('btSino').setAttribute('aria-label', 'Fechar notificações');
  document.addEventListener('keydown', tecla, true);
  $('btFecharNotificacoes').focus();
}
$('btSino').onclick = abrirNotificacoes;
$('btFecharNotificacoes').onclick = () => fecharNotificacoes();
$('fundoNotificacoes').addEventListener('click', (e) => { if (e.target === $('fundoNotificacoes')) fecharNotificacoes(); });
$('btMarcarLidas').onclick = () => {
  lsSet('elidisk.avisosVistos', String(Date.now()));
  notifsLocais.forEach((n) => (n.lida = true));
  renderSino(); renderNotificacoes();
  toast('Notificações marcadas como lidas.', 'ok');
};
document.querySelectorAll('#notifFiltros .chip').forEach((c) => c.addEventListener('click', () => {
  notifFiltro = c.dataset.nf;
  document.querySelectorAll('#notifFiltros .chip').forEach((x) => {
    const ativa = x === c;
    x.classList.toggle('ativo', ativa);
    x.setAttribute('aria-pressed', String(ativa));
  });
  renderNotificacoes();
}));

// ---------- alertas importantes (topo) ----------
const alertasFechados = new Set();
let alertasAssin = '';
function renderAlertas(s) {
  const caixa = $('alertasTopo');
  if (!caixa) return;
  const logado = s.status === 'conectado' || s.status === 'montado';
  const itens = [];
  if (logado && s.semRede) itens.push({ chave: 'semRede', tipo: 'erro', ico: '!', titulo: 'Sem conexão com o Telegram', texto: 'O EliDisk tenta de novo sozinho assim que a rede voltar; seus arquivos continuam visíveis.' });
  if (logado && !s.winfsp && telaAtual !== 'unidade') itens.push({ chave: 'winfsp', tipo: 'aviso', ico: '!', titulo: 'WinFsp não instalado', texto: 'A unidade fica limitada a arquivos de até 50 MB. O instalador já vem com o EliDisk.', acao: 'instalarWinfsp', acaoTexto: 'Instalar WinFsp' });
  if (logado && s.drive && s.drive.rcloneOk === false) itens.push({ chave: 'rclone', tipo: 'aviso', ico: '!', titulo: 'rclone não encontrado', texto: 'Sem o rclone, a montagem completa e o Google Drive ficam indisponíveis (o pacote já inclui o rclone.exe).', acao: 'abrirDrive', acaoTexto: 'Verificar' });
  const visiveis = itens.filter((i) => !alertasFechados.has(i.chave));
  const assin = JSON.stringify(visiveis.map((i) => i.chave + i.tipo));
  if (assin === alertasAssin) return;
  alertasAssin = assin;
  caixa.innerHTML = '';
  for (const i of visiveis) {
    const el = document.createElement('div');
    el.className = 'alertaTopo ' + i.tipo;
    el.innerHTML = '<span class="alertaIco"></span><span class="alertaTexto"><b></b> <span></span></span>';
    el.querySelector('.alertaIco').textContent = i.ico;
    el.querySelector('b').textContent = i.titulo + '.';
    el.querySelector('.alertaTexto span').textContent = i.texto;
    if (i.acao) { const b = document.createElement('button'); b.className = 'btn prim sm'; b.textContent = i.acaoTexto; b.dataset.acao = i.acao; el.appendChild(b); }
    const x = document.createElement('button');
    x.className = 'alertaFechar'; x.textContent = '×'; x.title = 'Dispensar por enquanto'; x.dataset.fechar = i.chave;
    el.appendChild(x);
    caixa.appendChild(el);
  }
}
$('alertasTopo').addEventListener('click', (e) => {
  const fechar = e.target.closest('[data-fechar]');
  if (fechar) { alertasFechados.add(fechar.dataset.fechar); alertasAssin = ''; if (estado) renderAlertas(estado); return; }
  const acao = e.target.closest('[data-acao]');
  if (!acao) return;
  if (acao.dataset.acao === 'instalarWinfsp') instalarWinfspUI();
  if (acao.dataset.acao === 'abrirDrive') { irParaTela('ferramentas'); mostrarFerramenta('drive'); }
});

function mostrar(id) {
  for (const s of document.querySelectorAll('.tela')) s.classList.toggle('oculto', s.id !== id);
}

// ---------- estado principal ----------
function render(s) {
  estado = s;
  const logado = s.status === 'conectado' || s.status === 'montado';
  document.body.classList.toggle('loginMode', !logado);
  const vs = $('versaoSidebar');
  if (vs) vs.textContent = s.versao ? 'v' + s.versao : '';
  renderSino();
  renderAlertas(s);
  if (document.visibilityState === 'visible') renderStatusBar(s);
  document.querySelector('nav').classList.toggle('oculto', !logado);
  $('usuario').innerHTML = s.user ? 'Conectado como<br><b></b>' : '';
  if (s.user) $('usuario').querySelector('b').textContent = s.user.name || s.user.phone;
  $('contextStats').innerHTML = `${(s.stats?.files || 0).toLocaleString('pt-BR')} ARQUIVOS <i></i> ${(s.stats?.dirs || 0).toLocaleString('pt-BR')} PASTAS`;
  $('contextDriveStatus').textContent = s.mounted ? 'UNIDADE MONTADA' : logado ? 'PRONTA PARA MONTAR' : 'AGUARDANDO LOGIN';
  $('contextDriveLetter').textContent = s.mounted ? `Unidade ${s.mounted.letter}: · ${s.mounted.mode === 'rclone' ? 'modo completo' : 'modo nativo'}` : logado ? `Letra ${s.letter || 'X'}: · arquivos no Telegram` : 'Conecte sua conta do Telegram';
  $('contextLed').classList.toggle('on', !!s.mounted);
  $('topMontar').classList.toggle('montada', !!s.mounted);
  $('topMontar').setAttribute('aria-label', s.mounted ? 'Abrir unidade EliDisk' : 'Montar unidade EliDisk');

  $('semChave').classList.toggle('oculto', !!s.hasApi);
  if (!logado) {
    mostrar('telaLogin');
    const reconectando = s.status === 'reconectando';
    $('passoReconectando').classList.toggle('oculto', !reconectando);
    $('dicaReconectando').textContent = s.semRede ? 'Sem internet ou o Telegram não respondeu. Tentando de novo sozinho... (o login continua salvo)' : 'Usando o login salvo. Não precisa escanear de novo.';
    const inicio = s.status === 'desconectado' || s.status === 'aguardando-qr';
    $('abas').classList.toggle('oculto', !inicio);
    $('passoQr').classList.toggle('oculto', !(inicio && aba === 'qr'));
    $('passoTel').classList.toggle('oculto', !(inicio && aba === 'tel'));
    $('passoCod').classList.toggle('oculto', s.status !== 'aguardando-codigo');
    $('passoSenha').classList.toggle('oculto', s.status !== 'aguardando-senha');
    atualizarEstadoAbas('.aba[data-aba]', 'aba', aba);
    if (s.qr) { $('qrImg').src = s.qr.dataUrl; $('qrImg').classList.remove('semQr'); $('qrCarregando').classList.add('oculto'); }
    else { $('qrImg').src = 'data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7'; $('qrImg').classList.add('semQr'); $('qrCarregando').classList.remove('oculto'); }
    if (s.hasApi && aba === 'qr' && s.status === 'desconectado' && !qrPedido) { qrPedido = true; api.qrIniciar(); }
    if (s.status === 'aguardando-qr') qrPedido = true;
  } else {
    qrPedido = false;
    const mapa = {
      unidade: 'telaUnidade', arquivos: 'telaArquivos', sync: 'telaSync',
      ferramentas: 'telaFerramentas', opcoes: 'telaOpcoes', registro: 'telaRegistro', sobre: 'telaSobre',
    };
    mostrar(mapa[telaAtual] || 'telaUnidade');
    renderSync(s.sync);
  }

  // painel da unidade
  const m = s.mounted;
  $('disco').classList.toggle('montado', !!m);
  $('discoTitulo').textContent = m ? `EliDisk (${m.letter}:)` : 'EliDisk';
  $('discoSub').textContent = m ? 'Montado — abra pelo Explorador de Arquivos como um HD comum' : (logado ? 'Pronto para montar' : 'Desconectado');
  $('discoUso').textContent = `${fmt(s.stats.bytes)} usados · espaço ilimitado`;
  $('btMontar').classList.toggle('oculto', !!m);
  $('btAbrir').classList.toggle('oculto', !m);
  $('btDesmontar').classList.toggle('oculto', !m);
  $('letra').disabled = !!m;
  const sel = $('letra');
  const letras = [...new Set([...(m ? [m.letter] : []), ...s.freeLetters])].sort();
  const atual = m ? m.letter : (sel.value || s.letter);
  if (sel.dataset.l !== letras.join()) {
    sel.innerHTML = letras.map((L) => `<option value="${L}">${L}:</option>`).join('');
    sel.dataset.l = letras.join();
  }
  sel.value = letras.includes(atual) ? atual : (letras.includes(s.letter) ? s.letter : letras[letras.length - 1] || '');
  $('nArq').textContent = s.stats.files.toLocaleString('pt-BR');
  $('nPastas').textContent = s.stats.dirs.toLocaleString('pt-BR');
  $('nUso').textContent = fmt(s.stats.bytes);
  $('nModo').textContent = m ? (m.mode === 'rclone' ? 'Completo' : 'Nativo') : '—';
  $('avisoWinfsp').classList.toggle('oculto', s.winfsp);
  if (s.channel) $('nomeCanal').textContent = s.channel.title;
  const mi = s.miniaturas;
  $('infoMiniaturas').textContent = !mi || !mi.ligado ? 'Desligado.' : !s.mounted ? 'Começa quando a unidade estiver montada.'
    : mi.total ? `${mi.feitos.toLocaleString('pt-BR')} de ${mi.total.toLocaleString('pt-BR')} prontos${mi.rodando ? ' — preparando...' : mi.feitos >= mi.total ? ' ✓' : ''}` : (mi.ativo ? 'Começando...' : '');
  $('infoPrevias').textContent = s.previas ? `Em uso: ${fmt(s.previas.bytes)} (${s.previas.arquivos.toLocaleString('pt-BR')} prévias)` : '';

  const at = $('atividade');
  const atividadeScrollTop = at.scrollTop;
  const detalhesAbertos = new Set(Array.from(at.querySelectorAll('.transfItem.detalhado'), (item) => item.dataset.transferId));
  const internos = new Set();
  for (const j of (s.transferenciasContas || [])) {
    if (j.idDownload) internos.add(j.idDownload);
    if (j.idUpload) internos.add(j.idUpload);
  }
  const trs = (s.transferencias || []).filter((t) => !internos.has(t.id));
  const ats = s.activity || [];
  // Notifica conclusão de transferências (evita duplicados).
  for (const t of trs) {
    if ((t.status === 'concluida' || t.status === 'erro') && !transferenciasNotificadas.has(t.id)) {
      transferenciasNotificadas.add(t.id);
      if (t.status === 'concluida') {
        toast(`${t.direcao === 'enviar' ? 'Enviado' : 'Baixado'}: ${t.nome}`, 'ok');
      } else {
        const msg = `Falha em ${t.nome}: ${t.mensagem}`;
        const ehFloodWait = /aguard(ar|e)|floodwait|segundos?|tente de novo/i.test(t.mensagem);
        if (ehFloodWait) {
          toast(msg, 'erro', {
            acao: 'retry',
            label: 'Tentar de novo',
            fn: () => reiniciarTransferencia(t)
          });
        } else {
          toast(msg, 'erro');
        }
      }
    }
  }
  // Limpa rastreador de IDs que não estão mais na lista (ex.: usuário limpou).
  for (const id of transferenciasNotificadas) {
    if (!trs.some((t) => t.id === id)) transferenciasNotificadas.delete(id);
  }
  if (!trs.length && !ats.length) {
    at.innerHTML = '<div class="transfVazio"><svg class="transfVazioIco" aria-hidden="true" focusable="false" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M8 4v13"/><path d="m4 13 4 4 4-4"/><path d="M16 20V7"/><path d="m12 11 4-4 4 4"/></svg><span><b>Fila de transferências vazia</b><small>Envios e recebimentos ativos aparecem aqui.</small></span><span class="transfFilaBadge">Pronta</span></div>';
  } else {
    at.innerHTML = '';
    for (const t of trs) {
      const pct = t.total ? Math.min(100, (t.feito / t.total) * 100) : t.status === 'concluida' ? 100 : 0;
      const direcaoEnviar = t.direcao === 'enviar';
      // Calcula ETA
      let etaTxt = '';
      if (t.status === 'rodando' && t.velocidadeBps && t.total > t.feito) {
        const seg = Math.ceil((t.total - t.feito) / t.velocidadeBps);
        const m = Math.floor(seg / 60);
        const s = seg % 60;
        etaTxt = m > 0 ? `${m}min ${s}s` : `${s}s`;
      }

      const el = document.createElement('div');
      const isPaused = t.status === 'pausada' || t.mensagem?.includes('pausad');
      const statusClass = isPaused ? 'pausada' : (['rodando', 'concluida', 'cancelada', 'erro'].includes(t.status) ? t.status : 'rodando');
      const statusLabel = isPaused ? 'Pausada' : ({ rodando: 'Em andamento', concluida: 'Concluída', cancelada: 'Cancelada', erro: 'Falhou' }[statusClass] || 'Aguardando');
      el.className = 'transfItem st-' + statusClass + (isPaused ? ' transfPaused' : '');
      el.dataset.transferId = t.id;

      // Progresso de chunk/parte se disponível
      const chunkInfo = (t.chunkAtual && t.chunkTotal) ? `<span class="transfDetalheItem"><span class="transfDetalheLabel">Parte:</span> ${esc(t.chunkAtual)} / ${esc(t.chunkTotal)}</span>` : '';
      const arquivoAtual = t.arquivoAtual && t.arquivoAtual !== t.nome ? `<span class="transfDetalheItem"><span class="transfDetalheLabel">Arquivo:</span> ${esc(t.arquivoAtual)}</span>` : '';
      const velocidade = t.velocidadeBps ? `<span class="transfSpeedIndicator ${direcaoEnviar ? 'upload' : 'download'}"><span class="dot"></span> ${fmt(t.velocidadeBps)}/s</span>` : '';
      const eta = etaTxt ? `<span class="transfEta" title="Tempo estimado">~ ${etaTxt}</span>` : '';
      const volume = t.total ? `${fmt(t.feito || 0)} / ${fmt(t.total)}` : `${fmt(t.feito || 0)} transferidos`;
      const direcaoIcone = direcaoEnviar
        ? '<svg aria-hidden="true" focusable="false" class="ico" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 19V5"/><path d="m5 12 7-7 7 7"/></svg>'
        : '<svg aria-hidden="true" focusable="false" class="ico" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 5v14"/><path d="m5 12 7 7 7-7"/></svg>';

      el.innerHTML = `
        <span class="transfTipo ${t.direcao === 'enviar' ? 'enviando' : 'baixando'}">
          ${direcaoIcone}<span>${direcaoEnviar ? 'Saída' : 'Entrada'}</span>
        </span>
        <div class="transfNome" title="${esc(t.caminhoVirtual || t.nome)}">
          <span class="transfNomeTexto">${esc(t.nome)}</span>
          <button type="button" class="btn ico ghost transfExpandir" aria-expanded="false" aria-label="Mostrar detalhes da transferência" title="Mostrar detalhes">
            <svg aria-hidden="true" focusable="false" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="m6 9 6 6 6-6"/></svg>
          </button>
        </div>
        <div class="transfMeta">
          <div class="transfBarra" role="progressbar" aria-label="Progresso da transferência" aria-valuemin="0" aria-valuemax="100" aria-valuenow="${Math.round(pct)}" aria-valuetext="${Math.round(pct)}% concluído"><div class="transfBarraFill" style="width:${pct.toFixed(1)}%"></div></div>
          <div class="transfMetaLinha">
            <span class="transfVolume"><strong>${Math.round(pct)}%</strong> ${volume}</span>
            <span class="transfEstado ${statusClass}">${statusLabel}</span>
            ${eta}
            ${velocidade}
          </div>
        </div>
        <div class="transfAcoes"></div>
        <div class="transfDetalhe" hidden>
          ${chunkInfo}
          ${arquivoAtual}
          <span class="transfDetalheItem"><span class="transfDetalheLabel">ID:</span> ${esc(t.id.slice(0,12))}…</span>
          <span class="transfDetalheItem"><span class="transfDetalheLabel">Iniciado:</span> ${t.iniciado_ms ? new Date(t.iniciado_ms).toLocaleTimeString('pt-BR') : '—'}</span>
        </div>
      `;

      // Detalhes usam um botão real para funcionar com teclado e leitor de tela.
      const expandir = el.querySelector('.transfExpandir');
      const detalhe = el.querySelector('.transfDetalhe');
      if (detalhesAbertos.has(t.id)) {
        expandir.setAttribute('aria-expanded', 'true');
        expandir.setAttribute('aria-label', 'Ocultar detalhes da transferência');
        expandir.title = 'Ocultar detalhes';
        detalhe.hidden = false;
        el.classList.add('detalhado');
      }
      expandir.onclick = () => {
        const aberto = expandir.getAttribute('aria-expanded') === 'true';
        expandir.setAttribute('aria-expanded', String(!aberto));
        expandir.setAttribute('aria-label', `${aberto ? 'Mostrar' : 'Ocultar'} detalhes da transferência`);
        expandir.title = aberto ? 'Mostrar detalhes' : 'Ocultar detalhes';
        detalhe.hidden = aberto;
        el.classList.toggle('detalhado', !aberto);
      };

      const ac = el.querySelector('.transfAcoes');
      // Mini-botões de ação (icon-only)
      const acoesMini = document.createElement('div');
      acoesMini.className = 'transfAcoesMini';
      if (t.status === 'rodando' || isPaused) {
        acoesMini.appendChild(criarBtn('', 'ghost ico', () => cancelarTransferencia(t.id), 'Cancelar transferência', 'cancel'));
        acoesMini.appendChild(criarBtn('', isPaused ? 'prim ico' : 'ghost ico',
          () => isPaused ? retomarTransferencia(t) : pausarTransferencia(t.id),
          isPaused ? 'Retomar' : 'Pausar', isPaused ? 'play' : 'pause'));
      } else if (t.retomavel) {
        acoesMini.appendChild(criarBtn('', 'prim ico', () => retomarTransferencia(t), 'Retomar', 'play'));
        acoesMini.appendChild(criarBtn('', 'ghost ico', () => reiniciarTransferencia(t), 'Reiniciar do início', 'restart'));
        acoesMini.appendChild(criarBtn('', 'danger ico', () => limparTransferencia(t.id), 'Remover da lista', 'delete'));
      } else {
        acoesMini.appendChild(criarBtn('', 'danger ico', () => limparTransferencia(t.id), 'Remover da lista', 'delete'));
      }
      ac.appendChild(acoesMini);

      if (t.status === 'erro' && t.mensagem) {
        const e = document.createElement('div');
        e.className = 'transfErro';
        e.textContent = t.mensagem;
        e.title = t.mensagem;
        el.appendChild(e);
      }
      at.appendChild(el);
    }
    for (const a of ats) {
      const pct = a.total ? Math.min(100, (a.done / a.total) * 100) : 0;
      const el = document.createElement('div');
      el.className = 'item';
      el.innerHTML = '<span class="tipo"></span><span class="nome"></span><span></span><div class="barra"><i></i></div>';
      el.children[0].textContent = a.type;
      el.children[1].textContent = a.name;
      el.children[2].textContent = a.total ? `${fmt(a.done)} / ${fmt(a.total)}` : fmt(a.done);
      el.querySelector('.barra i').style.width = pct.toFixed(1) + '%';
      at.appendChild(el);
    }
    at.scrollTop = atividadeScrollTop;
  }
  const log = $('log');
  if (telaAtual === 'registro' && !logFiltrado) {
    const fim = log.scrollTop + log.clientHeight >= log.scrollHeight - 10;
    log.textContent = s.log.join('\n');
    if (fim) log.scrollTop = log.scrollHeight;
  }

  if (logado) renderFerramentas(s);
}

// ---------- navegação ----------
function irParaTela(t) {
  telaAtual = t;
  selecionarAbaContexto(t === 'arquivos' ? 'arquivos' : 'conta');
  document.querySelectorAll('.nav').forEach((x) => {
    const ativa = x.dataset.tela === t;
    x.classList.toggle('ativo', ativa);
    if (ativa) x.setAttribute('aria-current', 'page');
    else x.removeAttribute('aria-current');
  });
  if (t === 'opcoes') carregarOpcoes();
  if (t === 'sync' && !conversas) carregarConversas();
  if (t === 'arquivos') carregarArquivos();
  if (t === 'ferramentas') carregarFerramenta(ferrAtual);
  if (t === 'registro') carregarLogs();
  if (t === 'sobre') carregarSobre();
  if (estado) render(estado);
}
document.querySelectorAll('.nav').forEach((b) => b.addEventListener('click', () => irParaTela(b.dataset.tela)));
$('topArquivos').onclick = () => irParaTela('arquivos');
$('topMontar').onclick = () => {
  if (estado?.mounted) $('btAbrir')?.click();
  else $('btMontar')?.click();
};
$('contextMontar').onclick = () => $('topMontar').click();
$('contextImportar').onclick = () => $('btImportar').click();
$('contextNovaPasta').onclick = () => $('btNovaPasta').click();
$('contextRaiz').onclick = () => { selecionarAbaContexto('arquivos'); irParaTela('arquivos'); carregarArquivos({ pasta: '/', busca: '', categoria: '', favoritos: false, lixeira: false }); };
$('contextFavoritos').onclick = () => { selecionarAbaContexto('arquivos'); irParaTela('arquivos'); carregarArquivos({ favoritos: true, lixeira: false, busca: '' }); };
$('contextLixeira').onclick = () => { selecionarAbaContexto('arquivos'); irParaTela('arquivos'); carregarArquivos({ lixeira: true, favoritos: false, busca: '' }); };
document.querySelectorAll('[data-context-screen]').forEach((b) => b.addEventListener('click', () => irParaTela(b.dataset.contextScreen)));

function selecionarAbaContexto(qual) {
  document.querySelectorAll('.contextTab').forEach((tab) => {
    const ativa = tab.dataset.contextTab === qual;
    tab.classList.toggle('ativo', ativa);
    tab.setAttribute('aria-selected', String(ativa));
    tab.tabIndex = ativa ? 0 : -1;
  });
  $('ctxPaneConta').classList.toggle('oculto', qual !== 'conta');
  $('ctxPaneArquivos').classList.toggle('oculto', qual !== 'arquivos');
}
document.querySelectorAll('.contextTab').forEach((b) => b.addEventListener('click', () => selecionarAbaContexto(b.dataset.contextTab)));
configurarNavegacaoAbas($('contextTabs'), '.contextTab', (tab) => selecionarAbaContexto(tab.dataset.contextTab));

$('lnkSobre').onclick = (e) => { e.preventDefault(); abrirSobreModal(); };
$('lnkTg').onclick = (e) => { e.preventDefault(); api.abrirLink('tg'); };
document.querySelectorAll('.link[data-url]').forEach((a) => a.addEventListener('click', (e) => { e.preventDefault(); api.abrirUrl(a.dataset.url); }));

// ---------- login ----------
function normalizaTelefone(p) {
  let s = String(p || '').trim();
  const temMais = s.startsWith('+') || s.startsWith('00');
  let d = s.replace(/[^0-9]/g, '');
  if (s.startsWith('00')) d = d.slice(2);
  if (!temMais) { d = d.replace(/^0+/, ''); if (d.length === 10 || d.length === 11) d = '55' + d; }
  if (d.startsWith('55')) {
    d = '55' + d.slice(2).replace(/^0+/, '');
    const resto = d.slice(2);
    if (resto.length !== 10 && resto.length !== 11) return null;
  }
  if (d.length < 8) return null;
  return '+' + d;
}

const previa = () => { const v = $('tel').value.trim(); const n = normalizaTelefone(v); $('telPrevia').textContent = v ? (n ? 'O código vai para: ' + n : 'Número incompleto: digite DDD + número.') : ''; };
$('tel').addEventListener('input', previa);
document.querySelectorAll('.aba[data-aba]').forEach((b) => b.addEventListener('click', (e) => {
  aba = b.dataset.aba;
  atualizarEstadoAbas('.aba[data-aba]', 'aba', aba);
  if (aba === 'tel') {
    api.qrCancelar();
    if (e.detail > 0) setTimeout(() => $('tel').focus(), 50);
  }
  else qrPedido = false;
  if (estado) render(estado);
}));
configurarNavegacaoAbas($('abas'), '.aba[data-aba]', (tab) => tab.click());
api.aoErro((m) => { toast(m, true); qrPedido = aba === 'qr'; setTimeout(() => { qrPedido = false; if (estado) render(estado); }, 5000); });
$('btCodigo').onclick = async () => {
  const r = await chamar($('btCodigo'), 'enviarCodigo', $('tel').value);
  if (r) { $('dicaCod').textContent = r.viaApp ? 'O código chegou na conversa "Telegram" — no Telegram Desktop deste PC, no celular ou em outro aparelho já conectado.' : 'O código foi enviado por SMS.'; setTimeout(() => $('cod').focus(), 50); }
};
$('btVoltarTel').onclick = () => { aba = 'tel'; render({ ...estado, status: 'desconectado' }); };
$('btColarCod').onclick = async () => {
  try {
    const txt = await navigator.clipboard.readText();
    const m = String(txt || '').match(/\d{4,8}/);
    if (!m) { toast('Não achei um código numérico na área de transferência. Copie a mensagem do Telegram e tente de novo.', 'aviso'); return; }
    $('cod').value = m[0];
    toast('Código colado. Confira e clique em Entrar.', 'info');
    $('btEntrar').focus();
  } catch (e) {
    toast('Não consegui ler a área de transferência. Clique no campo Código e cole com Ctrl+V.', 'aviso');
    $('cod').focus();
  }
};
$('btQrAmpliar').onclick = async () => {
  if (!estado || !estado.qr || !estado.qr.dataUrl) { toast('O QR Code ainda está sendo gerado.', 'aviso'); return; }
  await janelaInfo('QR Code ampliado', `<div class="qrAmpliado"><img src="${estado.qr.dataUrl}" alt="QR Code de login"></div><p class="dica">Aponte a câmera do celular com o Telegram já conectado para este código.</p>`);
};
$('btEntrar').onclick = async () => {
  const r = await chamar($('btEntrar'), 'entrar', $('cod').value);
  if (r && !r.needPassword) toast('Conectado! Montando a unidade...');
  if (r && r.needPassword) setTimeout(() => $('senha').focus(), 50);
};
$('btSenha').onclick = async () => {
  const r = await chamar($('btSenha'), 'senha', $('senha').value);
  $('senha').value = '';
  if (r) toast('Conectado! Montando a unidade...');
};
for (const [inp, bt] of [['tel', 'btCodigo'], ['cod', 'btEntrar'], ['senha', 'btSenha']]) {
  $(inp).addEventListener('keydown', (e) => { if (e.key === 'Enter') $(bt).click(); });
}

// ---------- unidade ----------
$('btMontar').onclick = async () => {
  toast('Montando a unidade...');
  if (await chamar($('btMontar'), 'montar', $('letra').value)) toast('Unidade montada! Abra o Explorador de Arquivos.');
};
$('btAbrir').onclick = () => api.abrirUnidade();
$('btOutraConta').onclick = () => { qrPedido = false; api.pararReconexao(); };
async function instalarWinfspUI() {
  toast('Instalando o WinFsp... confirme a permissão do Windows.', 'info');
  if (await chamar(null, 'instalarWinfsp')) toast('WinFsp instalado! A unidade agora aceita arquivos de qualquer tamanho.', 'ok');
}
$('btWinfsp').onclick = instalarWinfspUI;
$('btDesmontar').onclick = async () => { if (await chamar($('btDesmontar'), 'desmontar')) toast('Unidade desmontada.', 'ok'); };
$('btCancelarTudo').onclick = async () => {
  const trs = estado?.transferencias?.filter(t => t.status === 'rodando') || [];
  if (!trs.length) { toast('Nenhuma transferência rodando.', 'info'); return; }
  for (const t of trs) { await chamar(null, 'transferenciaCancelar', t.id); }
  toast(`${trs.length} transferência(s) cancelada(s).`, 'aviso');
};
$('letra').addEventListener('focus', () => api.letras());

// ---------- opções ----------
async function carregarOpcoes() {
  const o = await chamar(null, 'opcoes');
  if (!o) return;
  $('optAutoMount').checked = o.autoMount;
  $('optAutoStart').checked = o.autoStart;
  $('optCache').value = o.cacheSizeGB;
  $('optMiniaturas').checked = o.miniaturas;
  $('optLogNivel').value = o.logNivel || 'info';
  $('optMcp').checked = !!o.mcpAtivo;
  $('infoPortable').textContent = o.portable
    ? `Modo portátil: os dados ficam em ${o.pastaDados}.`
    : `Modo instalado: os dados ficam em ${o.pastaDados}. Para portátil, crie um arquivo portable.txt ao lado do EliDisk.exe.`;
}
$('btSalvarOpc').onclick = async () => {
  const r = await chamar($('btSalvarOpc'), 'salvarOpcoes', {
    autoMount: $('optAutoMount').checked,
    autoStart: $('optAutoStart').checked,
    cacheSizeGB: Number($('optCache').value),
    miniaturas: $('optMiniaturas').checked,
    logNivel: $('optLogNivel').value,
    mcpAtivo: $('optMcp').checked,
  });
  if (r) toast('Opções salvas.');
};
$('btBackup').onclick = async () => { if (await chamar($('btBackup'), 'backup')) toast('Índice salvo no canal.'); };
$('btDados').onclick = () => api.abrirDados();
$('btLimparPrevias').onclick = async () => {
  const ok = await confirmar({ titulo: 'Limpar o cache de carregamento?', texto: 'Ele guarda só o começo de cada arquivo (para miniaturas rápidas). Nada se perde: tudo é reconstruído ao abrir as pastas.', confirmarTexto: 'Limpar cache' });
  if (!ok) return;
  if (await chamar($('btLimparPrevias'), 'limparPrevias')) toast('Cache de carregamento limpo.', 'ok');
};
$('btSair').onclick = async () => {
  const ok = await confirmar({
    titulo: 'Sair da conta?',
    texto: 'A unidade será desmontada e este computador sai da conta. Os arquivos continuam no canal do Telegram.',
    confirmarTexto: 'Sair da conta',
    perigo: true,
  });
  if (!ok) return;
  await chamar($('btSair'), 'sair');
};

// ---------- sincronização ----------
let conversas = null;
function renderSync(sy) {
  if (!sy) return;
  const st = $('syncStatus');
  if (sy.rodando) {
    const p = sy.progresso;
    st.textContent = p ? `Sincronizando "${p.conversa}"... ${p.vistos} verificados, ${p.novos} novos` : 'Sincronizando...';
  } else if (sy.ultimo) st.textContent = `Última sincronização: ${quando(sy.ultimo)} · ${sy.marcadas} conversa(s) marcada(s)`;
  else st.textContent = sy.marcadas ? `${sy.marcadas} conversa(s) marcada(s). Clique em Sincronizar agora.` : 'Ainda não sincronizado. Marque as conversas abaixo e clique em Sincronizar agora.';
  $('syncBarra').classList.toggle('oculto', !sy.rodando);
  $('btSincronizar').disabled = !!sy.rodando;
  if (document.activeElement !== $('optSyncAuto')) $('optSyncAuto').checked = sy.auto;
  desenharPastas(sy.pastas || []);
}
let pastasAssin = '';
function desenharPastas(lista) {
  const assin = JSON.stringify(lista);
  if (assin === pastasAssin) return;
  pastasAssin = assin;
  const el = $('listaPastas');
  if (!lista.length) { el.replaceChildren(renderVazioEstado('pastas', 'Nenhuma pasta', 'Crie uma pasta na unidade ou um canal privado no Telegram para começar a sincronizar.', criarBtn('Nova pasta', 'prim', () => { irParaTela('ferramentas'); mostrarFerramenta('contas'); $('btNovaPasta').click(); }))); return; }
  el.innerHTML = '';
  for (const p of lista) {
    const row = document.createElement('div');
    row.className = 'conv';
    row.innerHTML = '<span class="t"></span><span class="tag"></span>';
    row.querySelector('.t').textContent = p.path.slice(1) + (p.title && p.title !== p.path.slice(1) ? `  (canal "${p.title}")` : '');
    row.querySelector('.tag').textContent = p.apagado ? 'canal apagado no Telegram' : p.off ? 'fora da unidade' : `${p.arquivos} arquivo(s) · sincronizada`;
    if (p.off && !p.apagado) {
      const b = document.createElement('button');
      b.className = 'btn sec sm'; b.textContent = 'Trazer de volta';
      b.onclick = async () => { if (await chamar(b, 'reativarPasta', p.chave)) toast('Pasta de volta na unidade. Os arquivos vão aparecendo.'); };
      row.appendChild(b);
    }
    el.appendChild(row);
  }
}
const rotulo = { salvas: 'Mensagens Salvas', canal: 'Canal', grupo: 'Grupo' };
function desenharConversas() {
  const lista = $('listaConv');
  const f = $('filtroConv').value.trim().toLowerCase();
  lista.innerHTML = '';
  const mostrar = conversas.filter((c) => !f || c.title.toLowerCase().includes(f));
  if (!mostrar.length) { lista.replaceChildren(renderVazioEstado('contas', f ? 'Nenhuma conversa encontrada' : 'Nenhuma conversa', f ? 'Tente outro termo de busca.' : 'Abra esta aba conectado para carregar suas conversas.')); return; }
  for (const c of mostrar) {
    const el = document.createElement('label');
    el.className = 'conv';
    el.innerHTML = '<input type="checkbox"><span class="t"></span><span class="tag"></span>';
    el.querySelector('input').checked = c.on;
    el.querySelector('input').onchange = (e) => { c.on = e.target.checked; };
    el.querySelector('.t').textContent = c.title;
    el.querySelector('.tag').textContent = [rotulo[c.kind], c.kind !== 'salvas' && c.criador ? 'seu' : '', c.jaSincronizada ? 'sincronizada' : ''].filter(Boolean).join(' · ');
    lista.appendChild(el);
  }
}
async function carregarConversas() {
  $('listaConv').innerHTML = '<p class="vazio">Carregando suas conversas...</p>';
  const r = await chamar(null, 'conversas');
  if (!r) { $('listaConv').innerHTML = '<p class="vazio">Não consegui carregar as conversas.</p>'; return; }
  conversas = r;
  desenharConversas();
}
const escolha = () => (conversas || []).map(({ key, title, kind, ref, on }) => ({ key, title, kind, ref, on }));
$('filtroConv').addEventListener('input', () => conversas && desenharConversas());
$('btMarcarMeus').onclick = () => { if (!conversas) return; conversas.forEach((c) => { c.on = c.kind === 'salvas' || c.criador; }); desenharConversas(); };
$('btDesmarcar').onclick = () => { if (!conversas) return; conversas.forEach((c) => { c.on = false; }); desenharConversas(); };
$('btSalvarConv').onclick = async () => { if (conversas && await chamar($('btSalvarConv'), 'salvarSync', { conversas: escolha() })) toast('Escolha salva.'); };
$('optSyncAuto').onchange = () => chamar(null, 'salvarSync', { conversas: [], auto: $('optSyncAuto').checked });
$('btSincronizar').onclick = async () => {
  if (conversas && !(await chamar($('btSincronizar'), 'salvarSync', { conversas: escolha() }))) return;
  if (conversas && !conversas.some((c) => c.on)) return toast('Marque pelo menos uma conversa.', true);
  if (await chamar($('btSincronizar'), 'sincronizar')) toast('Sincronizando... os arquivos vão aparecendo na pasta Telegram da unidade.');
};
$('btBuscar').onclick = async () => {
  const r = await chamar($('btBuscar'), 'buscarMudancas');
  if (r !== null) toast(r === true ? 'Mudanças do outro computador aplicadas.' : 'Já está tudo igual.');
};

// =====================================================================
// ARQUIVOS
// =====================================================================
const arq = {
  pasta: typeof workspaceArquivosSalvo.pasta === 'string' ? workspaceArquivosSalvo.pasta : '/',
  busca: typeof workspaceArquivosSalvo.busca === 'string' ? workspaceArquivosSalvo.busca : '',
  categoria: typeof workspaceArquivosSalvo.categoria === 'string' ? workspaceArquivosSalvo.categoria : '',
  favoritos: workspaceArquivosSalvo.favoritos === true,
  lixeira: workspaceArquivosSalvo.lixeira === true,
  clipboard: 0,
};
let selecionados = new Set();
let ultimaListagem = null;
let arrastoInterno = null;
let visaoGrade = typeof workspaceArquivosSalvo.visaoGrade === 'boolean'
  ? workspaceArquivosSalvo.visaoGrade
  : lsGet('elidisk.visao') === 'grade';
let revisaoArquivos = 0;
let observadorLista = null;
let ordemArquivosAtual = [];

function salvarWorkspaceArquivos() {
  const workspace = {
    pasta: arq.pasta,
    busca: arq.busca,
    categoria: arq.categoria,
    favoritos: arq.favoritos,
    lixeira: arq.lixeira,
    visaoGrade,
    sort: arqSort,
  };
  workspaceArquivosSalvo = workspace;
  lsSet('elidisk.arquivos.workspace', JSON.stringify(workspace));
}

function atualizarDesfazer(info) {
  const botao = $('btDesfazer');
  if (!botao) return;
  const disponivel = !!info?.disponivel;
  botao.disabled = !disponivel;
  botao.title = disponivel ? `Desfazer: ${info.descricao || 'última ação'} (Ctrl+Z)` : 'Nada para desfazer';
  botao.setAttribute('aria-label', botao.title);
}

async function carregarArquivos(extra) {
  const revisao = ++revisaoArquivos;
  if (observadorLista) { observadorLista.disconnect(); observadorLista = null; }
  const focoAtual = document.activeElement;
  const devolverFocoCategoria = !!focoAtual?.closest('#arqCategorias');
  const devolverFocoSort = focoAtual?.closest('.tabelaHead') ? focoAtual.dataset.sort : null;
  if (extra && (('pasta' in extra && extra.pasta !== arq.pasta) || ('lixeira' in extra && extra.lixeira !== arq.lixeira) || ('busca' in extra && extra.busca !== arq.busca))) selecionados.clear();
  if (extra) Object.assign(arq, extra);
  $('arqBusca').value = arq.busca;
  const tab = $('arqTabela');
  tab.setAttribute('role', visaoGrade ? 'list' : 'table');
  if (visaoGrade) tab.removeAttribute('aria-multiselectable');
  else tab.setAttribute('aria-multiselectable', 'true');
  tab.setAttribute('aria-busy', 'true');
  $('arqResumo').textContent = 'Carregando arquivos…';
  const resposta = await chamarBruto(null, 'arquivosListar', {
    pasta: arq.pasta, busca: arq.busca, categoria: arq.categoria,
    favoritos: arq.favoritos, lixeira: arq.lixeira,
  });
  if (revisao !== revisaoArquivos) return;
  if (!resposta.ok) {
    tab.setAttribute('aria-busy', 'false');
    const estadoErro = renderVazioEstado(
      'padrao',
      'Não foi possível carregar os arquivos',
      resposta.error,
      criarBtn('Tentar novamente', 'prim', () => carregarArquivos())
    );
    estadoErro.setAttribute('role', 'alert');
    const linhaErro = document.createElement('div');
    linhaErro.className = 'linhaT vazioLinha';
    linhaErro.setAttribute('role', visaoGrade ? 'listitem' : 'row');
    if (visaoGrade) linhaErro.appendChild(estadoErro);
    else {
      const celulaErro = document.createElement('div');
      celulaErro.className = 'celulaVazia';
      celulaErro.setAttribute('role', 'cell');
      celulaErro.setAttribute('aria-colspan', '7');
      celulaErro.appendChild(estadoErro);
      linhaErro.appendChild(celulaErro);
    }
    tab.replaceChildren(linhaErro);
    $('arqResumo').textContent = 'Falha ao carregar a lista de arquivos.';
    toast(resposta.error, 'erro');
    if (devolverFocoCategoria || devolverFocoSort) tab.querySelector('button')?.focus();
    return;
  }
  const r = resposta.data;
  salvarWorkspaceArquivos();
  arq.clipboard = r.clipboard || 0;
  arq.pasta = r.pasta || '/';
  $('contextPath').textContent = arq.pasta;
  desenharArquivos(r);
  if (devolverFocoCategoria) {
    const botoes = [...$('arqCategorias').querySelectorAll('button[data-categoria]')];
    (botoes.find((b) => b.dataset.categoria === arq.categoria) || botoes[0])?.focus();
  } else if (devolverFocoSort) {
    [...tab.querySelectorAll('[data-sort]')].find((el) => el.dataset.sort === devolverFocoSort)?.focus();
  }
}

function desenharArquivos(r) {
  const revisao = revisaoArquivos;
  if (observadorLista) { observadorLista.disconnect(); observadorLista = null; }
  // trilha
  const tr = $('arqTrilha');
  tr.innerHTML = '';
  (r.trilha || []).forEach((p, i) => {
    if (i) { const s = document.createElement('span'); s.className = 'sep'; s.textContent = '›'; tr.appendChild(s); }
    const b = document.createElement('button');
    b.textContent = p.nome;
    b.onclick = () => carregarArquivos({ pasta: p.caminho, busca: '', favoritos: false, lixeira: false });
    b.dataset.destino = p.caminho;
    ligarDestino(b, p.caminho);
    tr.appendChild(b);
  });
  if (arq.busca) {
    const s = document.createElement('span'); s.className = 'sep'; s.textContent = '·';
    const b = document.createElement('button'); b.textContent = `busca: "${arq.busca}"`;
    tr.appendChild(s); tr.appendChild(b);
  }

  // chips de categoria
  const chips = $('arqCategorias');
  chips.innerHTML = '';
  const todas = document.createElement('button');
  todas.className = 'chip' + (!arq.categoria ? ' ativo' : '');
  todas.dataset.categoria = '';
  todas.setAttribute('aria-pressed', String(!arq.categoria));
  todas.textContent = 'Todas';
  todas.onclick = () => carregarArquivos({ categoria: '', busca: '' });
  chips.appendChild(todas);
  for (const c of r.categorias || []) {
    const b = document.createElement('button');
    b.className = 'chip' + (arq.categoria === c ? ' ativo' : '');
    b.dataset.categoria = c;
    b.setAttribute('aria-pressed', String(arq.categoria === c));
    b.textContent = c;
    b.onclick = () => carregarArquivos({ categoria: arq.categoria === c ? '' : c });
    chips.appendChild(b);
  }

  $('btFavoritos').classList.toggle('prim', arq.favoritos);
  $('btFavoritos').setAttribute('aria-pressed', String(arq.favoritos));
  $('btLixeira').classList.toggle('prim', arq.lixeira);
  $('btLixeira').setAttribute('aria-pressed', String(arq.lixeira));
  $('btEsvaziar').classList.toggle('oculto', !arq.lixeira);
  $('btColar').classList.toggle('oculto', arq.clipboard === 0);
  $('colarN').textContent = arq.clipboard ? `(${arq.clipboard})` : '';

  const tab = $('arqTabela');
  ultimaListagem = r;
  tab.classList.toggle('modoGrade', !!visaoGrade);
  tab.setAttribute('role', visaoGrade ? 'list' : 'table');
  if (visaoGrade) tab.removeAttribute('aria-multiselectable');
  else tab.setAttribute('aria-multiselectable', 'true');
  $('btVisao').textContent = visaoGrade ? 'Ver: Lista' : 'Ver: Grade';
  $('btVisao').setAttribute('aria-pressed', String(visaoGrade));
  $('btVisao').title = visaoGrade ? 'Modo atual: grade. Alterne para lista.' : 'Modo atual: lista. Alterne para grade.';
  tab.innerHTML = '';

  // Cabeçalho ordenável (apenas no modo lista)
  if (!visaoGrade) {
    const head = document.createElement('div');
    head.className = 'tabelaHead';
    head.setAttribute('role', 'row');
    const icoSort = '<svg class="sortIco" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true" focusable="false"><path d="M7 16l5-5 5 5"/></svg>';
    const cols = [
      { label: '', ariaLabel: 'Seleção', width: '26px' },
      { label: '', ariaLabel: 'Tipo', width: '44px' },
      { key: 'nome', label: 'Nome', width: 'minmax(0, 1fr)' },
      { key: 'tamanho', label: 'Tamanho', width: '72px' },
      { key: 'data', label: 'Modificado', width: 'minmax(110px, 1.1fr)' },
      { key: 'tags', label: 'Tags', width: 'minmax(80px, .8fr)' },
      { label: 'Ações', width: 'auto' },
    ];
    head.style.gridTemplateColumns = '26px 44px minmax(0, 1fr) 72px minmax(110px, 1.1fr) minmax(80px, .8fr) auto';
    head.innerHTML = cols.map(c => `
      <div ${c.key ? `data-sort="${c.key}" aria-sort="${arqSort.col === c.key ? (arqSort.dir === 'asc' ? 'ascending' : 'descending') : 'none'}" tabindex="0"` : `aria-label="${c.ariaLabel || c.label}"`} role="columnheader" style="width:${c.width};${c.key ? '' : 'pointer-events:none'}">
        ${c.label}${c.key ? icoSort : ''}
      </div>
    `).join('');
    head.querySelectorAll('[data-sort]').forEach(el => {
      el.onclick = () => {
        const k = el.dataset.sort;
        if (!k) return;
        if (arqSort.col === k) arqSort.dir = arqSort.dir === 'asc' ? 'desc' : 'asc';
        else { arqSort.col = k; arqSort.dir = 'asc'; }
        carregarArquivos(arq);
      };
      el.onkeydown = (e) => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); el.click(); } };
    });
    tab.appendChild(head);
  }

  // Ordenação dos dados
  const sortFn = (a, b) => {
    let va, vb;
    switch (arqSort.col) {
      case 'nome': va = a.nome.toLowerCase(); vb = b.nome.toLowerCase(); break;
      case 'tamanho': va = a.tamanho || 0; vb = b.tamanho || 0; break;
      case 'data': va = a.atualizado || 0; vb = b.atualizado || 0; break;
      case 'tags': va = (a.tags || []).join(',').toLowerCase(); vb = (b.tags || []).join(',').toLowerCase(); break;
      default: va = a.nome.toLowerCase(); vb = b.nome.toLowerCase();
    }
    if (va < vb) return arqSort.dir === 'asc' ? -1 : 1;
    if (va > vb) return arqSort.dir === 'asc' ? 1 : -1;
    return 0;
  };
  const pastasOrdenadas = [...(r.pastas || [])].sort(sortFn);
  const itensOrdenados = [...(r.itens || [])].sort(sortFn);
  ordemArquivosAtual = itensOrdenados;
  atualizarDesfazer(r.desfazer);
  const contextoPastas = $('contextPastas');
  contextoPastas.replaceChildren();
  if (!pastasOrdenadas.length) {
    const vazio = document.createElement('span');
    vazio.className = 'contextSemPastas';
    vazio.textContent = 'Nenhuma subpasta aqui.';
    contextoPastas.appendChild(vazio);
  } else {
    for (const pasta of pastasOrdenadas.slice(0, 60)) {
      const b = document.createElement('button');
      b.type = 'button';
      b.className = 'contextFolder';
      b.textContent = pasta.nome;
      b.title = pasta.caminho;
      b.onclick = () => carregarArquivos({ pasta: pasta.caminho, busca: '', favoritos: false, lixeira: false });
      contextoPastas.appendChild(b);
    }
    if (pastasOrdenadas.length > 60) {
      const mais = document.createElement('span');
      mais.className = 'contextSemPastas';
      mais.textContent = `+${pastasOrdenadas.length - 60} pastas. Abra a lista para ver todas.`;
      contextoPastas.appendChild(mais);
    }
  }

  if (!pastasOrdenadas.length && !itensOrdenados.length) {
    let titulo = 'Sua unidade está vazia';
    let descricao = 'Adicione arquivos ou arraste-os para esta área para começar.';
    let acao = criarBtn('Adicionar arquivos', 'prim', () => $('btImportar').click());
    if (arq.busca) {
      titulo = 'Nenhum resultado';
      descricao = `A busca “${arq.busca}” não encontrou arquivos ou pastas.`;
      acao = criarBtn('Limpar busca', 'sec', () => carregarArquivos({ busca: '' }));
    } else if (arq.lixeira) {
      titulo = 'Lixeira vazia';
      descricao = 'Os arquivos excluídos recentemente aparecerão aqui.';
      acao = null;
    } else if (arq.favoritos) {
      titulo = 'Nenhum favorito';
      descricao = 'Marque arquivos e pastas com a estrela para encontrá-los aqui.';
      acao = criarBtn('Ver todos os arquivos', 'sec', () => carregarArquivos({ favoritos: false }));
    } else if (arq.categoria) {
      titulo = `Nenhum item em “${arq.categoria}”`;
      descricao = 'Escolha outra categoria ou volte a ver todos os arquivos.';
      acao = criarBtn('Ver todas as categorias', 'sec', () => carregarArquivos({ categoria: '' }));
    } else if (arq.pasta !== '/') {
      titulo = 'Esta pasta está vazia';
      descricao = 'Adicione arquivos ou arraste-os para esta pasta.';
    }
    const linhaVazia = document.createElement('div');
    linhaVazia.className = 'linhaT vazioLinha';
    linhaVazia.setAttribute('role', visaoGrade ? 'listitem' : 'row');
    if (visaoGrade) {
      linhaVazia.appendChild(renderVazioEstado('arquivos', titulo, descricao, acao, true));
    } else {
      const celula = document.createElement('div');
      celula.className = 'celulaVazia';
      celula.setAttribute('role', 'cell');
      celula.setAttribute('aria-colspan', '7');
      celula.appendChild(renderVazioEstado('arquivos', titulo, descricao, acao, true));
      linhaVazia.appendChild(celula);
    }
    tab.replaceChildren(linhaVazia);
    tab.setAttribute('aria-busy', 'false');
    atualizarBulk();
    $('arqResumo').textContent = `${titulo}. ${r.totalItens || 0} arquivo(s) · ${fmt(r.totalBytes || 0)}.`;
    return;
  }
  const definirCelula = (el, rotulo) => {
    if (visaoGrade) {
      el.removeAttribute('role');
      el.removeAttribute('aria-label');
    } else {
      el.removeAttribute('aria-hidden');
      el.setAttribute('role', 'cell');
      if (rotulo) el.setAttribute('aria-label', rotulo);
    }
  };
  const criarLinha = ({ nome, caminho, pasta, dados }) => {
    const row = document.createElement('div');
    row.className = 'linhaT';
    row.dataset.caminho = caminho;
    row.setAttribute('role', visaoGrade ? 'listitem' : 'row');
    row.setAttribute('aria-label', `${pasta ? 'Pasta' : 'Arquivo'} ${nome}`);

    let selecao;
    if (arq.lixeira) {
      selecao = document.createElement('div');
      selecao.className = 'selVazio';
      selecao.setAttribute('aria-hidden', 'true');
    } else {
      selecao = document.createElement('label');
      selecao.className = 'chave selBox';
      const check = document.createElement('input');
      check.type = 'checkbox';
      check.setAttribute('aria-label', `Selecionar ${pasta ? 'pasta' : 'arquivo'} ${nome}`);
      selecao.appendChild(check);
    }
    definirCelula(selecao, arq.lixeira ? 'Seleção indisponível na lixeira' : 'Selecionar');

    const iconeEl = document.createElement('div');
    iconeEl.className = 'icone' + (pasta ? ' pasta' : '');
    iconeEl.textContent = pasta ? 'DIR' : icone(nome);
    definirCelula(iconeEl, pasta ? 'Pasta' : 'Tipo de arquivo');

    const nomeCelula = document.createElement('div');
    nomeCelula.className = 'nomeArqCelula';
    definirCelula(nomeCelula);
    const nomeBtn = document.createElement('button');
    nomeBtn.type = 'button';
    nomeBtn.className = 'nomeArq';
    nomeBtn.textContent = nome;
    nomeBtn.title = caminho;
    nomeBtn.onclick = () => pasta ? carregarArquivos({ pasta: caminho, busca: '' }) : abrirArquivo(caminho, nome);
    nomeCelula.appendChild(nomeBtn);

    const tamanho = document.createElement('div');
    tamanho.className = 'meta tamanho';
    tamanho.textContent = pasta ? `${dados.arquivos} arquivo(s)` : dados.tamanhoTexto;
    definirCelula(tamanho, pasta ? `${dados.arquivos} arquivo(s)` : `Tamanho: ${dados.tamanhoTexto}`);

    const modificado = document.createElement('div');
    modificado.className = 'meta modificado';
    modificado.textContent = pasta ? '' : quando(dados.atualizado);
    definirCelula(modificado, !pasta && dados.atualizado ? `Modificado: ${quando(dados.atualizado)}` : '');

    const tags = document.createElement('div');
    tags.className = 'tags';
    definirCelula(tags, 'Tags');
    if (pasta && dados.favorita) {
      const tag = document.createElement('span');
      tag.textContent = '★ favorita';
      tags.appendChild(tag);
    }
    if (!pasta) {
      for (const tag of dados.tags || []) {
        const span = document.createElement('span');
        span.textContent = tag;
        tags.appendChild(span);
      }
      if (dados.msgId) {
        const marca = document.createElement('span');
        marca.textContent = 'no Telegram';
        marca.title = `Mensagem ${dados.msgId}`;
        tags.appendChild(marca);
      }
    }

    const acoes = document.createElement('div');
    acoes.className = 'acoesLinha';
    definirCelula(acoes, 'Ações');
    if (pasta) {
      acoes.appendChild(botaoLinha('Abrir', () => carregarArquivos({ pasta: caminho, busca: '' })));
      acoes.appendChild(botaoLinha('Renomear', () => renomearItem(caminho, true)));
      acoes.appendChild(botaoLinha(dados.favorita ? 'Desfavoritar' : 'Favoritar', () => favoritar(caminho, !dados.favorita)));
      acoes.appendChild(botaoLinha('Copiar', () => copiarItem(caminho)));
      acoes.appendChild(botaoLinha('Excluir', () => excluirItem(dados, true), true));
    } else if (arq.lixeira) {
      acoes.appendChild(botaoLinha('Restaurar', () => restaurarItem(caminho)));
    } else {
      acoes.appendChild(botaoLinha('Abrir', () => abrirArquivo(caminho, nome)));
      acoes.appendChild(botaoLinha('Exportar', () => exportarItem(caminho)));
      if (estado && estado.user && !dados.msgId) acoes.appendChild(botaoLinha('Enviar', () => enviarItem(caminho)));
      acoes.appendChild(botaoLinha('Renomear', () => renomearItem(caminho, false)));
      acoes.appendChild(botaoLinha('Tags', () => editarTags(dados)));
      acoes.appendChild(botaoLinha(dados.favorito ? '★' : '☆', () => favoritar(caminho, !dados.favorito), false, dados.favorito ? 'Remover dos favoritos' : 'Adicionar aos favoritos'));
      acoes.appendChild(botaoLinha('Copiar', () => copiarItem(caminho)));
      acoes.appendChild(botaoLinha('Excluir', () => excluirItem(dados, false), true));
    }

    row.append(selecao, iconeEl, nomeCelula, tamanho, modificado, tags, acoes);
    ligarSelecao(row, caminho);
    if (!arq.lixeira) {
      ligarArrasto(row);
      if (pasta) ligarDestino(row, caminho);
    }
    return row;
  };

  let pastaIndex = 0;
  let arquivoIndex = 0;
  let renderizados = 0;
  const totalLinhas = pastasOrdenadas.length + itensOrdenados.length;
  const sentinela = document.createElement('div');
  sentinela.className = 'listaSentinela';
  sentinela.setAttribute('aria-hidden', 'true');
  const resumoFinal = `${r.totalItens || 0} arquivo(s) · ${fmt(r.totalBytes || 0)}${arq.lixeira ? ' na lixeira' : ''}`;
  const renderizarLote = () => {
    if (revisao !== revisaoArquivos) return;
    const fragmento = document.createDocumentFragment();
    let quantidade = 0;
    while (quantidade < 150 && (pastaIndex < pastasOrdenadas.length || arquivoIndex < itensOrdenados.length)) {
      if (pastaIndex < pastasOrdenadas.length) {
        const pasta = pastasOrdenadas[pastaIndex++];
        fragmento.appendChild(criarLinha({ nome: pasta.nome, caminho: pasta.caminho, pasta: true, dados: pasta }));
      } else {
        const arquivo = itensOrdenados[arquivoIndex++];
        fragmento.appendChild(criarLinha({ nome: arquivo.nome, caminho: arquivo.caminho, pasta: false, dados: arquivo }));
      }
      quantidade++;
    }
    tab.appendChild(fragmento);
    renderizados += quantidade;
    atualizarBulk();
    const temMais = pastaIndex < pastasOrdenadas.length || arquivoIndex < itensOrdenados.length;
    if (!temMais) {
      if (observadorLista) { observadorLista.disconnect(); observadorLista = null; }
      sentinela.remove();
      tab.setAttribute('aria-busy', 'false');
      $('arqResumo').textContent = resumoFinal;
      return;
    }
    $('arqResumo').textContent = `${renderizados.toLocaleString('pt-BR')} de ${totalLinhas.toLocaleString('pt-BR')} itens · ${resumoFinal}`;
    tab.appendChild(sentinela);
    if ('IntersectionObserver' in window) {
      if (observadorLista) observadorLista.disconnect();
      observadorLista = new IntersectionObserver((entradas) => {
        if (!entradas.some((entrada) => entrada.isIntersecting)) return;
        observadorLista.disconnect();
        observadorLista = null;
        sentinela.remove();
        requestAnimationFrame(renderizarLote);
      }, { root: null, rootMargin: '320px 0px' });
      observadorLista.observe(sentinela);
    } else {
      requestAnimationFrame(renderizarLote);
    }
  };
  tab.setAttribute('aria-busy', 'true');
  renderizarLote();
}

// ---------- abrir arquivo: mídia abre no player do DS; resto abre no sistema ----------
const EXT_VIDEO = { MP4:1, MKV:1, AVI:1, MOV:1, WEBM:1, M4V:1, OGV:1, WMV:1, FLV:1 };
const EXT_AUDIO = { MP3:1, WAV:1, FLAC:1, OGG:1, AAC:1, M4A:1, WMA:1, OPUS:1 };
async function abrirArquivo(caminho, nome) {
  const ext = (nome.split('.').pop() || '').toUpperCase();
  if (EXT_VIDEO[ext] || EXT_AUDIO[ext]) {
    const wd = estado && estado.webdav ? estado.webdav : null;
    if (wd?.porta && typeof window.abrirMidia === 'function') {
      const media = await chamarBruto(null, 'arquivoMediaUrl', caminho);
      if (media.ok && media.data?.url && media.data?.grant) {
        window.abrirMidia(media.data.url, nome, EXT_VIDEO[ext] ? 'video' : 'audio', media.data.grant, caminho);
        return;
      }
    }
    // fallback se não houver WebDAV ou player: abre no sistema
    await chamarBruto(null, 'arquivoAbrir', caminho);
    return;
  }
  await chamarBruto(null, 'arquivoAbrir', caminho);
}

const EXT_TEXTO_PREVIA = new Set(['TXT', 'MD', 'CSV', 'JSON', 'LOG', 'XML', 'YAML', 'YML', 'TOML', 'INI', 'RS', 'JS', 'CSS', 'PY', 'HTML']);
const EXT_IMAGEM_PREVIA = new Set(['PNG', 'JPG', 'JPEG', 'GIF', 'WEBP', 'BMP']);
let quickLookDialog = null;
let quickLookItems = [];
let quickLookIndex = 0;
let quickLookToken = 0;
let quickLookFocoAnterior = null;

function suportaPreviaRapida(nome) {
  const ext = (nome.split('.').pop() || '').toUpperCase();
  return EXT_IMAGEM_PREVIA.has(ext) || EXT_TEXTO_PREVIA.has(ext) || EXT_VIDEO[ext] || EXT_AUDIO[ext];
}

function prepararQuickLook() {
  if (quickLookDialog) return quickLookDialog;
  const dialog = document.createElement('dialog');
  dialog.className = 'quickLook';
  dialog.setAttribute('aria-label', 'Prévia rápida do arquivo');
  dialog.innerHTML = `
    <header class="quickLookHead">
      <div><span>PRÉVIA RÁPIDA</span><h2 id="quickLookTitulo"></h2><p id="quickLookInfo"></p></div>
      <button class="quickLookFechar" type="button" aria-label="Fechar prévia">×</button>
    </header>
    <div class="quickLookConteudo" id="quickLookConteudo" aria-live="polite"></div>
    <footer class="quickLookFooter">
      <button class="btn ghost" id="quickLookAnterior" type="button">← Anterior</button>
      <span id="quickLookPosicao"></span>
      <button class="btn ghost" id="quickLookProximo" type="button">Próximo →</button>
    </footer>`;
  document.body.appendChild(dialog);
  dialog.querySelector('.quickLookFechar').onclick = () => dialog.close();
  dialog.querySelector('#quickLookAnterior').onclick = () => navegarQuickLook(-1);
  dialog.querySelector('#quickLookProximo').onclick = () => navegarQuickLook(1);
  dialog.addEventListener('close', () => {
    quickLookToken++;
    dialog.querySelector('#quickLookConteudo').replaceChildren();
    dialog.querySelector('#quickLookTitulo').textContent = '';
    dialog.querySelector('#quickLookInfo').textContent = '';
    quickLookItems = [];
    quickLookIndex = 0;
    if (quickLookFocoAnterior?.isConnected) quickLookFocoAnterior.focus();
    quickLookFocoAnterior = null;
  });
  dialog.addEventListener('cancel', (e) => { e.preventDefault(); dialog.close(); });
  quickLookDialog = dialog;
  return dialog;
}

function navegarQuickLook(delta) {
  if (!quickLookItems.length) return;
  quickLookIndex = (quickLookIndex + delta + quickLookItems.length) % quickLookItems.length;
  mostrarQuickLookAtual();
}

async function mostrarQuickLookAtual() {
  const item = quickLookItems[quickLookIndex];
  if (!item) return;
  const dialog = prepararQuickLook();
  const token = ++quickLookToken;
  const titulo = dialog.querySelector('#quickLookTitulo');
  const info = dialog.querySelector('#quickLookInfo');
  const conteudo = dialog.querySelector('#quickLookConteudo');
  titulo.textContent = item.nome;
  info.textContent = item.caminho;
  dialog.querySelector('#quickLookPosicao').textContent = `${quickLookIndex + 1} de ${quickLookItems.length}`;
  dialog.querySelector('#quickLookAnterior').disabled = quickLookItems.length < 2;
  dialog.querySelector('#quickLookProximo').disabled = quickLookItems.length < 2;
  conteudo.replaceChildren(renderVazioEstado('padrao', 'Carregando prévia…', ''));
  if (!dialog.open) {
    quickLookFocoAnterior = document.activeElement;
    dialog.showModal();
    dialog.querySelector('.quickLookFechar').focus();
  }
  const ext = (item.nome.split('.').pop() || '').toUpperCase();
  if (EXT_VIDEO[ext] || EXT_AUDIO[ext]) {
    dialog.close();
    abrirArquivo(item.caminho, item.nome);
    return;
  }
  const previa = await chamar(null, 'arquivoPrevia', item.caminho);
  if (token !== quickLookToken || !dialog.open) return;
  conteudo.replaceChildren();
  if (!previa || previa.tipo === 'indisponivel') {
    const aviso = document.createElement('div');
    aviso.className = 'quickLookAviso';
    aviso.textContent = previa?.mensagem || 'Não foi possível gerar a prévia deste arquivo.';
    conteudo.appendChild(aviso);
  } else if (previa.tipo === 'imagem') {
    const img = document.createElement('img');
    img.alt = item.nome;
    img.src = `data:${previa.mime};base64,${previa.dados}`;
    conteudo.appendChild(img);
  } else {
    const texto = document.createElement('pre');
    texto.textContent = previa.dados || '';
    conteudo.appendChild(texto);
  }
}

function abrirQuickLook(caminho) {
  if (arq.lixeira) { toast('A prévia rápida fica disponível fora da Lixeira.', 'aviso'); return; }
  const itens = ordemArquivosAtual.filter((item) => suportaPreviaRapida(item.nome));
  const indice = itens.findIndex((item) => item.caminho === caminho);
  if (indice < 0) { toast('Selecione uma imagem, mídia ou arquivo de texto para abrir a prévia.', 'aviso'); return; }
  quickLookItems = itens;
  quickLookIndex = indice;
  mostrarQuickLookAtual();
}

async function desfazerUltimaAcao() {
  const resultado = await chamar($('btDesfazer'), 'desfazerAcao');
  if (!resultado) return;
  if (!resultado.ok) { toast(resultado.descricao || 'Nada para desfazer.', 'aviso'); return; }
  toast(`Desfeito: ${resultado.descricao}`, 'ok');
  carregarArquivos();
}

function icone(nome) {
  const ext = (nome.split('.').pop() || '').toUpperCase();
  const mapa = { JPG: 'IMG', JPEG: 'IMG', PNG: 'IMG', GIF: 'IMG', WEBP: 'IMG', SVG: 'IMG', MP4: 'VID', MKV: 'VID', AVI: 'VID', MOV: 'VID', MP3: 'AUD', WAV: 'AUD', FLAC: 'AUD', OGG: 'AUD', PDF: 'PDF', DOC: 'DOC', DOCX: 'DOC', TXT: 'DOC', MD: 'DOC', XLS: 'SHE', XLSX: 'SHE', CSV: 'SHE', PPT: 'SLD', PPTX: 'SLD', ZIP: 'ARC', RAR: 'ARC', '7Z': 'ARC', EXE: 'EXE', MSI: 'EXE' };
  return mapa[ext] || (ext.slice(0, 3) || 'FILE');
}

function botaoLinha(texto, onclick, perigo, rotulo) {
  const b = document.createElement('button');
  b.textContent = texto;
  b.className = 'btn ' + (perigo ? 'danger sm' : 'ghost sm');
  if (rotulo) {
    b.title = rotulo;
    b.setAttribute('aria-label', rotulo);
  } else if (perigo) b.title = 'Excluir item';
  b.onclick = onclick;
  return b;
}

async function renomearItem(caminho, ehPasta) {
  const atual = caminho.split('/').pop();
  const novo = await pedirTexto({
    titulo: ehPasta ? 'Renomear pasta' : 'Renomear arquivo',
    rotulo: 'Novo nome',
    valor: atual,
    dica: `Caminho atual: ${caminho}`,
    validar: (v) => {
      const t = v.trim();
      if (!t) return 'Digite um nome.';
      if (/[\\\/]/.test(t)) return 'O nome não pode conter barras.';
      if (t === atual) return 'Use um nome diferente do atual.';
      if (nomeNaListagem(t)) return `Já existe “${t}” nesta pasta. Escolha outro nome.`;
      return true;
    },
    confirmarTexto: 'Renomear',
  });
  if (!novo) return;
  const fn = ehPasta ? 'pastaRenomear' : 'arquivoRenomear';
  if (await chamar(null, fn, { caminho, novoNome: novo })) { toast(`Renomeado para “${novo}”.`, 'ok'); carregarArquivos(); }
}
async function favoritar(caminho, valor) {
  if (await chamar(null, 'arquivoFavoritar', { caminho, valor })) carregarArquivos();
}
async function copiarItem(caminho) {
  const n = await chamar(null, 'arquivoCopiar', [caminho]);
  if (n) { toast('Copiado. Abra a pasta de destino e use Colar.'); arq.clipboard = n; carregarArquivos(); }
}
async function excluirItem(item, ehPasta) {
  const caminho = typeof item === 'string' ? item : item.caminho;
  const nome = typeof item === 'string' ? caminho.split('/').pop() : item.nome;
  const detalhe = ehPasta
    ? `${caminho} · ${item.arquivos ?? 0} arquivo(s)`
    : `${caminho} · ${item.tamanhoTexto || ''}${item.atualizado ? ' · atualizado em ' + quando(item.atualizado) : ''}`;
  const ok = await confirmar({
    titulo: ehPasta ? 'Mover pasta para a lixeira?' : 'Mover para a lixeira?',
    texto: `“${nome}” sai da unidade agora, mas pode ser restaurado pela Lixeira.`,
    detalhe,
    confirmarTexto: 'Mover para a lixeira',
    perigo: true,
  });
  if (!ok) return;
  if (await chamar(null, 'arquivoExcluir', caminho)) {
    selecionados.delete(caminho);
    toast('Movido para a lixeira. Você pode restaurar pela Lixeira.', 'ok');
    carregarArquivos();
  }
}
async function restaurarItem(caminho) {
  if (await chamar(null, 'arquivoRestaurar', caminho)) { toast('Restaurado.'); carregarArquivos(); }
}
async function exportarItem(caminho) {
  const r = await chamar(null, 'arquivoExportar', caminho);
  if (r) toast('Exportado para ' + r);
}
async function enviarItem(caminho) {
  const r = await chamar(null, 'arquivoEnviar', caminho);
  if (r) toast(r.jaRodando ? 'Este arquivo já está sendo enviado.' : 'Envio iniciado — acompanhe em Transferências.', 'ok');
}
async function cancelarTransferencia(id) {
  if (await chamar(null, 'transferenciaCancelar', id)) {
    toast('Cancelamento solicitado. O arquivo parcial fica salvo para retomar.', 'aviso');
  }
}
async function limparTransferencia(id) {
  if (await chamar(null, 'transferenciaLimpar', id)) { if (estado) render(estado); }
}
async function retomarTransferencia(t) {
  // Reusa o mesmo ID e chave para continuar de onde parou.
  if (t.direcao === 'enviar') {
    const r = await chamar(null, 'arquivoEnviar', t.caminhoVirtual);
    if (r) toast(r.jaRodando ? 'Já está enviando.' : 'Retomando envio...', 'ok');
  } else {
    const r = await chamar(null, 'arquivoBaixar', t.caminhoVirtual);
    if (r) toast('Retomando download...', 'ok');
  }
}
async function pausarTransferencia(id) {
  if (await chamar(null, 'transferenciaCancelar', id)) {
    toast('Transferência pausada. O progresso fica salvo.', 'aviso');
  }
}
async function reiniciarTransferencia(t) {
  // Remove e recria a transferência do zero
  await chamar(null, 'transferenciaLimpar', t.id);
  if (t.direcao === 'enviar') {
    const r = await chamar(null, 'arquivoEnviar', t.caminhoVirtual);
    if (r) toast(r.jaRodando ? 'Já está enviando.' : 'Reiniciando envio...', 'ok');
  } else {
    const r = await chamar(null, 'arquivoBaixar', t.caminhoVirtual);
    if (r) toast('Reiniciando download...', 'ok');
  }
}
// Helper para criar botões do Design System com ícones SVG
function criarBtn(texto, classes, click, title, ico) {
  const btn = document.createElement('button');
  btn.type = 'button';
  btn.className = 'btn ' + classes;
  if (ico) {
    const icos = {
      cancel: '<svg aria-hidden="true" focusable="false" class="ico" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><path d="m18 6-12 12M6 6l12 12"/></svg>',
      pause: '<svg aria-hidden="true" focusable="false" class="ico" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><rect x="6" y="4" width="4" height="16"/><rect x="14" y="4" width="4" height="16"/></svg>',
      play: '<svg aria-hidden="true" focusable="false" class="ico" viewBox="0 0 24 24" fill="currentColor"><path d="M8 5v14l11-7z"/></svg>',
      restart: '<svg aria-hidden="true" focusable="false" class="ico" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><path d="M21 12a9 9 0 0 0-9-9 9.75 9.75 0 0 0-6.74 2.74L3 8"/><path d="M3 3v5h5"/><path d="M3 12a9 9 0 0 0 9 9 9.75 9.75 0 0 0 6.74-2.74L21 16"/><path d="M21 21v-5h-5"/></svg>',
      delete: '<svg aria-hidden="true" focusable="false" class="ico" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><path d="M3 6h18"/><path d="M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6"/><path d="M8 6V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2"/></svg>',
    };
    btn.innerHTML = icos[ico] || '';
    if (texto) btn.appendChild(document.createTextNode(' ' + texto));
  } else {
    btn.textContent = texto;
  }
  if (title) {
    btn.title = title;
    btn.setAttribute('aria-label', title);
  }
  if (click) btn.onclick = click;
  return btn;
}
async function editarTags(a) {
  const entrada = await pedirTexto({
    titulo: 'Tags do arquivo',
    rotulo: 'Tags separadas por vírgula',
    valor: (a.tags || []).join(', '),
    dica: 'Vazio limpa as tags. Ex.: trabalho, 2026, imprimir',
    confirmarTexto: 'Salvar tags',
  });
  if (entrada === null) return;
  const tags = entrada.split(',').map((t) => t.trim()).filter(Boolean);
  if (await chamar(null, 'arquivoTags', { caminho: a.caminho, tags })) { toast('Tags atualizadas.', 'ok'); carregarArquivos(); }
}

$('arqBusca').addEventListener('keydown', (e) => { if (e.key === 'Enter') carregarArquivos({ busca: $('arqBusca').value.trim() }); });
$('btArqBuscar').onclick = () => carregarArquivos({ busca: $('arqBusca').value.trim() });
$('btArqLimpar').onclick = () => { $('arqBusca').value = ''; carregarArquivos({ busca: '', categoria: '', favoritos: false, lixeira: false }); };
$('btNovaPasta').onclick = async () => {
  const nome = await pedirTexto({
    titulo: 'Nova pasta',
    rotulo: 'Nome da pasta',
    valor: '',
    dica: `Será criada em ${arq.pasta === '/' ? 'a raiz' : arq.pasta}.`,
    validar: (v) => {
      const t = v.trim();
      if (!t) return 'Digite um nome para a pasta.';
      if (/[\\\/]/.test(t)) return 'O nome não pode conter barras.';
      if (nomeNaListagem(t)) return `Já existe “${t}” aqui.`;
      return true;
    },
    confirmarTexto: 'Criar pasta',
  });
  if (!nome) return;
  const caminho = arq.pasta === '/' ? `/${nome}` : `${arq.pasta}/${nome}`;
  if (await chamar(null, 'pastaCriar', caminho)) { toast(`Pasta “${nome}” criada.`, 'ok'); carregarArquivos(); }
};
$('btImportar').onclick = async () => {
  let r = await chamarBruto($('btImportar'), 'importarArquivos', { destino: arq.pasta });
  if (!r.ok && String(r.error).startsWith('CONFLITO:')) {
    const esc = await janelaConflito(String(r.error).slice(9), arq.pasta);
    if (esc === 'renomear' || esc === 'substituir') {
      r = await chamarBruto($('btImportar'), 'importarArquivos', { destino: arq.pasta, reusarEscolha: true, ...(esc === 'renomear' ? { renomearAuto: true } : { sobrescrever: true }) });
    }
  }
  if (!r.ok) { toast(r.error, 'erro'); return; }
  if (r.data && r.data.length) { toast(`${r.data.length} arquivo(s) importado(s) para ${arq.pasta}.`, 'ok'); carregarArquivos(); }
};
$('btColar').onclick = async () => {
  let r = await chamarBruto($('btColar'), 'colar', { destino: arq.pasta });
  if (!r.ok && String(r.error).startsWith('CONFLITO:')) {
    const esc = await janelaConflito(String(r.error).slice(9), arq.pasta);
    if (esc === 'renomear' || esc === 'substituir') {
      r = await chamarBruto($('btColar'), 'colar', { destino: arq.pasta, ...(esc === 'renomear' ? { renomearAuto: true } : { sobrescrever: true }) });
    }
  }
  if (!r.ok) { toast(r.error, 'erro'); return; }
  toast(`${r.data.criados} item(ns) colados em ${arq.pasta}.`, 'ok');
  carregarArquivos();
};
$('btFavoritos').onclick = () => carregarArquivos({ favoritos: !arq.favoritos, lixeira: false, busca: '' });
$('btLixeira').onclick = () => carregarArquivos({ lixeira: !arq.lixeira, favoritos: false, busca: '' });
$('btEsvaziar').onclick = async () => {
  const total = ultimaListagem?.totalItens ?? 0;
  const ok = await confirmar({
    titulo: 'Esvaziar a lixeira?',
    texto: 'Isso apaga os arquivos DEFINITIVAMENTE do EliDisk. Não dá para desfazer.',
    detalhe: `${total} item(ns) na lixeira`,
    exigirTexto: 'EXCLUIR',
    confirmarTexto: 'Excluir permanentemente',
    perigo: true,
  });
  if (!ok) return;
  const n = await chamar($('btEsvaziar'), 'lixeiraEsvaziar');
  if (n !== null) { selecionados.clear(); toast(`Lixeira esvaziada (${n} arquivo(s)).`, 'ok'); carregarArquivos(); }
};

// =====================================================================
// ARQUIVOS — seleção, lote, arrastar e soltar
// =====================================================================
function nomeNaListagem(nome) {
  if (!ultimaListagem) return false;
  return [...(ultimaListagem.pastas || []), ...(ultimaListagem.itens || [])].some((i) => i.nome === nome);
}
function ligarSelecao(row, caminho) {
  const box = row.querySelector('.selBox input');
  if (!box) return;
  box.checked = selecionados.has(caminho);
  if (row.getAttribute('role') === 'row') row.setAttribute('aria-selected', String(box.checked));
  row.classList.toggle('sel', box.checked);
  box.addEventListener('change', () => {
    if (box.checked) selecionados.add(caminho); else selecionados.delete(caminho);
    if (row.getAttribute('role') === 'row') row.setAttribute('aria-selected', String(box.checked));
    row.classList.toggle('sel', box.checked);
    atualizarBulk();
  });
}
function atualizarBulk() {
  const bar = $('bulkBar');
  if (!bar) return;
  const n = selecionados.size;
  bar.classList.toggle('oculto', !n || arq.lixeira);
  $('bulkTexto').innerHTML = n ? `<b>${n}</b> selecionado(s)` : '';
}
function itensSelecionados() {
  const pastas = (ultimaListagem?.pastas || []).map((p) => ({ ...p, _pasta: true }));
  const itens = (ultimaListagem?.itens || []).map((a) => ({ ...a, _pasta: false }));
  return [...pastas, ...itens].filter((i) => selecionados.has(i.caminho));
}
async function copiarSelecionados() {
  if (!selecionados.size) return;
  const r = await chamar(null, 'arquivoCopiar', [...selecionados]);
  if (r !== null) { toast(`${r} item(ns) copiado(s). Abra a pasta de destino e use Colar.`, 'ok'); carregarArquivos(); }
}
async function excluirSelecionados() {
  const caminhos = [...selecionados];
  if (!caminhos.length) return;
  const itens = itensSelecionados();
  const nomes = itens.map((i) => i.nome);
  const lista = nomes.slice(0, 5).join(', ') + (nomes.length > 5 ? ` e mais ${nomes.length - 5}` : '');
  const ok = await confirmar({
    titulo: `Mover ${caminhos.length} item(ns) para a lixeira?`,
    texto: lista,
    detalhe: 'Você poderá restaurar cada item na Lixeira. Nada é apagado definitivamente agora.',
    confirmarTexto: 'Mover para a lixeira',
    perigo: true,
  });
  if (!ok) return;
  let n = 0;
  for (const c of caminhos) { if (await chamar(null, 'arquivoExcluir', c)) n++; }
  selecionados.clear();
  if (n) toast(`${n} item(ns) movido(s) para a lixeira.`, 'ok');
  carregarArquivos();
}
async function moverCopiarItens(caminhos, destino, copiarModo) {
  let escolha = null;
  let ok = 0;
  let falha = null;
  for (const c of caminhos) {
    const fn = copiarModo ? 'arquivoCopiarDireto' : 'arquivoMover';
    const base = { caminho: c, destino };
    let r = await chamarBruto(null, fn, base);
    if (!r.ok && String(r.error).startsWith('CONFLITO:')) {
      if (!escolha) escolha = await janelaConflito(String(r.error).slice(9), destino);
      if (escolha === 'renomear' || escolha === 'substituir') {
        r = await chamarBruto(null, fn, { ...base, ...(escolha === 'renomear' ? { renomearAuto: true } : { sobrescrever: true }) });
      }
    }
    if (r.ok) ok++; else falha = r.error;
  }
  if (ok) toast(`${ok} item(ns) ${copiarModo ? 'copiado(s)' : 'movido(s)'} para ${destino}.`, 'ok');
  if (falha) toast(falha, 'erro');
  selecionados.clear();
  carregarArquivos();
  return ok > 0;
}
$('btBulkLimpar').onclick = () => { selecionados.clear(); if (ultimaListagem) desenharArquivos(ultimaListagem); atualizarBulk(); };
$('btBulkCopiar').onclick = copiarSelecionados;
$('btBulkExcluir').onclick = excluirSelecionados;
$('btBulkFavoritar').onclick = async () => {
  let ok = 0;
  for (const c of [...selecionados]) { if (await chamar(null, 'arquivoFavoritar', { caminho: c, valor: true })) ok++; }
  if (ok) toast(`${ok} item(ns) favoritado(s).`, 'ok');
  carregarArquivos();
};
$('btBulkMover').onclick = async () => {
  if (!selecionados.size) return;
  const pastasTxt = (ultimaListagem?.pastas || []).map((p) => p.caminho).join(' · ');
  const destino = await pedirTexto({
    titulo: 'Mover selecionados para…',
    rotulo: 'Pasta de destino',
    valor: arq.pasta,
    dica: `Ex.: /Documentos — ou / para a raiz.${pastasTxt ? ' Pastas aqui: ' + pastasTxt : ''}`,
    validar: (v) => (v.trim().startsWith('/') ? true : 'Digite um caminho começando com / (ex.: /Documentos).'),
    confirmarTexto: 'Mover para cá',
  });
  if (destino === null) return;
  moverCopiarItens([...selecionados], destino, false);
};
$('btVisao').onclick = () => {
  visaoGrade = !visaoGrade;
  lsSet('elidisk.visao', visaoGrade ? 'grade' : 'lista');
  salvarWorkspaceArquivos();
  if (ultimaListagem) desenharArquivos(ultimaListagem);
  toast(visaoGrade ? 'Modo grade ativado.' : 'Modo lista ativado.', 'info');
};
$('btDesfazer').onclick = desfazerUltimaAcao;
$('btQuicklook').onclick = () => {
  const ativo = document.activeElement?.closest?.('.linhaT')?.dataset.caminho;
  abrirQuickLook(selecionados.values().next().value || ativo || '');
};

// ---- arrastar e soltar (interno + arquivos do Windows) ----
function destinoValido(destino) {
  if (!arrastoInterno || arq.lixeira) return false;
  const dest = destino || '/';
  for (const c of arrastoInterno.caminhos) {
    if (c === dest) return false;
    if (dest.startsWith(c + '/')) return false;
  }
  return true;
}
function ligarArrasto(row) {
  row.draggable = true;
  row.addEventListener('dragstart', (e) => {
    const c = row.dataset.caminho;
    const caminhos = selecionados.has(c) ? [...selecionados] : [c];
    arrastoInterno = { caminhos };
    try { e.dataTransfer.setData('text/plain', caminhos.join('\n')); e.dataTransfer.effectAllowed = 'copyMove'; } catch (err) {}
    row.classList.add('arrastando');
  });
  row.addEventListener('dragend', () => {
    row.classList.remove('arrastando');
    document.querySelectorAll('.dropOk,.dropNo,.dropArquivos').forEach((el) => el.classList.remove('dropOk', 'dropNo', 'dropArquivos'));
  });
}
function ligarDestino(el, destino) {
  if (!el) return;
  const resolver = () => (typeof destino === 'function' ? destino() : destino);
  const isRow = el.classList.contains('linhaT');
  el.addEventListener('dragover', (e) => {
    const types = e.dataTransfer ? [...(e.dataTransfer.types || [])] : [];
    if (types.includes('Files')) {
      e.preventDefault();
      if (isRow) el.classList.add('dropOk');
      if (el.id === 'arqTabela') el.classList.add('dropArquivos');
      return;
    }
    if (!arrastoInterno) return;
    e.preventDefault();
    const ok = destinoValido(resolver());
    if (isRow) {
      el.classList.toggle('dropOk', ok);
      el.classList.toggle('dropNo', !ok);
    } else {
      el.classList.toggle('dropOk', ok);
      el.classList.toggle('dropNo', !ok);
    }
    try { e.dataTransfer.dropEffect = ok ? (e.ctrlKey ? 'copy' : 'move') : 'none'; } catch (err) {}
  });
  el.addEventListener('dragleave', (e) => {
    if (e.currentTarget.contains(e.relatedTarget)) return;
    if (isRow) el.classList.remove('dropOk', 'dropNo');
    else el.classList.remove('dropOk', 'dropNo', 'dropArquivos');
  });
  el.addEventListener('drop', async (e) => {
    e.preventDefault();
    e.stopPropagation();
    const dest = resolver() || '/';
    if (isRow) el.classList.remove('dropOk', 'dropNo');
    else el.classList.remove('dropOk', 'dropNo', 'dropArquivos');
    const files = e.dataTransfer && e.dataTransfer.files && e.dataTransfer.files.length ? [...e.dataTransfer.files] : [];
    if (files.length) { importarSolto(files, dest); return; }
    if (!arrastoInterno) return;
    const caminhos = arrastoInterno.caminhos;
    const copiarModo = !!(e.ctrlKey || e.metaKey);
    const ok = destinoValido(dest);
    arrastoInterno = null;
    if (!ok) { toast('Não é possível mover para essa pasta.', 'aviso'); return; }
    moverCopiarItens(caminhos, dest, copiarModo);
  });
}
function bytesParaBase64(buf) {
  const b = new Uint8Array(buf);
  let bin = '';
  const CH = 32768;
  for (let i = 0; i < b.length; i += CH) bin += String.fromCharCode.apply(null, b.subarray(i, i + CH));
  return btoa(bin);
}
async function importarSolto(files, destino) {
  const LIMITE_SOLTO = 25 * 1024 * 1024;
  const pequenos = files.filter((f) => f.size <= LIMITE_SOLTO);
  const grandes = files.filter((f) => f.size > LIMITE_SOLTO);
  if (grandes.length) {
    await janelaInfo('Arquivos grandes demais para soltar', `<p>Estes arquivos são grandes e ficam de fora do arrastar e soltar:</p><p class="detalhe">${grandes.map((f) => esc(f.name) + ' (' + fmt(f.size) + ')').join('<br>')}</p><p class="dica">Use o botão “Adicionar arquivos” (ou copie pela unidade montada) para importar arquivos grandes.</p>`);
  }
  if (!pequenos.length) return;
  toast(`Importando ${pequenos.length} arquivo(s)…`, 'info');
  let escolha = null, ok = 0, falha = null;
  for (const f of pequenos) {
    const obj = { nome: f.name, destino, base64: bytesParaBase64(await f.arrayBuffer()) };
    let r = await chamarBruto(null, 'importarBytes', obj);
    if (!r.ok && String(r.error).startsWith('CONFLITO:')) {
      if (!escolha) escolha = await janelaConflito(String(r.error).slice(9), destino);
      if (escolha === 'renomear' || escolha === 'substituir') {
        r = await chamarBruto(null, 'importarBytes', { ...obj, ...(escolha === 'renomear' ? { renomearAuto: true } : { sobrescrever: true }) });
      }
    }
    if (r.ok) ok++; else falha = r.error;
  }
  if (ok) toast(`${ok} arquivo(s) importado(s) para ${destino}.`, 'ok');
  if (falha) toast(falha, 'erro');
  if (ok) carregarArquivos();
}
ligarDestino($('arqTabela'), () => arq.pasta);
window.addEventListener('dragover', (e) => e.preventDefault());
window.addEventListener('drop', (e) => e.preventDefault());
document.addEventListener('keydown', async (e) => {
  if (quickLookDialog?.open) {
    if (e.key === 'ArrowLeft') { e.preventDefault(); navegarQuickLook(-1); }
    else if (e.key === 'ArrowRight') { e.preventDefault(); navegarQuickLook(1); }
    return;
  }
  if (telaAtual !== 'arquivos' || janelaEstado || notificacoesEstado || $('midiaModal')) return;
  const alvo = e.target;
  const checkbox = alvo?.matches?.('input[type="checkbox"]');
  if (alvo && !checkbox && (alvo.tagName === 'INPUT' || alvo.tagName === 'TEXTAREA' || alvo.tagName === 'SELECT' || alvo.isContentEditable)) return;
  if (checkbox) return;
  const mod = e.ctrlKey || e.metaKey;
  if ((e.key === 'Delete' || e.key === 'Backspace') && !checkbox && alvo?.closest?.('button, a, [tabindex]')) return;
  if ((e.key === 'Delete' || e.key === 'Backspace') && selecionados.size && !arq.lixeira) { e.preventDefault(); excluirSelecionados(); }
  else if (mod && e.key.toLowerCase() === 'c' && selecionados.size) { e.preventDefault(); copiarSelecionados(); }
  else if (mod && e.key.toLowerCase() === 'v') { e.preventDefault(); $('btColar').click(); }
  else if (mod && e.key.toLowerCase() === 'z') { e.preventDefault(); if (!$('btDesfazer').disabled) desfazerUltimaAcao(); }
  else if (e.key === ' ' && !mod && !alvo?.closest?.('button, a')) {
    const caminho = selecionados.values().next().value || alvo?.closest?.('.linhaT')?.dataset.caminho;
    if (caminho) { e.preventDefault(); abrirQuickLook(caminho); }
  }
});

// =====================================================================
// FERRAMENTAS
// =====================================================================
let ferrAtual = 'contas';
let botEditando = null;
let driveAtual = { remote: '', pasta: '', itens: [] };
const transfNavegacao = { origem: '', destino: '' };
const transfSeq = { origem: 0, destino: 0 };
let assinContas = '';
let assinBots = '';
let mcpCarregado = false;

function mostrarFerramenta(qual) {
  ferrAtual = qual;
  atualizarEstadoAbas('.aba[data-ferr]', 'ferr', qual);
  document.querySelectorAll('.painelF').forEach((p) => p.classList.add('oculto'));
  const painel = { contas: 'ferrContas', clone: 'ferrClone', bots: 'ferrBots', drive: 'ferrDrive', mcp: 'ferrMcp' }[qual];
  if (painel) $(painel).classList.remove('oculto');
  carregarFerramenta(qual);
}
document.querySelectorAll('.aba[data-ferr]').forEach((b) => b.addEventListener('click', () => mostrarFerramenta(b.dataset.ferr)));
configurarNavegacaoAbas($('abasF'), '.aba[data-ferr]', (tab) => tab.click());

function carregarFerramenta(qual) {
  if (qual === 'contas') { assinContas = ''; if (estado) renderContas(estado.contas || []); carregarContaTransferencia(); }
  if (qual === 'bots') { assinBots = ''; if (estado) renderBots(estado.bots || []); }
  if (qual === 'clone' && estado) renderClone(estado.clone);
  if (qual === 'drive') carregarDrive();
  if (qual === 'mcp') carregarMcp();
}

function renderFerramentas(s) {
  if (telaAtual !== 'ferramentas') return;
  if (ferrAtual === 'contas') {
    renderContas(s.contas || []);
    renderContasTransferencias(s.transferenciasContas || []);
  }
  if (ferrAtual === 'bots') renderBots(s.bots || []);
  if (ferrAtual === 'clone') renderClone(s.clone);
}

// ---- contas ----
function renderContas(lista) {
  const assin = JSON.stringify(lista);
  if (assin === assinContas) return;
  assinContas = assin;
  const el = $('listaContas');
  if (!lista.length) {
    const btn = criarBtn('Adicionar conta', 'prim', () => { $('contaNome').scrollIntoView({ behavior: 'smooth', block: 'center' }); $('contaNome').focus(); });
    el.replaceChildren(renderVazioEstado('contas', 'Nenhuma conta', 'Adicione a primeira conta abaixo.', btn));
    return;
  }
  el.innerHTML = '';
  for (const c of lista) {
    const row = document.createElement('div');
    row.className = 'conv';
    row.innerHTML = '<span class="info"><b></b><small></small></span><span class="tag"></span><span class="acoesLinha"></span>';
    row.querySelector('b').textContent = c.nome + (c.ativa ? ' (ativa)' : '');
    row.querySelector('small').textContent = `${c.telefone} · ${c.sessaoSalva ? 'sessão salva' : 'sem sessão'} · último uso ${quando(c.ultimoUso) || '—'}`;
    row.querySelector('.tag').textContent = c.ativa ? 'em uso' : c.temApiHash ? 'MTProto configurado' : 'demonstração';
    const ac = row.querySelector('.acoesLinha');
    if (!c.ativa) ac.appendChild(botaoLinha('Ativar', async () => { if (await chamar(null, 'contaSelecionar', c.id)) { toast('Conta ativa: ' + c.nome); assinContas = ''; } }));
    ac.appendChild(botaoLinha('Renomear', async () => {
      const nome = await pedirTexto({
        titulo: 'Renomear conta',
        rotulo: 'Novo nome',
        valor: c.nome,
        validar: (v) => (v.trim() ? true : 'Digite um nome para a conta.'),
        confirmarTexto: 'Renomear',
      });
      if (nome && await chamar(null, 'contaRenomear', { id: c.id, nome })) { assinContas = ''; }
    }));
    ac.appendChild(botaoLinha('API', async () => {
      const apiId = await pedirTexto({
        titulo: 'Credenciais MTProto',
        rotulo: 'api_id (my.telegram.org)',
        valor: c.apiId || '',
        dica: 'Fica salvo só neste computador, cifrado com o DPAPI do Windows.',
        confirmarTexto: 'Continuar',
      });
      if (apiId === null) return;
      const apiHash = await pedirTexto({
        titulo: 'Credenciais MTProto',
        rotulo: 'api_hash',
        valor: '',
        tipo: 'password',
        dica: 'Deixe vazio para manter a atual.',
        confirmarTexto: 'Salvar credenciais',
      });
      if (apiHash === null) return;
      if (await chamar(null, 'contaDefinirApi', { id: c.id, apiId, apiHash })) toast('Credenciais salvas (cifradas).', 'ok');
    }));
    ac.appendChild(botaoLinha('Remover', async () => {
      const ok = await confirmar({
        titulo: 'Remover conta?',
        texto: `Remover “${c.nome}” do EliDisk?`,
        detalhe: 'A sessão salva desta conta será apagada deste computador. As mensagens no Telegram não são tocadas — para voltar, cadastre a conta e entre de novo.',
        confirmarTexto: 'Remover conta',
        perigo: true,
      });
      if (!ok) return;
      if (await chamar(null, 'contaRemover', c.id)) { toast('Conta removida.', 'ok'); assinContas = ''; }
    }, true));
    el.appendChild(row);
  }
}
$('btContaAdd').onclick = async () => {
  const r = await chamar($('btContaAdd'), 'contaAdicionar', {
    nome: $('contaNome').value, telefone: $('contaTel').value,
    apiId: $('contaApiId').value, apiHash: $('contaApiHash').value,
  });
  if (r) {
    toast('Conta adicionada.');
    $('contaNome').value = ''; $('contaTel').value = ''; $('contaApiId').value = ''; $('contaApiHash').value = '';
    assinContas = '';
  }
};

// ---- transferir entre contas do Telegram ----
let assinCtf = '';
function preencherSelect(sel, itens, valorAtual, textoVazio) {
  sel.innerHTML = '';
  if (!itens.length) {
    const o = document.createElement('option');
    o.value = '';
    o.textContent = textoVazio;
    sel.appendChild(o);
    return;
  }
  for (const it of itens) {
    const o = document.createElement('option');
    o.value = it.valor;
    o.textContent = it.texto;
    sel.appendChild(o);
  }
  if (valorAtual && itens.some((i) => i.valor === valorAtual)) sel.value = valorAtual;
}

async function carregarContaArquivos() {
  const sa = $('ctfArquivo');
  if (!sa) return;
  const busca = ($('ctfBusca') ? $('ctfBusca').value : '').trim();
  const arquivos = await chamar(null, 'contaArquivos', { busca });
  if (!arquivos) return;
  const itensArq = arquivos.map((a) => ({
    valor: a.caminho,
    texto: `${a.nome} · ${a.tamanhoTexto}`,
  }));
  preencherSelect(sa, itensArq, sa.value, busca ? '— nenhum arquivo encontrado —' : '— nenhum arquivo no Telegram —');
}

async function carregarContaTransferencia() {
  const so = $('ctfOrigem');
  const sd = $('ctfDestino');
  const sa = $('ctfArquivo');
  if (!so || !sd || !sa) return;
  const contas = (estado && estado.contas) || [];
  const itensConta = contas.map((c) => ({
    valor: c.id,
    texto: `${c.nome}${c.conectada ? '' : ' (desconectada)'}`,
  }));
  const vo = so.value || (contas[0] && contas[0].id) || '';
  preencherSelect(so, itensConta, vo, '— nenhuma conta —');
  const vd = sd.value || ((contas.find((c) => c.id !== so.value) || contas[0] || {}).id || '');
  preencherSelect(sd, itensConta, vd, '— nenhuma conta —');
  await carregarContaArquivos();
  renderContasTransferencias((estado && estado.transferenciasContas) || []);
}

function renderContasTransferencias(lista) {
  const el = $('ctfLista');
  if (!el) return;
  const assin = JSON.stringify(lista);
  if (assin === assinCtf) return;
  assinCtf = assin;
  if (!lista.length) {
    el.replaceChildren(renderVazioEstado('transferencias', 'Nenhuma transferência entre contas', 'Selecione um arquivo, origem e destino para começar.'));
    return;
  }
  el.innerHTML = '';
  for (const j of lista) {
    const rodando = j.fase === 'baixando' || j.fase === 'enviando';
    const pct = j.total ? Math.min(100, (j.feito / j.total) * 100) : (j.fase === 'concluida' ? 100 : 0);
    const faseTxt = {
      baixando: 'Baixando', enviando: 'Enviando',
      concluida: 'Concluída', erro: 'Erro', cancelada: 'Cancelada',
    }[j.fase] || j.fase;
    const classe = j.fase === 'concluida' ? 'concluida' : j.fase === 'erro' ? 'erro' : j.fase === 'cancelada' ? 'cancelada' : 'rodando';
    const tipoClasse = ['enviando', 'baixando', 'concluida', 'erro', 'cancelada'].includes(j.fase) ? j.fase : '';
    const faseIcone = j.fase === 'enviando'
      ? '<svg aria-hidden="true" focusable="false" class="ico" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 19V5"/><path d="m5 12 7-7 7 7"/></svg>'
      : j.fase === 'baixando'
        ? '<svg aria-hidden="true" focusable="false" class="ico" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 5v14"/><path d="m5 12 7 7 7-7"/></svg>'
        : j.fase === 'concluida'
          ? '<svg aria-hidden="true" focusable="false" class="ico" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="m5 12 4 4L19 6"/></svg>'
          : j.fase === 'erro'
            ? '<svg aria-hidden="true" focusable="false" class="ico" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="9"/><path d="M12 7v6M12 16h.01"/></svg>'
            : '<svg aria-hidden="true" focusable="false" class="ico" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="m18 6-12 12M6 6l12 12"/></svg>';
    const item = document.createElement('div');
    item.className = 'transfItem st-' + classe;
    item.innerHTML = `
      <span class="transfTipo ${tipoClasse}">${faseIcone}<span class="transfFase"></span></span>
      <div class="transfContaInfo"><span class="transfNome"><span class="transfNomeTexto"></span></span><span class="transfRota"></span></div>
      <div class="transfMeta">
        <div class="transfBarra" role="progressbar" aria-valuemin="0" aria-valuemax="100" aria-valuenow="${Math.round(pct)}" aria-valuetext="${Math.round(pct)}% concluído"><div class="transfBarraFill" style="width:${pct.toFixed(1)}%"></div></div>
        <div class="transfMetaLinha"><span class="transfVolume"><strong>${Math.round(pct)}%</strong> ${fmt(j.feito || 0)} / ${fmt(j.total || 0)}</span></div>
      </div>
      <div class="transfAcoes"></div>`;
    item.querySelector('.transfFase').textContent = faseTxt;
    item.querySelector('.transfNomeTexto').textContent = j.nome;
    item.querySelector('.transfNome').title = j.caminhoVirtual || j.nome;
    item.querySelector('.transfRota').textContent = `${j.origemNome} → ${j.destinoNome}`;
    item.querySelector('.transfRota').title = `${j.origemNome} → ${j.destinoNome}`;
    item.querySelector('.transfBarra').setAttribute('aria-label', `Progresso da transferência de ${j.nome}`);
    const ac = item.querySelector('.transfAcoes');
    if (rodando) {
      ac.appendChild(criarBtn('Cancelar', 'sec sm', () => cancelarContaTransferencia(j.id)));
    } else if (j.fase !== 'concluida') {
      ac.appendChild(criarBtn('Retomar', 'prim sm', () => retomarContaTransferencia(j.id), null, 'play'));
      ac.appendChild(criarBtn('', 'danger sm ico', () => limparContaTransferencia(j.id), 'Remover', 'delete'));
    } else {
      ac.appendChild(criarBtn('', 'danger sm ico', () => limparContaTransferencia(j.id), 'Remover', 'delete'));
    }
    el.appendChild(item);
  }
}

async function transferirEntreContas() {
  const caminho = $('ctfArquivo').value;
  const origem = $('ctfOrigem').value;
  const destino = $('ctfDestino').value;
  if (!caminho) { toast('Escolha um arquivo que já esteja no Telegram.', 'aviso'); return; }
  if (!origem || !destino) { toast('Escolha as contas de origem e destino.', 'aviso'); return; }
  if (origem === destino) { toast('Escolha contas diferentes para origem e destino.', 'aviso'); return; }
  const nomeArq = ($('ctfArquivo').selectedOptions[0] || {}).textContent || caminho;
  const nomeOrig = ($('ctfOrigem').selectedOptions[0] || {}).textContent || origem;
  const nomeDest = ($('ctfDestino').selectedOptions[0] || {}).textContent || destino;
  const ok = await confirmar({
    titulo: 'Transferir entre contas?',
    texto: 'O EliDisk baixa o arquivo da conta de origem e reenvia para as Mensagens salvas da conta de destino. As duas precisam estar conectadas.',
    detalhe: `${nomeArq}\n${nomeOrig} → ${nomeDest}`,
    confirmarTexto: 'Transferir agora',
  });
  if (!ok) return;
  const r = await chamar($('btCtfTransferir'), 'contaTransferir', { caminho, origem, destino });
  if (r) { toast('Transferência entre contas iniciada.', 'ok'); assinCtf = ''; }
}

async function cancelarContaTransferencia(id) {
  if (await chamar(null, 'contaTransferirCancelar', id)) toast('Transferência entre contas cancelada.', 'aviso');
}
async function retomarContaTransferencia(id) {
  const r = await chamar(null, 'contaTransferirRetomar', id);
  if (r) { toast(r.jaRodando ? 'Esta transferência já está rodando.' : 'Retomando transferência...', 'ok'); assinCtf = ''; }
}
async function limparContaTransferencia(id) {
  if (await chamar(null, 'contaTransferirLimpar', id)) { assinCtf = ''; if (estado) render(estado); }
}
$('btCtfTransferir').onclick = transferirEntreContas;
$('btCtfTrocar').onclick = () => {
  const a = $('ctfOrigem').value;
  $('ctfOrigem').value = $('ctfDestino').value;
  $('ctfDestino').value = a;
};
let ctfBuscaTimer = null;
$('ctfBusca').addEventListener('input', () => {
  clearTimeout(ctfBuscaTimer);
  ctfBuscaTimer = setTimeout(carregarContaArquivos, 300);
});

// ---- clonagem ----
let ultimoCloneStatus = '';
function renderClone(c) {
  const st = $('cloneStatus');
  const barra = $('cloneBarra');
  const log = $('cloneLog');
  if (!c) {
    $('btClonar').disabled = false;
    $('btCloneCancelar').disabled = true;
    if (ultimoCloneStatus !== 'vazio') { st.textContent = 'Nenhuma clonagem em andamento.'; barra.style.width = '0%'; log.textContent = ''; ultimoCloneStatus = 'vazio'; }
    return;
  }
  $('btClonar').disabled = c.status === 'rodando';
  $('btCloneCancelar').disabled = c.status !== 'rodando';
  const pct = Math.max(0, Math.min(100, c.progresso || 0));
  st.textContent = `${c.tipo} · ${c.status} · ${c.feitos}/${c.total} (${pct.toFixed(0)}%)`;
  barra.style.width = pct.toFixed(1) + '%';
  log.textContent = (c.logs || []).join('\n');
  log.scrollTop = log.scrollHeight;
  ultimoCloneStatus = c.status;
}
$('btClonar').onclick = async () => {
  const ok = await confirmar({
    titulo: 'Iniciar clonagem?',
    texto: 'Uma clonagem pode demorar bastante em contas grandes e não deve ser iniciada duas vezes.',
    detalhe: `${$('cloneTipo').selectedOptions[0]?.textContent || $('cloneTipo').value} · ${$('cloneOrigem').value.trim() || '(origem)'} → ${$('cloneDestino').value.trim() || '(destino)'} · mensagens: ${$('cloneMensagens').checked ? 'sim' : 'não'} · mídias: ${$('cloneMidias').checked ? 'sim' : 'não'}`,
    confirmarTexto: 'Iniciar clonagem',
  });
  if (!ok) return;
  const r = await chamar($('btClonar'), 'clonarIniciar', {
    tipo: $('cloneTipo').value,
    origem: $('cloneOrigem').value,
    destino: $('cloneDestino').value,
    mensagens: $('cloneMensagens').checked,
    midias: $('cloneMidias').checked,
  });
  if (r) { toast('Clonagem iniciada.'); renderClone(r); }
};
$('btCloneCancelar').onclick = async () => {
  if (await chamar($('btCloneCancelar'), 'clonarCancelar')) toast('Clonagem cancelada.');
};

// ---- bots ----
function renderBots(lista) {
  const assin = JSON.stringify(lista) + '|' + ($('botFiltro')?.value || '');
  if (assin === assinBots) return;
  assinBots = assin;
  const el = $('listaBots');
  const ativos = lista.filter((b) => b.ativo).length;
  const validados = lista.filter((b) => b.ultimoOk).length;
  const comErro = lista.filter((b) => b.ultimoErro).length;
  const resumo = $('botsResumo');
  if (resumo) resumo.textContent = lista.length ? `${ativos} ativo(s) · ${validados} validado(s) · ${comErro} com erro` : '';
  const filtro = ($('botFiltro')?.value || '').trim().toLowerCase();
  const visiveis = filtro ? lista.filter((b) => (b.nome + ' ' + (b.username || '')).toLowerCase().includes(filtro)) : lista;
  if (!lista.length) {
    const btn = criarBtn('Cadastrar bot', 'prim', () => { limparFormBot(); $('botNome').scrollIntoView({ behavior: 'smooth', block: 'center' }); setTimeout(() => $('botNome').focus(), 250); });
    el.replaceChildren(renderVazioEstado('bots', 'Nenhum bot', 'Crie um no @BotFather e cadastre abaixo.', btn));
    return;
  }
  if (!visiveis.length) { el.replaceChildren(renderVazioEstado('bots', 'Nenhum bot encontrado', 'Tente outro termo de filtro.')); return; }
  el.innerHTML = '';
  for (const b of visiveis) {
    const row = document.createElement('div');
    row.className = 'conv';
    row.innerHTML = '<span class="info"><b></b><small></small><small class="erroBot"></small></span><span class="tag"></span><span class="acoesLinha"></span>';
    const dotCls = !b.ativo ? '' : b.ultimoOk ? 'ok' : 'warn';
    row.querySelector('b').innerHTML = `<span class="pontoStat ${dotCls}"></span>${esc(b.nome)}${b.username ? ` (@${esc(b.username)})` : ''}`;
    row.querySelector('small').textContent = `Token ${b.tokenMascarado} · ${b.comandos.length} comando(s)${b.chatPadrao ? ' · chat ' + b.chatPadrao : ''}`;
    const erro = row.querySelector('.erroBot');
    if (b.ultimoErro) { erro.textContent = 'Último erro: ' + b.ultimoErro; erro.style.color = 'var(--rosa)'; }
    else if (b.ultimoTeste) { erro.textContent = b.ultimoOk ? `Validado em ${quando(b.ultimoTeste)}` : 'Ainda não validado'; }
    row.querySelector('.tag').textContent = b.ativo ? 'ativo' : 'inativo';
    row.querySelector('.tag').classList.toggle('off', !b.ativo);
    const ac = row.querySelector('.acoesLinha');
    ac.appendChild(botaoLinha('Editar', () => editarBot(b)));
    ac.appendChild(botaoLinha('Testar', () => testarBot(b)));
    ac.appendChild(botaoLinha('Comandos', async () => {
      if (await chamar(null, 'botSincronizarComandos', b.id)) toast('Comandos registrados no Telegram.');
    }));
    ac.appendChild(botaoLinha('Excluir', async () => {
      const ok = await confirmar({
        titulo: 'Excluir bot?',
        texto: `Excluir o bot “${b.nome}” do EliDisk?`,
        detalhe: 'O token salvo será apagado deste computador. O bot no Telegram continua existindo — para religar, cadastre o token de novo.',
        confirmarTexto: 'Excluir bot',
        perigo: true,
      });
      if (!ok) return;
      if (await chamar(null, 'botExcluir', b.id)) { toast('Bot excluído.', 'ok'); assinBots = ''; }
    }, true));
    el.appendChild(row);
  }
}
function editarBot(b) {
  botEditando = b.id;
  $('botFormTitulo').textContent = 'Editar bot';
  $('botNome').value = b.nome;
  $('botToken').value = '';
  $('botToken').placeholder = 'Deixe vazio para manter o token atual';
  $('botChat').value = b.chatPadrao || '';
  $('botComandos').value = (b.comandos || []).join('\n');
  $('botAtivo').checked = !!b.ativo;
}
$('btBotSalvar').onclick = async () => {
  const r = await chamar($('btBotSalvar'), 'botSalvar', {
    id: botEditando || '',
    nome: $('botNome').value,
    token: $('botToken').value,
    chatPadrao: $('botChat').value,
    comandos: $('botComandos').value.split('\n').map((l) => l.trim()).filter(Boolean),
    ativo: $('botAtivo').checked,
  });
  if (r) { toast(botEditando ? 'Bot atualizado.' : 'Bot criado.'); limparFormBot(); assinBots = ''; }
};
$('btBotCancelar').onclick = limparFormBot;
$('botFiltro').addEventListener('input', () => { assinBots = ''; if (estado) renderBots(estado.bots || []); });
$('btBotNovo').onclick = () => { limparFormBot(); $('botNome').scrollIntoView({ behavior: 'smooth', block: 'center' }); setTimeout(() => $('botNome').focus(), 250); };
function limparFormBot() {
  botEditando = null;
  $('botFormTitulo').textContent = 'Novo bot';
  $('botNome').value = ''; $('botToken').value = ''; $('botToken').placeholder = '123456:ABC...';
  $('botChat').value = ''; $('botComandos').value = ''; $('botAtivo').checked = true;
}
async function testarBot(b) {
  const chat = await pedirTexto({
    titulo: 'Testar bot',
    rotulo: 'Chat para o teste (opcional)',
    valor: b.chatPadrao || '',
    dica: 'Deixe vazio para só validar o token, ou informe @canal/ID para enviar uma mensagem de teste.',
    confirmarTexto: 'Testar',
  });
  if (chat === null) return;
  const r = await chamar(null, 'botTestar', { id: b.id, chat, texto: chat ? 'Teste do EliDisk' : '' });
  if (r) { toast(`Bot @${(r.info && r.info.username) || b.username || 'bot'} validado${r.enviado ? ' e mensagem enviada' : ''}.`); assinBots = ''; }
}

// ---- google drive ----
async function carregarDrive() {
  const st = $('driveStatus');
  st.textContent = 'Verificando rclone...';
  const s = await chamar(null, 'driveStatus');
  if (!s) { st.textContent = 'Não foi possível consultar o rclone.'; return; }
  const sel = $('driveRemote');
  const atuais = [...new Set([...(s.remotes || []), s.remote].filter(Boolean))];
  const preencherRemote = (alvo, selecionado) => {
    alvo.replaceChildren();
    if (!atuais.length) {
      const vazio = document.createElement('option');
      vazio.value = ''; vazio.textContent = '— nenhum remote —'; alvo.appendChild(vazio);
      return;
    }
    for (const remote of atuais) {
      const opcao = document.createElement('option');
      opcao.value = remote; opcao.textContent = remote; alvo.appendChild(opcao);
    }
    alvo.value = atuais.includes(selecionado) ? selecionado : atuais[0];
  };
  const remoteDriveAnterior = sel.value;
  preencherRemote(sel, s.remote || remoteDriveAnterior);
  driveAtual.remote = sel.value || s.remote || '';
  // selects de transferência entre drives
  const so = $('transfOrigemRemote');
  const sd = $('transfDestinoRemote');
  if (so && sd) {
    const valorOrigem = so.value || s.remote || atuais[0] || '';
    const valorDestino = sd.value || atuais.find((r) => r !== valorOrigem) || atuais[0] || '';
    preencherRemote(so, valorOrigem);
    preencherRemote(sd, valorDestino);
    if (so.value !== valorOrigem) transfNavegacao.origem = '';
    if (sd.value !== valorDestino) transfNavegacao.destino = '';
  }
  if (!driveAtual.pasta && s.pasta) { driveAtual.pasta = s.pasta; $('drivePasta').value = s.pasta; }
  st.textContent = s.rcloneOk
    ? `${s.versao || 'rclone'} · ${s.configurado ? 'remote ' + s.remote + ' pronto' : 'configure um remote do tipo drive'}`
    : 'rclone.exe não encontrado. Coloque em resources\\vendor ou instale o rclone.';
  if (s.configurado) listarDrive();
  if (s.rcloneOk && atuais.length) {
    listarTransferencia('origem');
    listarTransferencia('destino');
  }
}

const transfPainel = {
  origem: { remote: 'transfOrigemRemote', campo: 'transfOrigemCaminho', lista: 'transfOrigemLista', path: 'transfOrigemPath', pasta: 'btTransfOrigemPasta' },
  destino: { remote: 'transfDestinoRemote', campo: 'transfDestinoCaminho', lista: 'transfDestinoLista', path: 'transfDestinoPath', pasta: 'btTransfDestinoPasta' },
};

async function listarTransferencia(lado, botao) {
  const cfg = transfPainel[lado];
  const sequencia = ++transfSeq[lado];
  const lista = $(cfg.lista);
  const remote = $(cfg.remote).value;
  const caminho = transfNavegacao[lado];
  $(cfg.path).textContent = caminho ? `/${caminho}` : '/';
  if (!remote) {
    lista.replaceChildren(renderVazioEstado('drives', 'Escolha um remote', 'Configure um remote do rclone para navegar.'));
    return;
  }
  lista.replaceChildren(renderVazioEstado('drives', 'Carregando…', ''));
  const itens = await chamar(botao || null, 'driveListar', { remote, caminho });
  if (sequencia !== transfSeq[lado]) return;
  if (!itens) {
    lista.replaceChildren(renderVazioEstado('drives', 'Não foi possível listar', 'Confira o remote e tente atualizar.'));
    return;
  }
  if (!itens.length) {
    lista.replaceChildren(renderVazioEstado('drives', 'Pasta vazia', 'Nenhum item neste local.'));
    return;
  }
  const fragmento = document.createDocumentFragment();
  for (const item of itens) {
    const linha = document.createElement('div');
    linha.className = 'drivePaneRow';
    linha.setAttribute('role', 'listitem');
    const nome = document.createElement('span');
    nome.className = 'drivePaneNome';
    nome.textContent = `${item.pasta ? '▰ ' : '· '}${item.nome}`;
    nome.title = item.caminho;
    const meta = document.createElement('span');
    meta.className = 'drivePaneMeta';
    meta.textContent = item.pasta ? 'Pasta' : fmt(item.tamanho);
    const acoes = document.createElement('div');
    acoes.className = 'drivePaneAcoes';
    if (item.pasta) {
      acoes.appendChild(botaoLinha('Abrir', () => {
        transfNavegacao[lado] = item.caminho;
        listarTransferencia(lado);
      }));
      if (lado === 'origem') acoes.appendChild(botaoLinha('Usar', () => {
        $(cfg.campo).value = item.caminho;
        linha.classList.add('selecionado');
      }));
    } else if (lado === 'origem') {
      acoes.appendChild(botaoLinha('Selecionar', () => {
        $(cfg.campo).value = item.caminho;
        lista.querySelectorAll('.drivePaneRow.selecionado').forEach((x) => x.classList.remove('selecionado'));
        linha.classList.add('selecionado');
      }));
    }
    linha.append(nome, meta, acoes);
    fragmento.appendChild(linha);
  }
  lista.replaceChildren(fragmento);
}

function subirTransferencia(lado) {
  const partes = transfNavegacao[lado].split('/').filter(Boolean);
  partes.pop();
  transfNavegacao[lado] = partes.join('/');
  listarTransferencia(lado);
}

function usarPastaTransferencia(lado) {
  $(transfPainel[lado].campo).value = transfNavegacao[lado];
}

$('btTransfOrigemPasta').onclick = () => usarPastaTransferencia('origem');
$('btTransfDestinoPasta').onclick = () => usarPastaTransferencia('destino');
$('btTransfOrigemListar').onclick = () => listarTransferencia('origem', $('btTransfOrigemListar'));
$('btTransfDestinoListar').onclick = () => listarTransferencia('destino', $('btTransfDestinoListar'));
$('btTransfOrigemAcima').onclick = () => subirTransferencia('origem');
$('btTransfDestinoAcima').onclick = () => subirTransferencia('destino');
$('transfOrigemRemote').onchange = () => { transfNavegacao.origem = ''; $('transfOrigemCaminho').value = ''; listarTransferencia('origem'); };
$('transfDestinoRemote').onchange = () => { transfNavegacao.destino = ''; $('transfDestinoCaminho').value = ''; listarTransferencia('destino'); };
async function listarDrive() {
  const remote = $('driveRemote').value;
  const caminho = $('drivePasta').value.trim();
  if (!remote) { toast('Configure um remote do Google Drive primeiro.', true); return; }
  const itens = await chamar($('btDriveListar'), 'driveListar', { remote, caminho });
  if (!itens) return;
  driveAtual = { remote, pasta: caminho, itens };
  const tab = $('driveTabela');
  tab.innerHTML = '';
  if (!itens.length) { tab.replaceChildren(renderVazioEstado('drives', 'Pasta vazia', 'Pasta vazia (ou sem permissão).')); return; }
  for (const it of itens) {
    const row = document.createElement('div');
    row.className = 'linhaT';
    row.innerHTML = '<div class="icone"></div><div class="nomeArq"></div><div class="meta"></div><div class="acoesLinha"></div>';
    row.querySelector('.icone').textContent = it.pasta ? 'DIR' : icone(it.nome);
    if (it.pasta) row.querySelector('.icone').classList.add('pasta');
    row.querySelector('.nomeArq').textContent = it.nome;
    if (it.pasta) row.querySelector('.nomeArq').onclick = () => { $('drivePasta').value = it.caminho; listarDrive(); };
    row.querySelector('.meta').textContent = it.pasta ? 'pasta' : fmt(it.tamanho);
    const ac = row.querySelector('.acoesLinha');
    ac.appendChild(botaoLinha(it.pasta ? 'Abrir' : 'Copiar', async () => {
      if (it.pasta) { $('drivePasta').value = it.caminho; listarDrive(); return; }
      await copiarDoDrive(it.caminho);
    }));
    if (!it.pasta) ac.appendChild(botaoLinha('Copiar pasta atual', () => copiarDoDrive(caminho)));
    tab.appendChild(row);
  }
}
async function copiarDoDrive(caminho) {
  const destino = $('driveDestino').value.trim() || '/Google Drive';
  const r = await chamar(null, 'driveCopiar', { remote: $('driveRemote').value, caminho, destino });
  if (r) toast(`${r.copiados} arquivo(s) copiados do Drive para ${r.destino}.`);
}
$('btDriveAtualizar').onclick = carregarDrive;
$('btDriveListar').onclick = listarDrive;
$('btDriveAcima').onclick = () => {
  const atual = $('drivePasta').value.trim().replace(/^\/+|\/+$/g, '');
  const partes = atual.split('/').filter(Boolean);
  partes.pop();
  $('drivePasta').value = partes.join('/');
  listarDrive();
};
$('btDriveCopiar').onclick = async () => {
  const pasta = $('drivePasta').value.trim();
  const ok = await confirmar({
    titulo: 'Copiar pasta do Google Drive?',
    texto: 'Os arquivos serão baixados para um cache temporário e importados para o índice do Telegram.',
    detalhe: `${pasta || '(raiz do Drive)'} → ${$('driveDestino').value.trim() || '/Google Drive'}`,
    confirmarTexto: 'Copiar para o EliDisk',
  });
  if (!ok) return;
  copiarDoDrive(pasta);
};
$('btDriveConfig').onclick = async () => { if (await chamar($('btDriveConfig'), 'driveConfigurar')) toast('Assistente do rclone aberto. Crie um remote do tipo drive.'); };

// ---- transferir entre drives (rclone remote → remote) ----
async function transferirEntreDrives() {
  const origemRemote = $('transfOrigemRemote').value;
  const destinoRemote = $('transfDestinoRemote').value;
  if (!origemRemote || !destinoRemote) { toast('Escolha os remotes de origem e destino.', 'aviso'); return; }
  const origemCaminho = $('transfOrigemCaminho').value.trim();
  const destinoCaminho = $('transfDestinoCaminho').value.trim();
  const mover = $('transfMover').checked;
  const ok = await confirmar({
    titulo: mover ? 'Mover entre drives?' : 'Copiar entre drives?',
    texto: mover
      ? 'Os arquivos serão transferidos para o destino e removidos da origem.'
      : 'Os arquivos serão copiados para o destino; a origem permanece intacta.',
    detalhe: `${origemRemote}:${origemCaminho || '/'} → ${destinoRemote}:${destinoCaminho || '/'}`,
    confirmarTexto: mover ? 'Mover agora' : 'Copiar agora',
  });
  if (!ok) return;
  const st = $('transfStatus');
  st.textContent = 'Transferindo… isso pode demorar.';
  const r = await chamar($('btDriveTransferir'), 'driveTransferir', {
    origemRemote, origemCaminho, destinoRemote, destinoCaminho, mover,
  });
  if (!r) { st.textContent = 'Falhou. Veja o Registro para detalhes.'; return; }
  const n = r.transferidos || 0;
  const b = fmt(r.bytes || 0);
  st.textContent = `${n} arquivo(s) ${mover ? 'movidos' : 'copiados'} · ${b} · destino ${r.destino}`;
  toast(`${n} arquivo(s) ${mover ? 'movidos' : 'copiados'} (${b}).`, 'ok');
}
$('btDriveTransferir').onclick = transferirEntreDrives;
$('btDriveTrocar').onclick = () => {
  const a = $('transfOrigemRemote').value;
  $('transfOrigemRemote').value = $('transfDestinoRemote').value;
  $('transfDestinoRemote').value = a;
  const ca = $('transfOrigemCaminho').value;
  $('transfOrigemCaminho').value = $('transfDestinoCaminho').value;
  $('transfDestinoCaminho').value = ca;
  const na = transfNavegacao.origem;
  transfNavegacao.origem = transfNavegacao.destino;
  transfNavegacao.destino = na;
  listarTransferencia('origem');
  listarTransferencia('destino');
};

// ---- mcp ----
async function carregarMcp() {
  const s = await chamar(null, 'about');
  if (!s) return;
  mcpCarregado = true;
  const m = s.mcp || {};
  $('mcpStatus').textContent = m.ativo
    ? `Servidor MCP pronto · ${m.ferramentas} ferramentas · comando: ${m.comando} ${m.args.join(' ')}`
    : 'MCP desligado nas Opções. Ative para agentes de IA controlarem o EliDisk.';
  $('mcpConfig').textContent = JSON.stringify((m.config || {}), null, 2);
  const chips = $('mcpFerramentas');
  chips.innerHTML = '';
  const nomes = ['status', 'arquivos', 'busca', 'pasta_criar', 'renomear', 'excluir', 'restaurar', 'favoritar', 'tags', 'mover', 'copiar', 'importar', 'montar', 'desmontar', 'sincronizar', 'contas', 'conta_adicionar', 'conta_selecionar', 'bots', 'bot_salvar', 'bot_excluir', 'bot_testar', 'clonar', 'clone_status', 'drive_status', 'drive_listar', 'drive_copiar', 'diagnostico', 'logs'];
  for (const n of nomes) {
    const c = document.createElement('span');
    c.className = 'chip';
    c.textContent = 'elidisk_' + n;
    chips.appendChild(c);
  }
}
$('btMcpCopiar').onclick = async () => {
  const txt = $('mcpConfig').textContent;
  if (await chamar($('btMcpCopiar'), 'copiarTexto', txt)) toast('Configuração MCP copiada.');
};
$('btMcpDocs').onclick = () => api.abrirUrl('https://modelcontextprotocol.io');
$('btMcpAbrirConfig').onclick = () => api.abrirDados();

// =====================================================================
// REGISTRO
// =====================================================================
let logFiltrado = false;
async function carregarLogs() {
  const nivel = $('logNivel').value;
  const area = $('logArea').value;
  const busca = $('logBusca').value.trim();
  const r = await chamar(null, 'logs', { nivel, area, busca });
  if (!r) return;
  logFiltrado = true;
  const resumo = $('logResumo');
  resumo.innerHTML = '';
  const cont = r.contagem || {};
  for (const [nome, cor] of [['erro', 'var(--rosa)'], ['aviso', 'var(--amarelo)'], ['ok', 'var(--verde)'], ['info', 'var(--ciano)']]) {
    const c = document.createElement('span');
    c.className = 'chip';
    c.style.color = cor;
    c.textContent = `${nome}: ${cont[nome] || 0}`;
    resumo.appendChild(c);
  }
  const total = document.createElement('span');
  total.className = 'chip';
  total.textContent = `${r.itens.length} de ${r.total} linhas`;
  resumo.appendChild(total);
  const log = $('log');
  log.textContent = r.itens.map((i) => `[${i.hora}] [${(i.nivel || '').toUpperCase()}] [${i.area}] ${i.mensagem}`).join('\n') || 'Nenhuma linha com estes filtros.';
  log.scrollTop = log.scrollHeight;
}
$('btLogAtualizar').onclick = carregarLogs;
$('logNivel').onchange = carregarLogs;
$('logArea').onchange = carregarLogs;
$('logBusca').addEventListener('keydown', (e) => { if (e.key === 'Enter') carregarLogs(); });
$('btLogLimpar').onclick = async () => {
  const ok = await confirmar({
    titulo: 'Limpar o registro?',
    texto: 'O arquivo registro.log será esvaziado.',
    detalhe: 'Exporte antes se precisar do histórico para suporte.',
    confirmarTexto: 'Limpar registro',
    perigo: true,
  });
  if (!ok) return;
  if (await chamar($('btLogLimpar'), 'logsLimpar')) { toast('Registro limpo.', 'ok'); carregarLogs(); }
};
$('btLogExportar').onclick = async () => {
  const p = await chamar($('btLogExportar'), 'logsExportar');
  if (p) toast('Registro exportado para ' + p);
};
$('btDiag').onclick = async () => {
  const d = await chamar($('btDiag'), 'diagnostico');
  if (d) { renderDiag($('diagResultado'), d); $('diagResultado').classList.remove('oculto'); }
};
function renderDiag(el, d) {
  el.innerHTML = '';
  for (const c of d.checks || []) {
    const item = document.createElement('div');
    item.className = 'diagItem' + (c.ok ? '' : ' falha');
    item.innerHTML = '<span class="ponto"></span><b></b><span></span><span class="dica"></span>';
    item.querySelector('b').textContent = c.nome;
    item.querySelector('span:nth-of-type(2)').textContent = c.detalhe;
    item.querySelector('.dica').textContent = c.ok ? '' : (c.dica || '');
    el.appendChild(item);
  }
  const rodape = document.createElement('p');
  rodape.className = 'dica';
  rodape.textContent = `${d.erros} problema(s) · WinFsp: ${d.winfsp && d.winfsp.instalado ? 'OK' : 'ausente'} · rclone: ${d.rcloneVersao || 'não encontrado'} · WebView2: ${d.webview2 || 'não detectado'} · dados em ${d.pastaDados}`;
  el.appendChild(rodape);
}

// =====================================================================
// SOBRE
// =====================================================================
async function abrirSobreModal() {
  const r = await chamarBruto(null, 'about');
  if (!r.ok) { toast(r.error, 'erro'); return; }
  const d = r.data;
  const cont = d.contagens || {};
  const chips = (arr) => (arr || []).map((c) => `<span class="chip">${esc(c.nome)} — ${esc(c.detalhe)}</span>`).join('');
  const corpoHtml = `<p>${esc(d.descricao || '')}</p>
    <div class="detalhe">Versão <b>${esc(d.versao || '')}</b> · ${esc(d.tecnologia || '')} · Licença ${esc(d.licenca || '')}</div>
    <div class="chips">${chips(d.componentes)}</div>
    <p class="dica">${cont.arquivos || 0} arquivo(s) · ${cont.pastas || 0} pasta(s) · ${cont.contas || 0} conta(s) · ${cont.bots || 0} bot(s)</p>
    <div class="detalhe">Dados: ${esc(d.pastaDados || '')}<br>Índice: ${esc(d.indice || '')}<br>Registro: ${esc(d.registro || '')}</div>`;
  const v = await abrirJanela({
    titulo: `Sobre o EliDisk v${d.versao || ''}`,
    corpoHtml,
    botoes: [
      { texto: 'Pasta de dados', tipo: 'sec', valor: 'dados' },
      { texto: 'Registro', tipo: 'sec', valor: 'registro' },
      { texto: 'Diagnóstico', tipo: 'sec', valor: 'diag' },
      { texto: 'Fechar', tipo: 'prim', valor: 'ok' },
    ],
  });
  if (v === 'dados') api.abrirDados();
  else if (v === 'registro') api.abrirRegistro();
  else if (v === 'diag') {
    const diag = await chamar(null, 'diagnostico');
    if (diag) {
      const tmp = document.createElement('div');
      renderDiag(tmp, diag);
      await janelaInfo('Diagnóstico do ambiente', tmp.innerHTML);
    }
  }
}
async function carregarSobre() {
  const s = await chamar(null, 'about');
  if (!s) return;
  $('sobreVersao').textContent = 'v' + s.versao;
  $('sobreDescricao').textContent = s.descricao;
  $('sobreTec').textContent = s.tecnologia;
  $('sobreLicenca').textContent = s.licenca;
  $('sobreArquivos').textContent = (s.contagens.arquivos || 0).toLocaleString('pt-BR');
  $('sobrePastas').textContent = (s.contagens.pastas || 0).toLocaleString('pt-BR');
  $('sobreContas').textContent = (s.contagens.contas || 0).toLocaleString('pt-BR');
  $('sobreBots').textContent = (s.contagens.bots || 0).toLocaleString('pt-BR');
  const comp = $('sobreComponentes');
  comp.innerHTML = '';
  for (const c of s.componentes || []) {
    const chip = document.createElement('span');
    chip.className = 'chip';
    chip.textContent = `${c.nome} — ${c.detalhe}`;
    comp.appendChild(chip);
  }
  $('sobreCaminhos').textContent = `Dados: ${s.pastaDados} · Índice: ${s.indice} · Registro: ${s.registro}`;
  const rec = $('sobreRecursos');
  rec.innerHTML = '';
  for (const r of s.recursos || []) {
    const li = document.createElement('li');
    li.textContent = r;
    rec.appendChild(li);
  }
}
$('btSobreDados').onclick = () => api.abrirDados();
$('btSobreRegistro').onclick = () => api.abrirRegistro();
$('btSobreDiag').onclick = async () => {
  const d = await chamar($('btSobreDiag'), 'diagnostico');
  if (d) { renderDiag($('sobreDiag'), d); $('sobreDiag').classList.remove('oculto'); }
};

// ---------- exporta utilitários de UI para módulos externos (media-player.js) ----------
window.__elidisk_ui = { toast, esc, manterFocoNoConteiner };

api.aoMudarEstado(render);
chamar(null, 'estado').then((s) => s && render(s));
