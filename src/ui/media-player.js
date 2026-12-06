// =====================================================================
// EliDisk â€” Media Player
// Player de vÃ­deo/Ã¡udio com controles customizados, PiP, legendas
// Depende de window.__elidisk_ui (toast/esc) exposto pelo app.js, com fallback local.
// =====================================================================

const _ui = window.__elidisk_ui || {};
const _toast = _ui.toast || ((m, t) => { try { console.log((t || 'info') + ': ' + m); } catch (e) {} });
const _esc = _ui.esc || (String || ((s) => String(s ?? '').replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;')));

class MediaPlayer {
  constructor(container, opcoes = {}) {
    this.container = container;
    this.opcoes = {
      autoPlay: opcoes.autoPlay ?? true,
      loop: opcoes.loop ?? false,
      volume: opcoes.volume ?? 0.8,
      playbackRate: opcoes.playbackRate ?? 1,
      legendasUrl: opcoes.legendasUrl ?? null,
      token: opcoes.token ?? null,
      onEnded: opcoes.onEnded ?? null,
      onError: opcoes.onError ?? null,
      onTimeUpdate: opcoes.onTimeUpdate ?? null,
    };

    this.media = null;
    this.video = null;
    this.audio = null;
    this.canvas = null;
    this.ctx = null;
    this.animId = null;
    this.dadosAudio = null;
    this.fonteAudio = null;
    this.legendas = [];
    this.legendaIdx = -1;
    this.controlesVisiveis = false;
    this.hideTimer = null;
    this.isFullscreen = false;
    this.isPiP = false;
    this.ultimoVolume = this.opcoes.volume;
    this.arrastandoProgresso = false;

    this._criarEstrutura();
    this._bindEventos();
    this._carregarLegendasSeHouver();
  }

  _criarEstrutura() {
    this.container.className = 'midiaPlayer';
    this.container.innerHTML = `
      <div class="midiaCarregando oculto">
        <div class="midiaCarregandoSpinner"></div>
      </div>
      <video class="oculto" playsinline webkit-playsinline></video>
      <audio class="oculto"></audio>
      <div class="midiaVisualizador oculto"><canvas></canvas></div>
      <div class="midiaLegendas"></div>
      <div class="midiaErro oculto"></div>
      <div class="midiaControles">
        <div class="midiaProgresso" role="slider" aria-label="Progresso" tabindex="0">
          <div class="midiaProgressoBarra">
            <div class="midiaProgressoBuffer"></div>
            <div class="midiaProgressoFill"></div>
            <div class="midiaProgressoHandle"></div>
          </div>
          <span class="midiaTempo midiaTempoAtual">0:00</span>
          <span class="midiaTempo midiaTempoTotal">0:00</span>
        </div>
        <div class="midiaControlesLinha">
          <div class="midiaGrupo">
            <button class="midiaBtn" data-acao="pularAtras10" aria-label="Voltar 10s (â†)" title="Voltar 10s">
              <svg class="ico" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M19 12H5"/><path d="M12 19l-7-7 7-7"/></svg>
            </button>
            <button class="midiaBtn" data-acao="playPause" aria-label="Play/Pause (EspaÃ§o)" title="Play/Pause">
              <svg class="ico playIco" viewBox="0 0 24 24" fill="currentColor"><path d="M8 5v14l11-7z"/></svg>
              <svg class="ico pauseIco oculto" viewBox="0 0 24 24" fill="currentColor"><rect x="6" y="4" width="4" height="16"/><rect x="14" y="4" width="4" height="16"/></svg>
            </button>
            <button class="midiaBtn" data-acao="pularFrente10" aria-label="AvanÃ§ar 10s (â†’)" title="AvanÃ§ar 10s">
              <svg class="ico" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M5 12h14"/><path d="M12 5l7 7-7 7"/></svg>
            </button>
          </div>
          <div class="midiaGrupo">
            <button class="midiaBtn" data-acao="velocidade" aria-label="Velocidade" title="Velocidade: 1x">
              <span class="ico velocidadeTxt">1Ã—</span>
            </button>
            <button class="midiaBtn" data-acao="legendas" aria-label="Legendas (L)" title="Legendas">
              <svg class="ico" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><rect x="2" y="4" width="20" height="16" rx="2"/><path d="M8 12h8"/><path d="M8 16h5"/></svg>
            </button>
          </div>
          <div style="flex:1"></div>
          <div class="midiaGrupo">
            <button class="midiaBtn" data-acao="mudo" aria-label="Mudo (M)" title="Mudo">
              <svg class="ico volumeAlto" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><polygon points="11 5 6 9 2 9 2 15 6 15 11 19 11 5"/><path d="M19 17c0-2.5-1.5-4-3-4s-3 1.5-3 4"/></svg>
              <svg class="ico volumeBaixo oculto" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><polygon points="11 5 6 9 2 9 2 15 6 15 11 19 11 5"/></svg>
              <svg class="ico mudo oculto" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><polygon points="11 5 6 9 2 9 2 15 6 15 11 19 11 5"/><line x1="23" y1="9" x2="17" y2="15"/><line x1="17" y1="9" x2="23" y2="15"/></svg>
            </button>
            <input type="range" class="midiaVolumeSlider" min="0" max="1" step="0.05" value="${this.opcoes.volume}" aria-label="Volume">
          </div>
          <div class="midiaGrupo">
            <button class="midiaBtn midiaPiPBtn" data-acao="pip" aria-label="Picture-in-Picture (P)" title="Picture-in-Picture">
              <svg class="ico" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M21 9V6a2 2 0 0 0-2-2H5a2 2 0 0 0-2 2v10a2 2 0 0 0 2 2h4"/><rect x="13" y="13" width="8" height="8" rx="2"/></svg>
            </button>
            <button class="midiaBtn" data-acao="fullscreen" aria-label="Tela cheia (F)" title="Tela cheia">
              <svg class="ico fsEnter" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M8 3H5a2 2 0 0 0-2 2v3"/><path d="M21 8V5a2 2 0 0 0-2-2h-3"/><path d="M3 16v3a2 2 0 0 0 2 2h3"/><path d="M16 21h3a2 2 0 0 0 2-2v-3"/></svg>
              <svg class="ico fsExit oculto" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M8 3v3a2 2 0 0 1-2 2H3"/><path d="M21 8h-3a2 2 0 0 1-2-2V3"/><path d="M3 16h3a2 2 0 0 1 2-2v-3"/><path d="M16 21h3a2 2 0 0 1 2 2v3"/></svg>
            </button>
          </div>
        </div>
      </div>
    `;

    // ReferÃªncias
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
    this.tempoAtualEl = this.container.querySelector('.midiaTempoAtual');
    this.tempoTotalEl = this.container.querySelector('.midiaTempoTotal');

    this.playPauseBtn = this.container.querySelector('[data-acao="playPause"]');
    this.playIco = this.container.querySelector('.playIco');
    this.pauseIco = this.container.querySelector('.pauseIco');
    this.velocidadeBtn = this.container.querySelector('[data-acao="velocidade"]');
    this.velocidadeTxt = this.container.querySelector('.velocidadeTxt');
    this.legendasBtn = this.container.querySelector('[data-acao="legendas"]');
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
    // BotÃµes via delegaÃ§Ã£o
    this._onContainerClick = (e) => {
      const btn = e.target.closest('[data-acao]');
      if (!btn) return;
      const acao = btn.dataset.acao;
      this[acao]?.call(this);
    };
    this.container.addEventListener('click', this._onContainerClick);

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
    this._onMouseUp = () => { this.arrastandoProgresso = false; };
    window.addEventListener('mouseup', this._onMouseUp);
    this._tecladoProgressoBound = (e) => this._tecladoProgresso(e);
    this.progressoEl.addEventListener('keydown', this._tecladoProgressoBound);

    // Teclado global
    this._tecladoHandler = (e) => this._tecladoGlobal(e);
    document.addEventListener('keydown', this._tecladoHandler);

    // Mouse move para mostrar controles (vÃ­deo)
    this._onContainerMouseMove = () => this._mostrarControles();
    this.container.addEventListener('mousemove', this._onContainerMouseMove);
    this.container.addEventListener('mouseleave', this._esconderControles);

    // Media events - store handlers for cleanup
    this._onLoadStart = () => this._mostrarCarregando(true);
    this._onCanPlay = () => this._mostrarCarregando(false);
    this._onPlay = () => this._atualizarPlayPause();
    this._onPause = () => this._atualizarPlayPause();
    this._onEnded = () => this._onEnded();
    this._onError = (e) => this._onError(e);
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
      m.addEventListener('ended', this._onEnded);
      m.addEventListener('error', this._onError);
      m.addEventListener('timeupdate', this._onTimeUpdate);
      m.addEventListener('durationchange', this._onDurationChange);
      m.addEventListener('progress', this._onProgress);
      m.addEventListener('volumechange', this._onVolumeChange);
      m.addEventListener('ratechange', this._onRateChange);
      m.addEventListener('enterpictureinpicture', this._onEnterPiP);
      m.addEventListener('leavepictureinpicture', this._onLeavePiP);
    });

    document.addEventListener('fullscreenchange', this._onFullscreenChange);

    this.container._player = this;
  }

  // ========== API pÃºblica ==========

  carregar(url, tipo) {
    this._limpar();
    this.ehVideo = tipo === 'video' || /\.(mp4|webm|mkv|mov|m4v)$/i.test(url);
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
    this._carregarComAuth(url);
  }

  async _carregarComAuth(url) {
    const token = this.opcoes.token;
    try {
      if (token) {
        const resp = await fetch(url, { headers: { Authorization: 'Bearer ' + token } });
        if (!resp.ok) throw new Error('HTTP ' + resp.status);
        const blob = await resp.blob();
        const objectUrl = URL.createObjectURL(blob);
        this.media.src = objectUrl;
        this._objectUrl = objectUrl;
      } else {
        this.media.src = url;
      }
    } catch (e) {
      this._onError(e);
      return;
    }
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
      this._animarVisualizador();
    } catch (e) {
      console.warn('Web Audio API nÃ£o disponÃ­vel:', e);
    }
  }

  _animarVisualizador() {
    if (!this.analisador || !this.ctx || this.media !== this.audio) return;
    this.animId = requestAnimationFrame(() => this._animarVisualizador());
    this.analisador.getByteFrequencyData(this.dadosAudio);
    const w = this.canvas.width = Math.max(1, this.container.clientWidth || this.container.offsetWidth || 400);
    const h = this.canvas.height = 80;
    this.ctx.fillStyle = '#000';
    this.ctx.fillRect(0, 0, w, h);
    const barraW = w / this.dadosAudio.length * 1.2;
    for (let i = 0; i < this.dadosAudio.length; i++) {
      const altura = (this.dadosAudio[i] / 255) * h * 0.8;
      const x = i * barraW;
      const grad = this.ctx.createLinearGradient(x, h, x, h - altura);
      grad.addColorStop(0, '#22e1ff');
      grad.addColorStop(1, '#3dff9a');
      this.ctx.fillStyle = grad;
      this.ctx.fillRect(x, h - altura, barraW, altura);
    }
  }

  _mostrarVisualizador(mostrar) {
    if (this.visualizadorEl) this.visualizadorEl.classList.toggle('oculto', !mostrar);
  }

  // ========== AÃ§Ãµes de botÃµes ==========

  playPause() {
    if (!this.media) return;
    if (this.media.paused) {
      this.media.play().catch(() => {});
      if (!this.ehVideo) this._mostrarVisualizador(true);
    } else {
      this.media.pause();
      if (!this.ehVideo) this._mostrarVisualizador(false);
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
    if (this.legendas.length === 0) { _toast('Nenhuma legenda disponÃ­vel',  'aviso'); return; }
    this.legendaIdx = (this.legendaIdx + 1) % (this.legendas.length + 1); // +1 para "desligado"
    this._aplicarLegenda();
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
    this.playPauseBtn?.setAttribute('aria-label', pausado ? 'Play (EspaÃ§o)' : 'Pause (EspaÃ§o)');
    if (!this.ehVideo) this._mostrarVisualizador(!pausado);
  }

  _atualizarProgresso() {
    if (!this.media || this.arrastandoProgresso) return;
    const pct = this.media.duration ? (this.media.currentTime / this.media.duration) * 100 : 0;
    this.progressoFillEl.style.width = `${pct}%`;
    this.tempoAtualEl.textContent = this._formatarTempo(this.media.currentTime);
    this._atualizarLegenda();
    this.opcoes.onTimeUpdate?.(this.media.currentTime, this.media.duration);
  }

  _atualizarTempoTotal() {
    if (!this.media) return;
    this.tempoTotalEl.textContent = this._formatarTempo(this.media.duration || 0);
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
    const pct = Math.max(0, Math.min(1, (e.clientX - rect.left) / rect.width));
    this.media.currentTime = pct * (this.media.duration || 0);
  }

  _dragProgresso(e) {
    if (!this.arrastandoProgresso || !this.media) return;
    const rect = this.progressoBarraEl.getBoundingClientRect();
    const pct = Math.max(0, Math.min(1, (e.clientX - rect.left) / rect.width));
    this.media.currentTime = pct * (this.media.duration || 0);
    this.progressoFillEl.style.width = `${pct * 100}%`;
    this.tempoAtualEl.textContent = this._formatarTempo(this.media.currentTime);
  }

  _tecladoProgresso(e) {
    if (!this.media) return;
    if (e.key === 'ArrowLeft') this._pular(-5);
    else if (e.key === 'ArrowRight') this._pular(5);
    else if (e.key === 'Home') this.media.currentTime = 0;
    else if (e.key === 'End') this.media.currentTime = this.media.duration || 0;
  }

  _tecladoGlobal(e) {
    // Ignora se estiver digitando em input
    if (e.target.tagName === 'INPUT' || e.target.tagName === 'TEXTAREA' || e.target.isContentEditable) return;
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
      case '0': case '1': case '2': case '3': case '4': case '5': case '6': case '7': case '8': case '9':
        if (this.media.duration) this.media.currentTime = (parseInt(e.key) / 10) * this.media.duration; break;
    }
  }

  _definirVolume(v) {
    if (!this.media) return;
    this.media.volume = Math.max(0, Math.min(1, v));
    this.volumeSlider.value = this.media.volume;
    this.ultimoVolume = this.media.volume > 0 ? this.media.volume : this.ultimoVolume;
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
  }

  _atualizarVelocidadeUI() {
    if (!this.media) return;
    this.velocidadeTxt.textContent = `${this.media.playbackRate}Ã—`;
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
  }

  _carregarLegendasSeHouver() {
    // Se houver URL de legenda passada, carrega
    if (this.opcoes.legendasUrl) {
      fetch(this.opcoes.legendasUrl)
        .then(r => r.text())
        .then(txt => { this.legendas = this._parseSRT(txt); })
        .catch(() => {});
    }
  }

  _parseSRT(txt) {
    const blocos = txt.trim().split(/\n\s*\n/);
    return blocos.map(b => {
      const linhas = b.trim().split('\n');
      if (linhas.length < 3) return null;
      const tempo = linhas[1].match(/(\d{2}:\d{2}:\d{2},\d{3})\s*-->\s*(\d{2}:\d{2}:\d{2},\d{3})/);
      if (!tempo) return null;
      return {
        inicio: this._tempoParaSeg(tempo[1]),
        fim: this._tempoParaSeg(tempo[2]),
        texto: linhas.slice(2).join('\n')
      };
    }).filter(Boolean);
  }

  _tempoParaSeg(t) {
    const [h, m, s] = t.split(':');
    const [seg, ms] = s.split(',');
    return parseInt(h) * 3600 + parseInt(m) * 60 + parseInt(seg) + parseInt(ms) / 1000;
  }

  _aplicarLegenda() {
    // Remove legenda atual
    this.legendasEl.innerHTML = '';
    if (this.legendaIdx >= this.legendas.length) return; // Desligado
    const leg = this.legendas[this.legendaIdx];
    const div = document.createElement('div');
    div.className = 'midiaLegendaLinha';
    div.textContent = leg.texto;
    this.legendasEl.appendChild(div);
  }

  _atualizarLegenda() {
    if (!this.media || this.legendaIdx >= this.legendas.length) return;
    const t = this.media.currentTime;
    const leg = this.legendas[this.legendaIdx];
    if (t >= leg.inicio && t <= leg.fim) {
      if (!this.legendasEl.querySelector('.midiaLegendaLinha')) this._aplicarLegenda();
    } else {
      this.legendasEl.innerHTML = '';
      // Procura prÃ³xima
      for (let i = 0; i < this.legendas.length; i++) {
        if (t >= this.legendas[i].inicio && t <= this.legendas[i].fim) {
          this.legendaIdx = i;
          this._aplicarLegenda();
          break;
        }
      }
    }
  }

  _formatarTempo(seg) {
    if (!isFinite(seg)) return '0:00';
    const h = Math.floor(seg / 3600);
    const m = Math.floor((seg % 3600) / 60);
    const s = Math.floor(seg % 60);
    return h > 0 ? `${h}:${m.toString().padStart(2,'0')}:${s.toString().padStart(2,'0')}` : `${m}:${s.toString().padStart(2,'0')}`;
  }

  _onEnded() {
    if (this.opcoes.loop && this.media) {
      this.media.currentTime = 0;
      this.media.play().catch(() => {});
    } else {
      if (!this.ehVideo) this._mostrarVisualizador(false);
      this.opcoes.onEnded?.();
    }
  }

  _onError(e) {
    console.error('Erro de mÃ­dia:', e);
    this._mostrarCarregando(false);
    this.erroEl.innerHTML = `<b>Erro ao reproduzir</b><span>O arquivo pode estar corrompido, em formato nÃ£o suportado ou o link expirou.</span><button class="btn prim" onclick="this.closest('.midiaPlayer')._player?.carregar('${this.media?.src}')">Tentar novamente</button>`;
    this.erroEl.classList.remove('oculto');
    this.opcoes.onError?.(e);
  }

  _limpar() {
    if (this.media) {
      this.media.pause();
      this.media.src = '';
      this.media.load();
    }
    if (this._objectUrl) { URL.revokeObjectURL(this._objectUrl); this._objectUrl = null; }
    if (this.animId) cancelAnimationFrame(this.animId);
    this.legendasEl.innerHTML = '';
    this.erroEl.classList.add('oculto');
    this.progressoFillEl.style.width = '0%';
    this.progressoBufferEl.style.width = '0%';
    this.tempoAtualEl.textContent = '0:00';
    this.tempoTotalEl.textContent = '0:00';
    this._mostrarVisualizador(false);
  }

  destruir() {
    document.removeEventListener('keydown', this._tecladoHandler);
    window.removeEventListener('mousemove', this._dragProgresso);
    window.removeEventListener('mouseup', this._onMouseUp);
    this.progressoEl?.removeEventListener('click', this._clickProgresso);
    this.progressoEl?.removeEventListener('mousedown', this._onMouseDownProgresso);
    this.progressoEl?.removeEventListener('keydown', this._tecladoProgresso);
    this.volumeSlider?.removeEventListener('input', this._onVolumeInput);
    this.container?.removeEventListener('click', this._onContainerClick);
    this.container?.removeEventListener('mousemove', this._onContainerMouseMove);
    this.container?.removeEventListener('mouseleave', this._esconderControles);
    if (this.video) {
      this.video.removeEventListener('loadstart', this._onLoadStart);
      this.video.removeEventListener('canplay', this._onCanPlay);
      this.video.removeEventListener('play', this._onPlay);
      this.video.removeEventListener('pause', this._onPause);
      this.video.removeEventListener('ended', this._onEnded);
      this.video.removeEventListener('error', this._onError);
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
      this.audio.removeEventListener('ended', this._onEnded);
      this.audio.removeEventListener('error', this._onError);
      this.audio.removeEventListener('timeupdate', this._onTimeUpdate);
      this.audio.removeEventListener('durationchange', this._onDurationChange);
      this.audio.removeEventListener('progress', this._onProgress);
      this.audio.removeEventListener('volumechange', this._onVolumeChange);
      this.audio.removeEventListener('ratechange', this._onRateChange);
      this.audio.removeEventListener('enterpictureinpicture', this._onEnterPiP);
      this.audio.removeEventListener('leavepictureinpicture', this._onLeavePiP);
    }
    document.removeEventListener('fullscreenchange', this._onFullscreenChange);
    this._limpar();
    if (this.ctxAudio) this.ctxAudio.close().catch(() => {});
    this.container._player = null;
  }
}

// =====================================================================
// IntegraÃ§Ã£o com o app (janela modal DS)
// =====================================================================

let midiaPlayerAtual = null;

async function abrirMidia(url, nome, tipo, token) {
  // Fecha player anterior se houver
  if (midiaPlayerAtual) midiaPlayerAtual.destruir();

  // Cria modal DS
  const html = `
    <div class="janelaFundo" id="midiaModal">
      <div class="janela" style="width: min(900px, 95vw); max-height: 90vh; padding: 0;">
        <div class="janelaCabeca">
          <h2>${_esc(nome)}</h2>
          <button class="janelaX" onclick="fecharMidia()" aria-label="Fechar">Ã—</button>
        </div>
        <div class="janelaCorpo" style="padding: 0; max-height: 80vh; overflow: hidden;">
          <div id="midiaContainer"></div>
        </div>
      </div>
    </div>
  `;
  const fundo = document.createElement('div');
  fundo.innerHTML = html;
  document.body.appendChild(fundo);

  const container = document.getElementById('midiaContainer');
  midiaPlayerAtual = new MediaPlayer(container, {
    autoPlay: true,
    volume: 0.8,
    token: token || null,
    onEnded: () => { /* opcional: prÃ³ximo da playlist */ },
    onError: (e) => _toast('Erro ao reproduzir: ' + e.message,  'erro'),
  });
  midiaPlayerAtual.carregar(url, tipo);

  // Fecha ao clicar no fundo
  fundo.addEventListener('click', (e) => { if (e.target === fundo) fecharMidia(); });
  // ESC para fechar
  const escHandler = (e) => { if (e.key === 'Escape') { fecharMidia(); document.removeEventListener('keydown', escHandler); } };
  document.addEventListener('keydown', escHandler);
  fundo._escHandler = escHandler;
}

function fecharMidia() {
  const modal = document.getElementById('midiaModal');
  if (midiaPlayerAtual) {
    midiaPlayerAtual.destruir();
    midiaPlayerAtual = null;
  }
  if (modal) {
    document.removeEventListener('keydown', modal._escHandler);
    modal.remove();
  }
}

// Exporta para uso global
window.abrirMidia = abrirMidia;
window.fecharMidia = fecharMidia;