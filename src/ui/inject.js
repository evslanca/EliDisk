// Ponte entre a UI (window.api) e o backend Rust via WebView2 IPC.
// O Rust responde chamando window.__ipcResolve(id, json) e empurra estado
// com window.__pushEstado(json) / window.__pushErro(msg).
(() => {
  'use strict';
  const pendentes = new Map();
  const ouvintesEstado = [];
  const ouvintesErro = [];
  let proximoId = 1;

  window.__ipcResolve = (id, json) => {
    const resolver = pendentes.get(id);
    if (!resolver) return;
    pendentes.delete(id);
    try { resolver(JSON.parse(json)); }
    catch (e) { resolver({ ok: false, error: 'Resposta inválida do aplicativo: ' + e }); }
  };

  window.__pushEstado = (json) => {
    let estado;
    try { estado = JSON.parse(json); } catch { return; }
    for (const fn of ouvintesEstado) { try { fn(estado); } catch (e) { console.error(e); } }
  };

  window.__pushErro = (msg) => {
    for (const fn of ouvintesErro) { try { fn(msg); } catch (e) { console.error(e); } }
  };

  const chamar = (cmd) => (...args) => new Promise((resolve) => {
    const id = proximoId++;
    pendentes.set(id, resolve);
    window.ipc.postMessage(JSON.stringify({ id, cmd, args }));
  });

  window.api = {
    // fluxo original
    estado: chamar('estado'),
    enviarCodigo: chamar('enviarCodigo'),
    entrar: chamar('entrar'),
    senha: chamar('senha'),
    qrIniciar: chamar('qrIniciar'),
    qrCancelar: chamar('qrCancelar'),
    pararReconexao: chamar('pararReconexao'),
    limparPrevias: chamar('limparPrevias'),
    montar: chamar('montar'),
    desmontar: chamar('desmontar'),
    instalarWinfsp: chamar('instalarWinfsp'),
    winfspInfo: chamar('winfspInfo'),
    abrirUnidade: chamar('abrirUnidade'),
    letras: chamar('letras'),
    backup: chamar('backup'),
    conversas: chamar('conversas'),
    salvarSync: chamar('salvarSync'),
    sincronizar: chamar('sincronizar'),
    buscarMudancas: chamar('buscarMudancas'),
    reativarPasta: chamar('reativarPasta'),
    sair: chamar('sair'),
    ocultarJanela: chamar('ocultarJanela'),
    sairApp: chamar('sairApp'),
    abrirLink: chamar('abrirLink'),
    abrirUrl: chamar('abrirUrl'),
    abrirDados: chamar('abrirDados'),
    abrirRegistro: chamar('abrirRegistro'),
    opcoes: chamar('opcoes'),
    salvarOpcoes: chamar('salvarOpcoes'),

    // contas (multi-Telegram)
    contasListar: chamar('contasListar'),
    contaAdicionar: chamar('contaAdicionar'),
    contaSelecionar: chamar('contaSelecionar'),
    contaRemover: chamar('contaRemover'),
    contaRenomear: chamar('contaRenomear'),
    contaDefinirApi: chamar('contaDefinirApi'),

    // bots
    botsListar: chamar('botsListar'),
    botSalvar: chamar('botSalvar'),
    botExcluir: chamar('botExcluir'),
    botTestar: chamar('botTestar'),
    botSincronizarComandos: chamar('botSincronizarComandos'),

    // clonagem
    clonarIniciar: chamar('clonarIniciar'),
    clonarStatus: chamar('clonarStatus'),
    clonarCancelar: chamar('clonarCancelar'),

    // google drive
    driveStatus: chamar('driveStatus'),
    driveRemotos: chamar('driveRemotos'),
    driveListar: chamar('driveListar'),
    driveCopiar: chamar('driveCopiar'),
    driveConfigurar: chamar('driveConfigurar'),
    driveDefinirRemote: chamar('driveDefinirRemote'),

    // arquivos
    arquivosListar: chamar('arquivosListar'),
    arquivosBuscar: chamar('arquivosBuscar'),
    arquivoRenomear: chamar('arquivoRenomear'),
    arquivoExcluir: chamar('arquivoExcluir'),
    arquivoRestaurar: chamar('arquivoRestaurar'),
    arquivoFavoritar: chamar('arquivoFavoritar'),
    arquivoTags: chamar('arquivoTags'),
    arquivoMover: chamar('arquivoMover'),
    arquivoCopiar: chamar('arquivoCopiar'),
    arquivoCopiarDireto: chamar('arquivoCopiarDireto'),
    colar: chamar('colar'),
    arquivoAbrir: chamar('arquivoAbrir'),
    arquivoExportar: chamar('arquivoExportar'),
    importarArquivo: chamar('importarArquivo'),
    importarArquivos: chamar('importarArquivos'),
    importarBytes: chamar('importarBytes'),
    pastaCriar: chamar('pastaCriar'),
    pastaExcluir: chamar('pastaExcluir'),
    pastaRenomear: chamar('pastaRenomear'),
    lixeiraEsvaziar: chamar('lixeiraEsvaziar'),

    // transferências reais em chunks (item 2)
    transferenciasListar: chamar('transferenciasListar'),
    transferenciaCancelar: chamar('transferenciaCancelar'),
    transferenciaLimpar: chamar('transferenciaLimpar'),
    arquivoEnviar: chamar('arquivoEnviar'),
    arquivoBaixar: chamar('arquivoBaixar'),
    categoriasListar: chamar('categoriasListar'),
    categoriaCriar: chamar('categoriaCriar'),
    categoriaExcluir: chamar('categoriaExcluir'),

    // logs, diagnóstico e sobre
    logs: chamar('logs'),
    logsLimpar: chamar('logsLimpar'),
    logsExportar: chamar('logsExportar'),
    diagnostico: chamar('diagnostico'),
    about: chamar('about'),
    copiarTexto: chamar('copiarTexto'),

    logJs: chamar('logJs'),

    aoErro: (fn) => { ouvintesErro.push(fn); },
    aoMudarEstado: (fn) => { ouvintesEstado.push(fn); },
  };
})();
