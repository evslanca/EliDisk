// =====================================================================
// EliDisk — Media Player
// Player de vídeo/áudio com controles customizados, PiP, legendas
// Depende de window.__elidisk_ui (toast/foco) exposto pelo app.js, com fallback local.
// =====================================================================

const _ui = window.__elidisk_ui || {};
const _toast = _ui.toast || ((m, t) => { try { console.log((t || 'info') + ': ' + m); } catch (e) {} });
const LIMITE_LEGENDA_BYTES = 4 * 1024 * 1024;
const LIMITE_LEGENDA_CUES = 50_000;

class MediaPlayer {
  constructor(container, opcoes = {}) {
    this.container = container;
    this.opcoes = {
      autoPlay: opcoes.autoPlay ?? true,
      loop: opcoes.loop ?? false,
      volume: opcoes.volume ?? 0.8,
      playbackRate: opcoes.playbackRate ?? 1,
      mediaGrant: opcoes.mediaGrant ?? null,
      renovarUrl: opcoes.renovarUrl ?? null,
      onEnded: opcoes.onEnded ?? null,
      onError: opcoes.onError ?? null,
      onTimeUpdate: opcoes.onTimeUpdate ?? null,
    };

    this.media = null;
    this.video = null;
    this.audio = null;
    this.canvas = null;
    this.ctx = null;
    this.ctxAudio = null;
    this.analisador = null;
    this.animId = null;
    this.dadosAudio = null;
    this.fonteAudio = null;
    this.legendas = [];
    this.legendaCueIdx = -1;
    this.legendaAtiva = false;
    this.legendasNome = '';
    this.loopSegmento = null;
    this.visualizadorUltimoFrame = 0;
    this.controlesVisiveis = false;
    this.hideTimer = null;
    this.isFullscreen = false;
    this.isPiP = false;
    this.arrastandoProgresso = false;
    this.destruido = false;
    this._criarEstrutura();
    this._bindEventos();
  }

  _criarEstrutura() {
    this.container.className = 'midiaPlayer';
    this.container.innerHTML = `
      <div class="midiaCarregando oculto">
        <div class="midiaCarregandoSpinner"></div>
      </div>
      <video class="oculto" playsinline webkit-playsinline></video>
      <audio class="oculto"></audio>
      <input class="midiaLegendasArquivo oculto" type="file" accept=".srt,.vtt,text/vtt,text/plain" aria-label="Carregar arquivo de legenda">
      <div class="midiaVisualizador oculto"><canvas></canvas></div>
      <div class="midiaLegendas"></div>
      <div class="midiaErro oculto"></div>
      <div class="midiaControles">
        <div class="midiaProgresso" role="slider" aria-label="Progresso" aria-valuemin="0" aria-valuemax="100" aria-valuenow="0" aria-valuetext="0:00 de 0:00" tabindex="0">
          <div class="midiaProgressoBarra">
            <div class="midiaProgressoBuffer"></div>
            <div class="midiaProgressoFill"></div>
            <div class="midiaProgressoHandle"></div>
            <div class="midiaProgressoMarcador midiaProgressoMarcadorA oculto"></div>
            <div class="midiaProgressoMarcador midiaProgressoMarcadorB oculto"></div>
          </div>
          <span class="midiaTempo midiaTempoAtual">0:00</span>
          <span class="midiaTempo midiaTempoTotal">0:00</span>
        </div>
        <div class="midiaControlesLinha">
          <div class="midiaGrupo">
            <button class="midiaBtn" data-acao="pularAtras10" aria-label="Voltar 10 segundos (seta para a esquerda)" title="Voltar 10s">
              <svg aria-hidden="true" focusable="false" class="ico" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M19 12H5"/><path d="M12 19l-7-7 7-7"/></svg>
            </button>
            <button class="midiaBtn" data-acao="playPause" aria-label="Reproduzir ou pausar (barra de espaço)" title="Reproduzir ou pausar">
              <svg aria-hidden="true" focusable="false" class="ico playIco" viewBox="0 0 24 24" fill="currentColor"><path d="M8 5v14l11-7z"/></svg>
              <svg aria-hidden="true" focusable="false" class="ico pauseIco oculto" viewBox="0 0 24 24" fill="currentColor"><rect x="6" y="4" width="4" height="16"/><rect x="14" y="4" width="4" height="16"/></svg>
            </button>
            <button class="midiaBtn" data-acao="pularFrente10" aria-label="Avançar 10 segundos (seta para a direita)" title="Avançar 10 segundos">
              <svg aria-hidden="true" focusable="false" class="ico" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M5 12h14"/><path d="M12 5l7 7-7 7"/></svg>
            </button>
          </div>
          <div class="midiaGrupo">
            <button class="midiaBtn" data-acao="velocidade" aria-label="Velocidade" title="Velocidade: 1x">
              <span class="ico velocidadeTxt">1×</span>
            </button>
            <button class="midiaBtn" data-acao="legendas" aria-label="Legendas (L)" title="Legendas">
              <span class="ico midiaTextoControle">CC</span>
            </button>
            <button class="midiaBtn" data-acao="abrirLegendas" aria-label="Carregar legenda SRT ou WebVTT" title="Carregar legenda SRT ou WebVTT">
              <svg aria-hidden="true" focusable="false" class="ico" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M12 5v14M5 12h14"/><path d="M3 3h18v18H3z"/></svg>
            </button>
            <button class="midiaBtn midiaLoopBtn" data-acao="loopAB" aria-label="Marcar início do loop A–B (J)" title="Loop A–B · tecla J">
              <span class="ico midiaTextoControle">A–B</span>
            </button>
          </div>
          <div class="midiaControlesEspacador"></div>
          <div class="midiaGrupo">
            <button class="midiaBtn" data-acao="mudo" aria-label="Mutar (M)" title="Mutar">
              <svg aria-hidden="true" focusable="false" class="ico volumeAlto" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><polygon points="11 5 6 9 2 9 2 15 6 15 11 19 11 5"/><path d="M19 17c0-2.5-1.5-4-3-4s-3 1.5-3 4"/></svg>
              <svg aria-hidden="true" focusable="false" class="ico volumeBaixo oculto" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><polygon points="11 5 6 9 2 9 2 15 6 15 11 19 11 5"/></svg>
              <svg aria-hidden="true" focusable="false" class="ico mudo oculto" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><polygon points="11 5 6 9 2 9 2 15 6 15 11 19 11 5"/><line x1="23" y1="9" x2="17" y2="15"/><line x1="17" y1="9" x2="23" y2="15"/></svg>
            </button>
            <input type="range" class="midiaVolumeSlider" min="0" max="1" step="0.05" value="${this.opcoes.volume}" aria-label="Volume">
          </div>
          <div class="midiaGrupo">
            <button class="midiaBtn midiaPiPBtn" data-acao="pip" aria-label="Imagem em imagem (P)" title="Imagem em imagem">
              <svg aria-hidden="true" focusable="false" class="ico" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M21 9V6a2 2 0 0 0-2-2H5a2 2 0 0 0-2 2v10a2 2 0 0 0 2 2h4"/><rect x="13" y="13" width="8" height="8" rx="2"/></svg>
            </button>
            <button class="midiaBtn" data-acao="fullscreen" aria-label="Tela cheia (F)" title="Tela cheia">
              <svg aria-hidden="true" focusable="false" class="ico fsEnter" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M8 3H5a2 2 0 0 0-2 2v3"/><path d="M21 8V5a2 2 0 0 0-2-2h-3"/><path d="M3 16v3a2 2 0 0 0 2 2h3"/><path d="M16 21h3a2 2 0 0 0 2-2v-3"/></svg>
              <svg aria-hidden="true" focusable="false" class="ico fsExit oculto" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M8 3v3a2 2 0 0 1-2 2H3"/><path d="M21 8h-3a2 2 0 0 1-2-2V3"/><path d="M3 16h3a2 2 0 0 1 2-2v-3"/><path d="M16 21h3a2 2 0 0 1 2 2v3"/></svg>
            </button>
          </div>
        </div>
      </div>
    `;

    // Referências
    this.video = this.container.querySelector('video');
    this.audio = this.container.querySelector('audio');
    this.canvas = this.container.querySelector('canvas');
    this.ctx = this.canvas?.getContext('2d');

    this.carregandoEl = this.container.querySelector('.midiaCarregando');
    this.erroEl = this.container.querySelector('.midiaErro');
    this.legendasEl = this.container.querySelector('.midiaLegendas');
    this.controlesEl = this.container.querySelector('.midiaControles');
    this.progressoEl = this.container.querySelector('.midiaProgresso');
    this.progressoBarraEl = this.container.querySelector('.midiaProgressoBarra');
    this.progressoFillEl = this.container.querySelector('.midiaProgressoFill');
    this.progressoBufferEl = this.container.querySelector('.midiaProgressoBuffer');
    this.progressoHandleEl = this.container.querySelector('.midiaProgressoHandle');
    this.progressoMarcadorA = this.container.querySelector('.midiaProgressoMarcadorA');
    this.progressoMarcadorB = this.container.querySelector('.midiaProgressoMarcadorB');
    this.legendasArquivo = this.container.querySelector('.midiaLegendasArquivo');
    this.tempoAtualEl = this.container.querySelector('.midiaTempoAtual');
    this.tempoTotalEl = this.container.querySelector('.midiaTempoTotal');

    this.playPauseBtn = this.container.querySelector('[data-acao="playPause"]');
    this.playIco = this.container.querySelector('.playIco');
    this.pauseIco = this.container.querySelector('.pauseIco');
    this.velocidadeBtn = this.container.querySelector('[data-acao="velocidade"]');
    this.velocidadeTxt = this.container.querySelector('.velocidadeTxt');
    this.legendasBtn = this.container.querySelector('[data-acao="legendas"]');
    this.loopABBtn = this.container.querySelector('[data-acao="loopAB"]');
    this.mudoBtn = this.container.querySelector('[data-acao="mudo"]');
    this.volumeAltoIco = this.container.querySelector('.volumeAlto');
    this.volumeBaixoIco = this.container.querySelector('.volumeBaixo');
    this.mudoIco = this.container.querySelector('.mudo');
    this.volumeSlider = this.container.querySelector('.midiaVolumeSlider');
    this.pipBtn = this.container.querySelector('[data-acao="pip"]');
    this.fullscreenBtn = this.container.querySelector('[data-acao="fullscreen"]');
    this.fsEnterIco = this.container.querySelector('.fsEnter');
    this.fsExitIco = this.container.querySelector('.fsExit');
    this.visualizadorEl = this.container.querySelector('.midiaVisualizador');
  }

  _bindEventos() {
    // Botões via delegação
    this._onContainerClick = (e) => {
      const btn = e.target.closest('[data-acao]');
      if (!btn) return;
      const acao = btn.dataset.acao;
      this[acao]?.call(this);
    };
    this.container.addEventListener('click', this._onContainerClick);

    this._onArquivoLegenda = () => { void this._carregarArquivoLegenda(); };
    this.legendasArquivo.addEventListener('change', this._onArquivoLegenda);

    // Volume slider
    this._onVolumeInput = () => this._definirVolume(parseFloat(this.volumeSlider.value));
    this.volumeSlider.addEventListener('input', this._onVolumeInput);

    // Progresso (click + drag)
    this._clickProgressoBound = (e) => this._clickProgresso(e);
    this.progressoEl.addEventListener('click', this._clickProgressoBound);
    this._onMouseDownProgresso = () => { this.arrastandoProgresso = true; };
    this.progressoEl.addEventListener('mousedown', this._onMouseDownProgresso);
    this._dragProgressoBound = (e) => this._dragProgresso(e);
    window.addEventListener('mousemove', this._dragProgressoBound);
    this._onMouseUp = () => {
      if (!this.arrastandoProgresso) return;
      this.arrastandoProgresso = false;
      this._atualizarProgresso();
    };
    window.addEventListener('mouseup', this._onMouseUp);
    this._tecladoProgressoBound = (e) => this._tecladoProgresso(e);
    this.progressoEl.addEventListener('keydown', this._tecladoProgressoBound);

    // Teclado global
    this._tecladoHandler = (e) => this._tecladoGlobal(e);
    document.addEventListener('keydown', this._tecladoHandler);

    // Movimento do mouse para mostrar os controles (vídeo)
    this._onContainerMouseMove = () => this._mostrarControles();
    this._onContainerMouseLeave = () => this._esconderControles();
    this.container.addEventListener('mousemove', this._onContainerMouseMove);
    this.container.addEventListener('mouseleave', this._onContainerMouseLeave);

    // Media events - store handlers for cleanup
    this._onLoadStart = () => this._mostrarCarregando(true);
    this._onCanPlay = () => this._mostrarCarregando(false);
    this._onPlay = () => this._atualizarPlayPause();
    this._onPause = () => this._atualizarPlayPause();
    this._handleEnded = () => this._onEnded();
    this._handleError = (e) => this._onError(e);
    this._onTimeUpdate = () => this._atualizarProgresso();
    this._onDurationChange = () => this._atualizarTempoTotal();
    this._onProgress = () => this._atualizarBuffer();
    this._onVolumeChange = () => this._atualizarVolumeUI();
    this._onRateChange = () => this._atualizarVelocidadeUI();
    this._onEnterPiP = () => { this.isPiP = true; this._atualizarPiPUI(); };
    this._onLeavePiP = () => { this.isPiP = false; this._atualizarPiPUI(); };
    this._onFullscreenChange = () => this._atualizarFullscreenUI();

    [this.video, this.audio].forEach(m => {
      if (!m) return;
      m.addEventListener('loadstart', this._onLoadStart);
      m.addEventListener('canplay', this._onCanPlay);
      m.addEventListener('play', this._onPlay);
      m.addEventListener('pause', this._onPause);
      m.addEventListener('ended', this._handleEnded);
      m.addEventListener('error', this._handleError);
      m.addEventListener('timeupdate', this._onTimeUpdate);
      m.addEventListener('durationchange', this._onDurationChange);
      m.addEventListener('progress', this._onProgress);
      m.addEventListener('volumechange', this._onVolumeChange);
      m.addEventListener('ratechange', this._onRateChange);
      m.addEventListener('enterpictureinpicture', this._onEnterPiP);
      m.addEventListener('leavepictureinpicture', this._onLeavePiP);
    });

    document.addEventListener('fullscreenchange', this._onFullscreenChange);
    this._onVisibilityChange = () => {
      if (document.hidden) this._pararVisualizador();
      else if (this.media === this.audio && !this.media.paused) this._animarVisualizador();
    };
    document.addEventListener('visibilitychange', this._onVisibilityChange);

    this.container._player = this;
  }

  // ========== API pública ==========

  carregar(url, tipo) {
    this._limpar();
    this.loopSegmento = null;
    this._atualizarLoopABUI();
    this.urlOriginal = url;
    this.ehVideo = String(tipo).toLowerCase() === 'video' || /\.(mp4|webm|mkv|mov|m4v)$/i.test(url);
    this.container.classList.toggle('audioMode', !this.ehVideo);
    this.media = this.ehVideo ? this.video : this.audio;
    if (!this.ehVideo) {
      this.video.classList.add('oculto');
      this.audio.classList.remove('oculto');
      this._inicializarAudioContext();
      this._mostrarVisualizador(true); // mostra visualizador em modo audio
    } else {
      this.audio.classList.add('oculto');
      this.video.classList.remove('oculto');
      this._mostrarVisualizador(false);
    }
    // O endereço é uma capability de leitura só deste arquivo. O browser
    // baixa em partes via Range; assim não criamos um Blob do tamanho inteiro.
    this.media.crossOrigin = 'anonymous';
    this.media.referrerPolicy = 'no-referrer';
    this.media.src = url;
    this.media.load();
    this.media.volume = this.opcoes.volume;
    this.media.playbackRate = this.opcoes.playbackRate;
    this.media.loop = this.opcoes.loop;
    if (this.opcoes.autoPlay) {
      this.media.play().catch(() => {}); // Autoplay policy
    }
  }

  _inicializarAudioContext() {
    if (this.fonteAudio) return;
    try {
      this.ctxAudio = new (window.AudioContext || window.webkitAudioContext)();
      this.fonteAudio = this.ctxAudio.createMediaElementSource(this.audio);
      this.analisador = this.ctxAudio.createAnalyser();
      this.analisador.fftSize = 256;
      this.dadosAudio = new Uint8Array(this.analisador.frequencyBinCount);
      this.fonteAudio.connect(this.analisador);
      this.analisador.connect(this.ctxAudio.destination);
    } catch (e) {
      this._liberarAudioContext();
      console.warn('Web Audio API não disponível:', e);
    }
  }

  _liberarAudioContext() {
    try { this.fonteAudio?.disconnect(); } catch (_) {}
    try { this.analisador?.disconnect(); } catch (_) {}
    const contexto = this.ctxAudio;
    this.fonteAudio = null;
    this.analisador = null;
    this.dadosAudio = null;
    this.ctxAudio = null;
    if (contexto && contexto.state !== 'closed') void contexto.close().catch(() => {});
  }

  _animarVisualizador() {
    if (!this.analisador || !this.ctx || this.media !== this.audio || this.media.paused || document.hidden || this.animId !== null) return;
    this.animId = requestAnimationFrame((agora) => {
      this.animId = null;
      if (!this.analisador || !this.ctx || this.media !== this.audio || this.media.paused || document.hidden) return;
      if (agora - this.visualizadorUltimoFrame >= 33) {
        this.visualizadorUltimoFrame = agora;
        this.analisador.getByteFrequencyData(this.dadosAudio);
        const w = Math.max(1, this.container.clientWidth || this.container.offsetWidth || 400);
        const h = Math.max(1, this.visualizadorEl?.clientHeight || 72);
        if (this.canvas.width !== w || this.canvas.height !== h) {
          this.canvas.width = w;
          this.canvas.height = h;
        }
        this.ctx.clearRect(0, 0, w, h);
        const grad = this.ctx.createLinearGradient(0, h, 0, 0);
        grad.addColorStop(0, '#22e1ff');
        grad.addColorStop(1, '#3dff9a');
        this.ctx.fillStyle = grad;
        const passo = w / this.dadosAudio.length;
        const barraW = Math.max(1, passo * 0.68);
        for (let i = 0; i < this.dadosAudio.length; i++) {
          const altura = (this.dadosAudio[i] / 255) * h * 0.86;
          const x = i * passo + (passo - barraW) / 2;
          this.ctx.fillRect(x, h - altura, barraW, altura);
        }
      }
      this._animarVisualizador();
    });
  }

  _pararVisualizador() {
    if (this.animId !== null) cancelAnimationFrame(this.animId);
    this.animId = null;
  }

  _mostrarVisualizador(mostrar) {
    if (this.visualizadorEl) this.visualizadorEl.classList.toggle('oculto', !mostrar);
  }

  // ========== Ações de botões ==========

  playPause() {
    if (!this.media) return;
    if (this.media.paused) {
      this.media.play().catch(() => {});
      if (!this.ehVideo) this._mostrarVisualizador(true);
    } else {
      this.media.pause();
    }
  }

  pularAtras10() { this._pular(-10); }
  pularFrente10() { this._pular(10); }
  _pular(seg) { if (this.media) this.media.currentTime = Math.max(0, Math.min(this.media.duration || 0, this.media.currentTime + seg)); }

  velocidade() {
    const velocidades = [0.5, 0.75, 1, 1.25, 1.5, 2];
    const idx = velocidades.indexOf(this.media?.playbackRate ?? 1);
    const prox = velocidades[(idx + 1) % velocidades.length];
    if (this.media) this.media.playbackRate = prox;
  }

  mudo() {
    if (this.media) this.media.muted = !this.media.muted;
  }

  async pip() {
    if (!this.media || !document.pictureInPictureEnabled) return;
    try {
      if (this.isPiP) {
        await document.exitPictureInPicture();
      } else {
        if (this.ehVideo) {
          await this.video.requestPictureInPicture();
        }
      }
    } catch (e) {
      console.warn('PiP falhou:', e);
    }
  }

  async fullscreen() {
    if (!this.media) return;
    try {
      if (this.isFullscreen) {
        await document.exitFullscreen();
      } else {
        await this.container.requestFullscreen();
      }
    } catch (e) {
      console.warn('Fullscreen falhou:', e);
    }
  }

  legendas() {
    if (!this.legendas.length) {
      this.abrirLegendas();
      return;
    }
    this.legendaAtiva = !this.legendaAtiva;
    this._atualizarLegenda(true);
    this._atualizarLegendasUI();
  }

  abrirLegendas() { this.legendasArquivo?.click(); }

  loopAB() {
    if (!this.media || !Number.isFinite(this.media.currentTime)) return;
    const tempo = this.media.currentTime;
    if (!this.loopSegmento) {
      this.loopSegmento = { inicio: tempo, fim: null };
      _toast(`Ponto A marcado em ${this._formatarTempo(tempo)}. Marque B mais adiante.`, 'info');
    } else if (this.loopSegmento.fim === null) {
      if (tempo <= this.loopSegmento.inicio + 0.25) {
        this.loopSegmento = { inicio: tempo, fim: null };
        _toast(`Ponto A atualizado para ${this._formatarTempo(tempo)}. Marque B mais adiante.`, 'info');
      } else {
        this.loopSegmento.fim = tempo;
        this.media.currentTime = this.loopSegmento.inicio;
        this.media.play().catch(() => {});
        _toast(`Loop A–B ativo: ${this._formatarTempo(this.loopSegmento.inicio)}–${this._formatarTempo(tempo)}.`, 'ok');
      }
    } else {
      this.loopSegmento = null;
      _toast('Loop A–B desativado.', 'info');
    }
    this._atualizarLoopABUI();
    this._atualizarProgresso();
  }

  // ========== Internos ==========

  _mostrarCarregando(mostrar) {
    this.carregandoEl?.classList.toggle('oculto', !mostrar);
  }

  _mostrarControles() {
    if (!this.ehVideo) return;
    this.controlesVisiveis = true;
    this.container.classList.add('controlesVisiveis');
    clearTimeout(this.hideTimer);
    this.hideTimer = setTimeout(() => this._esconderControles(), 3000);
  }

  _esconderControles() {
    if (!this.ehVideo) return;
    this.controlesVisiveis = false;
    this.container.classList.remove('controlesVisiveis');
  }

  _atualizarPlayPause() {
    if (!this.media) return;
    const pausado = this.media.paused;
    this.playIco?.classList.toggle('oculto', !pausado);
    this.pauseIco?.classList.toggle('oculto', pausado);
    this.playPauseBtn?.setAttribute('aria-label', pausado ? 'Reproduzir (barra de espaço)' : 'Pausar (barra de espaço)');
    this.playPauseBtn?.setAttribute('title', pausado ? 'Reproduzir' : 'Pausar');
    if (!this.ehVideo) {
      this._mostrarVisualizador(true);
      if (pausado) {
        this._pararVisualizador();
        this.ctxAudio?.suspend().catch(() => {});
      }
      else {
        this.ctxAudio?.resume().catch(() => {});
        this._animarVisualizador();
      }
    }
  }

  _atualizarProgresso() {
    if (!this.media) return;
    if (!this.arrastandoProgresso && this.loopSegmento && this.loopSegmento.fim !== null && this.media.currentTime >= this.loopSegmento.fim) {
      this.media.currentTime = this.loopSegmento.inicio;
    }
    if (this.arrastandoProgresso) return;
    const pct = this.media.duration ? (this.media.currentTime / this.media.duration) * 100 : 0;
    this.progressoFillEl.style.width = `${pct}%`;
    this.progressoHandleEl.style.left = `${pct}%`;
    this.tempoAtualEl.textContent = this._formatarTempo(this.media.currentTime);
    this._atualizarValorAcessivelProgresso(pct);
    this._atualizarLegenda();
    this.opcoes.onTimeUpdate?.(this.media.currentTime, this.media.duration);
  }

  _atualizarValorAcessivelProgresso(pct) {
    const atual = this.media?.currentTime || 0;
    const total = this.media?.duration || 0;
    const valor = Number.isFinite(pct) ? Math.round(pct) : 0;
    this.progressoEl.setAttribute('aria-valuenow', String(Math.max(0, Math.min(100, valor))));
    this.progressoEl.setAttribute('aria-valuetext', `${this._formatarTempo(atual)} de ${this._formatarTempo(total)}`);
  }

  _atualizarTempoTotal() {
    if (!this.media) return;
    this.tempoTotalEl.textContent = this._formatarTempo(this.media.duration || 0);
    const pct = this.media.duration ? (this.media.currentTime / this.media.duration) * 100 : 0;
    this._atualizarValorAcessivelProgresso(pct);
    this._atualizarLoopABUI();
  }

  _atualizarBuffer() {
    if (!this.media || !this.media.buffered.length) return;
    const fim = this.media.buffered.end(this.media.buffered.length - 1);
    const pct = this.media.duration ? (fim / this.media.duration) * 100 : 0;
    this.progressoBufferEl.style.width = `${pct}%`;
  }

  _clickProgresso(e) {
    if (!this.media) return;
    const rect = this.progressoBarraEl.getBoundingClientRect();
    if (!rect.width) return;
    const pct = Math.max(0, Math.min(1, (e.clientX - rect.left) / rect.width));
    this.media.currentTime = pct * (this.media.duration || 0);
    this.progressoFillEl.style.width = `${pct * 100}%`;
    this.progressoHandleEl.style.left = `${pct * 100}%`;
    this._atualizarValorAcessivelProgresso(pct * 100);
    this._atualizarProgresso();
  }

  _dragProgresso(e) {
    if (!this.arrastandoProgresso || !this.media) return;
    const rect = this.progressoBarraEl.getBoundingClientRect();
    if (!rect.width) return;
    const pct = Math.max(0, Math.min(1, (e.clientX - rect.left) / rect.width));
    this.media.currentTime = pct * (this.media.duration || 0);
    this.progressoFillEl.style.width = `${pct * 100}%`;
    this.progressoHandleEl.style.left = `${pct * 100}%`;
    this.tempoAtualEl.textContent = this._formatarTempo(this.media.currentTime);
    this._atualizarValorAcessivelProgresso(pct * 100);
  }

  _tecladoProgresso(e) {
    if (!this.media) return;
    if (e.key === 'ArrowLeft') { e.preventDefault(); this._pular(-5); }
    else if (e.key === 'ArrowRight') { e.preventDefault(); this._pular(5); }
    else if (e.key === 'Home') { e.preventDefault(); this.media.currentTime = 0; }
    else if (e.key === 'End') { e.preventDefault(); this.media.currentTime = this.media.duration || 0; }
  }

  _tecladoGlobal(e) {
    // Ignora se estiver digitando em input
    if (e.target.closest?.('button, input, textarea, select, a, [role="slider"], [contenteditable="true"]')) return;
    if (!this.media) return;

    switch (e.key) {
      case ' ': case 'k': case 'K': e.preventDefault(); this.playPause(); break;
      case 'ArrowLeft': e.preventDefault(); this._pular(e.shiftKey ? -5 : -10); break;
      case 'ArrowRight': e.preventDefault(); this._pular(e.shiftKey ? 5 : 10); break;
      case 'ArrowUp': e.preventDefault(); this._definirVolume(Math.min(1, (this.media.volume || 0) + 0.05)); break;
      case 'ArrowDown': e.preventDefault(); this._definirVolume(Math.max(0, (this.media.volume || 0) - 0.05)); break;
      case 'm': case 'M': e.preventDefault(); this.mudo(); break;
      case 'f': case 'F': e.preventDefault(); this.fullscreen(); break;
      case 'p': case 'P': e.preventDefault(); this.pip(); break;
      case 'l': case 'L': e.preventDefault(); this.legendas(); break;
      case 'j': case 'J': e.preventDefault(); this.loopAB(); break;
      case '0': case '1': case '2': case '3': case '4': case '5': case '6': case '7': case '8': case '9':
        if (this.media.duration) this.media.currentTime = (parseInt(e.key) / 10) * this.media.duration; break;
    }
  }

  _definirVolume(v) {
    if (!this.media) return;
    this.media.volume = Math.max(0, Math.min(1, v));
    this.volumeSlider.value = this.media.volume;
  }

  _atualizarVolumeUI() {
    if (!this.media) return;
    const v = this.media.volume;
    const mutado = this.media.muted;
    this.volumeSlider.value = v;
    this.mudoBtn?.classList.toggle('ativo', mutado);
    this.volumeAltoIco?.classList.toggle('oculto', v < 0.5 || mutado);
    this.volumeBaixoIco?.classList.toggle('oculto', v >= 0.5 || mutado || v === 0);
    this.mudoIco?.classList.toggle('oculto', !mutado);
    this.mudoBtn?.setAttribute('aria-label', mutado ? 'Desmutar (M)' : 'Mutar (M)');
    this.mudoBtn?.setAttribute('title', mutado ? 'Desmutar' : 'Mutar');
  }

  _atualizarVelocidadeUI() {
    if (!this.media) return;
    this.velocidadeTxt.textContent = `${this.media.playbackRate}×`;
  }

  _atualizarPiPUI() {
    this.pipBtn?.classList.toggle('pipAtivo', this.isPiP);
  }

  _atualizarFullscreenUI() {
    this.isFullscreen = !!document.fullscreenElement;
    this.container.classList.toggle('fullscreen', this.isFullscreen);
    this.fsEnterIco?.classList.toggle('oculto', this.isFullscreen);
    this.fsExitIco?.classList.toggle('oculto', !this.isFullscreen);
    this.fullscreenBtn?.setAttribute('aria-label', this.isFullscreen ? 'Sair da tela cheia (F)' : 'Tela cheia (F)');
    this.fullscreenBtn?.setAttribute('title', this.isFullscreen ? 'Sair da tela cheia' : 'Tela cheia');
  }

  async _carregarArquivoLegenda() {
    const arquivo = this.legendasArquivo?.files?.[0];
    if (!arquivo) return;
    try {
      if (!/\.(srt|vtt)$/i.test(arquivo.name)) throw new Error('Escolha um arquivo .srt ou .vtt.');
      if (arquivo.size > LIMITE_LEGENDA_BYTES) throw new Error('A legenda excede o limite de 4 MiB.');
      const texto = await arquivo.text();
      if (this.destruido) return;
      const cues = this._parseLegendas(texto);
      if (!cues.length) throw new Error('Não encontrei falas válidas nesse arquivo.');
      if (cues.length > LIMITE_LEGENDA_CUES) throw new Error('A legenda excede o limite de 50 mil falas.');
      this.legendas = cues;
      this.legendasNome = arquivo.name;
      this.legendaAtiva = true;
      this.legendaCueIdx = -1;
      this._atualizarLegendasUI();
      this._atualizarLegenda(true);
      _toast(`Legenda carregada: ${arquivo.name} (${cues.length} falas).`, 'ok');
    } catch (erro) {
      _toast(erro?.message || 'Não foi possível carregar essa legenda.', 'erro');
    } finally {
      if (this.legendasArquivo) this.legendasArquivo.value = '';
    }
  }

  _parseLegendas(conteudo) {
    const normalizado = String(conteudo).replace(/^\uFEFF/, '').replace(/\r\n?/g, '\n').trim();
    if (!normalizado) return [];
    const cues = [];
    for (const bloco of normalizado.split(/\n\s*\n/)) {
      const linhas = bloco.split('\n');
      const indiceTempo = linhas.findIndex(linha => /^\s*(?:\d{1,2}:)?\d{2}:\d{2}[,.]\d{1,3}\s*-->\s*(?:\d{1,2}:)?\d{2}:\d{2}[,.]\d{1,3}(?:\s+.*)?$/.test(linha));
      if (indiceTempo < 0 || indiceTempo >= linhas.length - 1) continue;
      const tempo = linhas[indiceTempo].match(/^\s*((?:\d{1,2}:)?\d{2}:\d{2}[,.]\d{1,3})\s*-->\s*((?:\d{1,2}:)?\d{2}:\d{2}[,.]\d{1,3})/);
      if (!tempo) continue;
      const inicio = this._tempoParaSeg(tempo[1]);
      const fim = this._tempoParaSeg(tempo[2]);
      const texto = linhas.slice(indiceTempo + 1).join('\n').trim();
      if (!Number.isFinite(inicio) || !Number.isFinite(fim) || fim < inicio || !texto) continue;
      cues.push({ inicio, fim, texto });
      if (cues.length > LIMITE_LEGENDA_CUES) break;
    }
    return cues.sort((a, b) => a.inicio - b.inicio || a.fim - b.fim);
  }

  _tempoParaSeg(t) {
    const partes = t.replace(',', '.').split(':');
    if (partes.length < 2 || partes.length > 3) return Number.NaN;
    const [segundoTxt, fracaoTxt = '0'] = partes.at(-1).split('.');
    const segundo = Number(segundoTxt);
    const fracao = Number(`0.${fracaoTxt.padEnd(3, '0').slice(0, 3)}`);
    const minuto = Number(partes.at(-2));
    const hora = partes.length === 3 ? Number(partes[0]) : 0;
    if (![segundo, fracao, minuto, hora].every(Number.isFinite) || segundo >= 60 || minuto >= 60) return Number.NaN;
    return hora * 3600 + minuto * 60 + segundo + fracao;
  }

  _atualizarLegendasUI() {
    const ativa = this.legendaAtiva && this.legendas.length > 0;
    this.legendasBtn?.classList.toggle('ativo', ativa);
    this.legendasBtn?.setAttribute('aria-pressed', String(ativa));
    this.legendasBtn?.setAttribute('aria-label', ativa ? 'Ocultar legendas (L)' : 'Exibir legendas (L)');
    this.legendasBtn?.setAttribute('title', this.legendasNome ? `${ativa ? 'Ocultar' : 'Exibir'} legenda: ${this.legendasNome}` : 'Carregue uma legenda para este vídeo');
  }

  _atualizarLoopABUI() {
    const loop = this.loopSegmento;
    const texto = this.loopABBtn?.querySelector('span');
    this.loopABBtn?.classList.toggle('ativo', !!loop);
    if (texto) texto.textContent = loop?.fim === null ? 'A' : 'A–B';
    if (!loop) {
      this.loopABBtn?.setAttribute('aria-label', 'Marcar início do loop A–B (J)');
      this.loopABBtn?.setAttribute('aria-pressed', 'false');
      this.loopABBtn?.setAttribute('title', 'Loop A–B · tecla J');
    } else if (loop.fim === null) {
      this.loopABBtn?.setAttribute('aria-label', 'Marcar ponto B do loop A–B (J)');
      this.loopABBtn?.setAttribute('aria-pressed', 'true');
      this.loopABBtn?.setAttribute('title', `Ponto A em ${this._formatarTempo(loop.inicio)} · avance e marque B`);
    } else {
      this.loopABBtn?.setAttribute('aria-label', 'Desativar loop A–B (J)');
      this.loopABBtn?.setAttribute('aria-pressed', 'true');
      this.loopABBtn?.setAttribute('title', `Loop de ${this._formatarTempo(loop.inicio)} a ${this._formatarTempo(loop.fim)}`);
    }
    const duracao = this.media?.duration;
    const mostra = Number.isFinite(duracao) && duracao > 0 && loop;
    this.progressoMarcadorA?.classList.toggle('oculto', !mostra);
    this.progressoMarcadorB?.classList.toggle('oculto', !mostra || loop?.fim === null);
    if (mostra) {
      this.progressoMarcadorA.style.left = `${Math.min(100, loop.inicio / duracao * 100)}%`;
      if (loop.fim !== null) this.progressoMarcadorB.style.left = `${Math.min(100, loop.fim / duracao * 100)}%`;
    }
  }

  _atualizarLegenda(forcar = false) {
    if (!this.media || !this.legendaAtiva || !this.legendas.length) {
      if (this.legendaCueIdx !== -1 || this.legendasEl.childNodes.length) {
        this.legendaCueIdx = -1;
        this.legendasEl.replaceChildren();
      }
      return;
    }
    const t = this.media.currentTime;
    let baixo = 0;
    let alto = this.legendas.length;
    while (baixo < alto) {
      const meio = (baixo + alto) >>> 1;
      if (this.legendas[meio].inicio <= t) baixo = meio + 1;
      else alto = meio;
    }
    const candidato = baixo - 1;
    const indice = candidato >= 0 && t <= this.legendas[candidato].fim ? candidato : -1;
    if (!forcar && indice === this.legendaCueIdx) return;
    this.legendaCueIdx = indice;
    this.legendasEl.replaceChildren();
    if (indice < 0) return;
    const linha = document.createElement('div');
    linha.className = 'midiaLegendaLinha';
    linha.textContent = this.legendas[indice].texto;
    this.legendasEl.appendChild(linha);
  }

  _formatarTempo(seg) {
    if (!isFinite(seg)) return '0:00';
    const h = Math.floor(seg / 3600);
    const m = Math.floor((seg % 3600) / 60);
    const s = Math.floor(seg % 60);
    return h > 0 ? `${h}:${m.toString().padStart(2,'0')}:${s.toString().padStart(2,'0')}` : `${m}:${s.toString().padStart(2,'0')}`;
  }

  _onEnded() {
    if (this.loopSegmento?.fim !== null && this.loopSegmento) {
      this.media.currentTime = this.loopSegmento.inicio;
      this.media.play().catch(() => {});
      return;
    }
    if (this.opcoes.loop && this.media) {
      this.media.currentTime = 0;
      this.media.play().catch(() => {});
    } else {
      if (!this.ehVideo) this._mostrarVisualizador(true);
      this.opcoes.onEnded?.();
    }
  }

  _onError(e) {
    console.error('Erro de mídia:', e);
    this._mostrarCarregando(false);
    const titulo = document.createElement('b');
    titulo.textContent = 'Erro ao reproduzir';
    const descricao = document.createElement('span');
    descricao.textContent = 'O arquivo pode estar corrompido, em formato não suportado ou o link expirou.';
    const tentar = document.createElement('button');
    tentar.className = 'btn prim';
    tentar.type = 'button';
    tentar.textContent = 'Tentar novamente';
    tentar.addEventListener('click', async () => {
      if (!this.opcoes.renovarUrl) {
        this.carregar(this.urlOriginal, this.ehVideo ? 'video' : 'audio');
        return;
      }
      tentar.disabled = true;
      try {
        const anterior = this.opcoes.mediaGrant;
        const renovada = await this.opcoes.renovarUrl();
        if (!renovada?.url || !renovada?.grant) throw new Error('O servidor não retornou um novo acesso.');
        if (this.destruido) {
          void window.api?.arquivoMediaRevogar?.(renovada.grant);
          return;
        }
        if (anterior && anterior !== renovada.grant) {
          void window.api?.arquivoMediaRevogar?.(anterior);
        }
        this.opcoes.mediaGrant = renovada.grant;
        this.carregar(renovada.url, this.ehVideo ? 'video' : 'audio');
      } catch (erro) {
        tentar.disabled = false;
        _toast('Não foi possível renovar o acesso à mídia: ' + (erro?.message || erro), 'erro');
      }
    });
    this.erroEl.replaceChildren(titulo, descricao, tentar);
    this.erroEl.classList.remove('oculto');
    this.opcoes.onError?.(e);
  }

  _limpar() {
    if (this.media) {
      this.media.pause();
      this.media.removeAttribute('src');
      this.media.removeAttribute('crossorigin');
      this.media.removeAttribute('referrerpolicy');
      this.media.load();
    }
    this._pararVisualizador();
    this.legendaCueIdx = -1;
    this.legendasEl.replaceChildren();
    this.erroEl.classList.add('oculto');
    this.progressoFillEl.style.width = '0%';
    this.progressoBufferEl.style.width = '0%';
    this.tempoAtualEl.textContent = '0:00';
    this.tempoTotalEl.textContent = '0:00';
    this._mostrarVisualizador(false);
    this.progressoHandleEl.style.left = '0%';
    this.progressoMarcadorA?.classList.add('oculto');
    this.progressoMarcadorB?.classList.add('oculto');
  }

  destruir() {
    this.destruido = true;
    clearTimeout(this.hideTimer);
    document.removeEventListener('keydown', this._tecladoHandler);
    window.removeEventListener('mousemove', this._dragProgressoBound);
    window.removeEventListener('mouseup', this._onMouseUp);
    this.progressoEl?.removeEventListener('click', this._clickProgressoBound);
    this.progressoEl?.removeEventListener('mousedown', this._onMouseDownProgresso);
    this.progressoEl?.removeEventListener('keydown', this._tecladoProgressoBound);
    this.volumeSlider?.removeEventListener('input', this._onVolumeInput);
    this.legendasArquivo?.removeEventListener('change', this._onArquivoLegenda);
    this.container?.removeEventListener('click', this._onContainerClick);
    this.container?.removeEventListener('mousemove', this._onContainerMouseMove);
    this.container?.removeEventListener('mouseleave', this._onContainerMouseLeave);
    if (this.video) {
      this.video.removeEventListener('loadstart', this._onLoadStart);
      this.video.removeEventListener('canplay', this._onCanPlay);
      this.video.removeEventListener('play', this._onPlay);
      this.video.removeEventListener('pause', this._onPause);
      this.video.removeEventListener('ended', this._handleEnded);
      this.video.removeEventListener('error', this._handleError);
      this.video.removeEventListener('timeupdate', this._onTimeUpdate);
      this.video.removeEventListener('durationchange', this._onDurationChange);
      this.video.removeEventListener('progress', this._onProgress);
      this.video.removeEventListener('volumechange', this._onVolumeChange);
      this.video.removeEventListener('ratechange', this._onRateChange);
      this.video.removeEventListener('enterpictureinpicture', this._onEnterPiP);
      this.video.removeEventListener('leavepictureinpicture', this._onLeavePiP);
    }
    if (this.audio) {
      this.audio.removeEventListener('loadstart', this._onLoadStart);
      this.audio.removeEventListener('canplay', this._onCanPlay);
      this.audio.removeEventListener('play', this._onPlay);
      this.audio.removeEventListener('pause', this._onPause);
      this.audio.removeEventListener('ended', this._handleEnded);
      this.audio.removeEventListener('error', this._handleError);
      this.audio.removeEventListener('timeupdate', this._onTimeUpdate);
      this.audio.removeEventListener('durationchange', this._onDurationChange);
      this.audio.removeEventListener('progress', this._onProgress);
      this.audio.removeEventListener('volumechange', this._onVolumeChange);
      this.audio.removeEventListener('ratechange', this._onRateChange);
      this.audio.removeEventListener('enterpictureinpicture', this._onEnterPiP);
      this.audio.removeEventListener('leavepictureinpicture', this._onLeavePiP);
    }
    document.removeEventListener('fullscreenchange', this._onFullscreenChange);
    document.removeEventListener('visibilitychange', this._onVisibilityChange);
    this._limpar();
    this._liberarAudioContext();
    this.container._player = null;
  }
}

// =====================================================================
// Integração com o app (janela modal DS)
// =====================================================================

let midiaPlayerAtual = null;

async function abrirMidia(url, nome, tipo, mediaGrant, caminho) {
  if (midiaPlayerAtual) fecharMidia();
  const invoker = document.activeElement;
  const html = `
    <div class="janelaFundo" id="midiaModal">
      <div class="janela janelaMidia" role="dialog" aria-modal="true" aria-labelledby="midiaTituloAtivo" tabindex="-1">
        <div class="janelaCabeca">
          <h2 id="midiaTituloAtivo"></h2>
          <button class="janelaX" type="button" onclick="fecharMidia()" aria-label="Fechar player">×</button>
        </div>
        <div class="janelaCorpo janelaCorpoMidia">
          <div id="midiaContainer"></div>
        </div>
      </div>
    </div>
  `;
  const wrapper = document.createElement('div');
  wrapper.innerHTML = html;
  wrapper.querySelector('#midiaTituloAtivo').textContent = String(nome ?? 'Mídia');
  document.body.appendChild(wrapper);

  const modal = wrapper.querySelector('#midiaModal');
  const dialog = modal.querySelector('[role="dialog"]');
  const container = modal.querySelector('#midiaContainer');
  modal._wrapper = wrapper;
  modal._invoker = invoker;
  midiaPlayerAtual = new MediaPlayer(container, {
    autoPlay: true,
    volume: 0.8,
    mediaGrant: mediaGrant || null,
    renovarUrl: caminho ? async () => {
      const resposta = await window.api?.arquivoMediaUrl?.(caminho);
      if (!resposta?.ok || !resposta.data) {
        throw new Error(resposta?.error || 'O servidor local não está disponível.');
      }
      return resposta.data;
    } : null,
    onEnded: () => { /* opcional: próximo da playlist */ },
    onError: (e) => _toast('Erro ao reproduzir: ' + e.message, 'erro'),
  });
  midiaPlayerAtual.carregar(url, tipo);

  modal.addEventListener('click', (e) => { if (e.target === modal) fecharMidia(); });
  const tecla = (e) => {
    if (e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation();
      fecharMidia();
      return;
    }
    window.__elidisk_ui?.manterFocoNoConteiner?.(e, dialog);
  };
  modal._escHandler = tecla;
  document.addEventListener('keydown', tecla, true);
  dialog.querySelector('.janelaX')?.focus();
}

function fecharMidia() {
  const modal = document.getElementById('midiaModal');
  if (midiaPlayerAtual) {
    const grant = midiaPlayerAtual.opcoes.mediaGrant;
    if (grant) void window.api?.arquivoMediaRevogar?.(grant);
    midiaPlayerAtual.destruir();
    midiaPlayerAtual = null;
  }
  if (!modal) return;
  document.removeEventListener('keydown', modal._escHandler, true);
  const invoker = modal._invoker;
  modal._wrapper?.remove();
  if (invoker?.isConnected && invoker.getClientRects().length) invoker.focus();
  else document.querySelector('main')?.focus();
}

// Exporta para uso global
window.abrirMidia = abrirMidia;
window.fecharMidia = fecharMidia;
