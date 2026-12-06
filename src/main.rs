//! EliDisk — o Telegram como unidade de disco no Windows.
//!
//! Casca em Rust (winit + wry/WebView2) carregando a interface original;
//! o backend Rust responde ao contrato `window.api` e implementa os recursos
//! extras. Também roda como servidor MCP (`--mcp`) e diagnóstico (`--diagnostico`).
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod bandeja;
mod domain;
mod infra;
mod services;
mod ui;

use std::time::{Duration, Instant};

use serde_json::{json, Value};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::window::{Window, WindowId};
use wry::WebViewBuilder;

use app::Backend;

const INTERVALO_TICK: Duration = Duration::from_millis(400);
const INTERVALO_TICK_BANDEJA: Duration = Duration::from_secs(1);
const INTERVALO_ESTADO: Duration = Duration::from_millis(1_000);
const LIMITE_IPC_BYTES: usize = 36 * 1024 * 1024;

pub enum UserEvent {
    Ipc(String),
    IpcGrande(u64),
    /// Ação escolhida no menu da bandeja (abrir, unidade, montar, desmontar, sair).
    Bandeja(String),
    /// Clique no ícone da bandeja.
    BandejaClique,
}

struct Shell {
    // A WebView precisa ser destruída antes da janela.
    webview: Option<wry::WebView>,
    janela: Option<Window>,
    backend: Backend,
    bandeja: Option<bandeja::Bandeja>,
    proxy: EventLoopProxy<UserEvent>,
    ultimo_tick: Instant,
    ultimo_push: Instant,
    ultimo_estado: String,
    iniciar_oculto: bool,
    oculta_bandeja: bool,
    encerrando: bool,
}

impl Shell {
    fn new(proxy: EventLoopProxy<UserEvent>, iniciar_oculto: bool) -> Self {
        Self {
            webview: None,
            janela: None,
            backend: Backend::novo(),
            bandeja: None,
            proxy,
            ultimo_tick: Instant::now() - INTERVALO_TICK,
            ultimo_push: Instant::now() - INTERVALO_ESTADO,
            ultimo_estado: String::new(),
            iniciar_oculto,
            oculta_bandeja: false,
            encerrando: false,
        }
    }

    fn avaliar(&self, js: &str) {
        if let Some(webview) = &self.webview {
            let _ = webview.evaluate_script(js);
        }
    }

    fn push_estado(&mut self) {
        if self.oculta_bandeja {
            self.atualizar_bandeja_minima();
            return;
        }
        let estado = self.backend.estado_json();
        self.atualizar_bandeja(&estado);
        let Ok(json_estado) = serde_json::to_string(&estado) else {
            return;
        };
        if json_estado == self.ultimo_estado {
            return;
        }
        self.ultimo_estado = json_estado.clone();
        let literal = serde_json::to_string(&json_estado).unwrap_or_else(|_| "\"{}\"".into());
        self.avaliar(&format!("window.__pushEstado({literal});"));
    }

    fn atualizar_bandeja(&mut self, estado: &Value) {
        let Some(icone) = self.bandeja.as_mut() else {
            return;
        };
        let montado = estado.get("mounted").map(|m| !m.is_null()).unwrap_or(false);
        let letra = estado
            .pointer("/mounted/letter")
            .and_then(Value::as_str)
            .unwrap_or("");
        let conectado = estado.get("user").map(|u| !u.is_null()).unwrap_or(false);
        icone.atualizar(montado, letra, conectado);
    }

    fn atualizar_bandeja_minima(&mut self) {
        let (montado, letra, conectado) = self.backend.estado_bandeja();
        if let Some(icone) = self.bandeja.as_mut() {
            icone.atualizar(montado, letra, conectado);
        }
    }

    fn mostrar_janela(&mut self) {
        let estava_oculta = self.oculta_bandeja;
        if let Some(janela) = &self.janela {
            janela.set_minimized(false);
            janela.set_visible(true);
            janela.focus_window();
        }
        self.oculta_bandeja = false;
        if estava_oculta {
            self.ultimo_estado.clear();
            self.push_estado();
        }
    }

    /// Fecha a janela e continua na bandeja (como o original). Na primeira
    /// vez, mostra antes o aviso do design system dentro da própria janela;
    /// ao confirmar, a UI chama `ocultarJanela` e só então escondemos.
    fn ocultar_para_bandeja(&mut self) {
        if self.bandeja.is_none() {
            self.mostrar_janela();
            self.avaliar("window.__avisoTray && window.__avisoTray('A bandeja do sistema não está disponível. O EliDisk continuará aberto.');");
            return;
        }
        if !self.backend.config.tray_dica {
            self.backend.config.tray_dica = true;
            self.backend.config.salvar();
            self.backend.log("info", "app", "Fechamento interceptado: exibindo aviso da bandeja (1ª vez).");
            self.mostrar_janela();
            self.avaliar("window.__mostrarAvisoBandeja && window.__mostrarAvisoBandeja();");
            return;
        }
        self.executar_ocultar();
    }

    /// Esconde a janela de verdade (chamado pelo DS ou direto nos próximos fechamentos).
    fn executar_ocultar(&mut self) -> bool {
        if self.encerrando || self.oculta_bandeja {
            return true;
        }
        if self.bandeja.is_none() {
            self.mostrar_janela();
            self.avaliar("window.__avisoTray && window.__avisoTray('A bandeja do sistema não está disponível. O EliDisk continuará aberto.');");
            return false;
        }
        self.backend.log("info", "app", "Janela oculta na bandeja (a unidade segue montada).");
        if let Some(janela) = &self.janela {
            janela.set_visible(false);
        }
        self.oculta_bandeja = self.janela.is_some();
        self.oculta_bandeja
    }

    fn minimizar_para_bandeja(&mut self) {
        if self.encerrando || self.oculta_bandeja {
            return;
        }
        if self.bandeja.is_some() {
            let _ = self.executar_ocultar();
        } else if let Some(janela) = &self.janela {
            janela.set_minimized(false);
            janela.set_visible(true);
            self.avaliar("window.__avisoTray && window.__avisoTray('A bandeja do sistema não está disponível. O EliDisk continuará aberto.');");
        }
    }

    fn sair(&mut self, event_loop: &ActiveEventLoop) {
        if self.backend.ocupado() {
            // Confirmação pelo design system, dentro da janela do app.
            self.mostrar_janela();
            self.avaliar("window.__confirmarSaida && window.__confirmarSaida();");
            return;
        }
        self.encerrando = true;
        event_loop.exit();
    }

    fn tratar_bandeja(&mut self, acao: &str, event_loop: &ActiveEventLoop) {
        match acao {
            "abrir" => self.mostrar_janela(),
            "unidade" => {
                let letra = self.backend.montador.letra.clone();
                if !letra.is_empty() {
                    abrir_caminho(&format!("{letra}:\\"));
                }
            }
            "montar" => {
                let letra = self.backend.config.letra.clone();
                if let Err(e) = self.backend.executar("montar", &[json!(letra)]) {
                    self.mostrar_janela();
                    if let Ok(lit) = serde_json::to_string(&e) {
                        self.avaliar(&format!("window.__avisoTray && window.__avisoTray({lit});"));
                    }
                }
                self.push_estado();
            }
            "desmontar" => {
                let _ = self.backend.executar("desmontar", &[]);
                self.push_estado();
            }
            "sair" => self.sair(event_loop),
            _ => {}
        }
    }

    fn responder_ipc(&self, id: u64, valor: Value) {
        let payload = serde_json::to_string(&valor)
            .unwrap_or_else(|_| r#"{"ok":false,"error":"falha ao serializar"}"#.to_string());
        let literal = serde_json::to_string(&payload).unwrap_or_else(|_| "\"{}\"".into());
        self.avaliar(&format!("window.__ipcResolve({id}, {literal});"));
    }

    fn tratar_ipc(&mut self, mensagem: &str, event_loop: &ActiveEventLoop) {
        let Ok(pedido) = serde_json::from_str::<Value>(mensagem) else {
            return;
        };
        let id = pedido.get("id").and_then(Value::as_u64).unwrap_or(0);
        let cmd = pedido.get("cmd").and_then(Value::as_str).unwrap_or("");
        let args: Vec<Value> = pedido
            .get("args")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();

        // Comandos da casca: as janelas do design system pedem estas ações.
        if cmd == "ocultarJanela" {
            let ocultou = self.executar_ocultar();
            self.responder_ipc(
                id,
                if ocultou {
                    json!({ "ok": true, "data": true })
                } else {
                    json!({ "ok": false, "error": "A bandeja do sistema não está disponível." })
                },
            );
            return;
        }
        if cmd == "sairApp" {
            self.responder_ipc(id, json!({ "ok": true, "data": true }));
            self.encerrando = true;
            event_loop.exit();
            return;
        }

        let resposta = match self.backend.executar(cmd, &args) {
            Ok(dados) => json!({ "ok": true, "data": dados }),
            Err(erro) => json!({ "ok": false, "error": erro }),
        };
        self.responder_ipc(id, resposta);
        self.push_estado();
    }
}

impl ApplicationHandler<UserEvent> for Shell {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.janela.is_some() {
            return;
        }
        let mut atributos = Window::default_attributes()
            .with_title("EliDisk")
            .with_inner_size(LogicalSize::new(1040.0, 700.0))
            .with_min_inner_size(LogicalSize::new(760.0, 540.0))
            .with_visible(!self.iniciar_oculto);
        if let Some((rgba, w, h)) = bandeja::rgba_icone() {
            if let Ok(icone) = winit::window::Icon::from_rgba(rgba, w, h) {
                atributos = atributos.with_window_icon(Some(icone));
            }
        }
        let janela = match event_loop.create_window(atributos) {
            Ok(j) => j,
            Err(e) => {
                eprintln!("EliDisk: não foi possível criar a janela: {e}");
                event_loop.exit();
                return;
            }
        };

        let proxy = self.proxy.clone();
        let html = ui::montar_html();
        let webview = WebViewBuilder::new()
            .with_html(html)
            .with_background_color((7, 11, 18, 255))
            // O HTML do app é carregado por `with_html` (origem null). Não
            // permita que a WebView navegue para file:, javascript: ou sites;
            // links externos passam pela API e são abertos pelo sistema.
            .with_navigation_handler(|url| url == "about:blank")
            .with_ipc_handler(move |pedido| {
                let body = pedido.body();
                if body.len() > LIMITE_IPC_BYTES {
                    if let Some(id) = id_mensagem_ipc(body) {
                        let _ = proxy.send_event(UserEvent::IpcGrande(id));
                    }
                    return;
                }
                let _ = proxy.send_event(UserEvent::Ipc(body.to_string()));
            })
            .build(&janela);

        match webview {
            Ok(w) => {
                self.webview = Some(w);
                self.bandeja = bandeja::Bandeja::criar();
                if self.bandeja.is_none() {
                    self.backend.log("erro", "app", "Ícone da bandeja não criado — fechar a janela encerra o EliDisk.");
                    janela.set_visible(true);
                    self.oculta_bandeja = false;
                } else {
                    self.oculta_bandeja = self.iniciar_oculto;
                }
                self.janela = Some(janela);
                self.push_estado();
            }
            Err(e) => {
                eprintln!("EliDisk: falha ao criar o WebView2: {e}");
                event_loop.exit();
            }
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, evento: UserEvent) {
        match evento {
            UserEvent::Ipc(mensagem) => self.tratar_ipc(&mensagem, event_loop),
            UserEvent::IpcGrande(id) => self.responder_ipc(
                id,
                json!({ "ok": false, "error": "A solicitação excede o limite de 36 MiB." }),
            ),
            UserEvent::Bandeja(acao) => self.tratar_bandeja(&acao, event_loop),
            UserEvent::BandejaClique => self.mostrar_janela(),
        }
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _id: WindowId,
        evento: WindowEvent,
    ) {
        if matches!(evento, WindowEvent::CloseRequested) {
            if self.encerrando {
                event_loop.exit();
            } else {
                self.ocultar_para_bandeja();
            }
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if !self.oculta_bandeja
            && self
                .janela
                .as_ref()
                .and_then(|janela| janela.is_minimized())
                .unwrap_or(false)
        {
            self.minimizar_para_bandeja();
        }
        let intervalo_tick = if self.oculta_bandeja {
            INTERVALO_TICK_BANDEJA
        } else {
            INTERVALO_TICK
        };
        if self.ultimo_tick.elapsed() >= intervalo_tick {
            self.ultimo_tick = Instant::now();
            self.backend.tick();
        }
        if self.ultimo_push.elapsed() >= INTERVALO_ESTADO {
            self.ultimo_push = Instant::now();
            self.push_estado();
        }
        event_loop.set_control_flow(ControlFlow::WaitUntil(Instant::now() + intervalo_tick));
    }

}

// ---------- instância única ----------

#[cfg(windows)]
mod instancia {
    use std::ffi::c_void;

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateMutexW(seguranca: *mut c_void, dono: i32, nome: *const u16) -> *mut c_void;
        fn GetLastError() -> u32;
    }

    pub struct Guarda(*mut c_void);

    impl Drop for Guarda {
        fn drop(&mut self) {
            // O mutex é liberado pelo sistema ao encerrar o processo.
            let _ = self.0;
        }
    }

    pub fn adquirir() -> Option<Guarda> {
        let nome: Vec<u16> = "Local\\EliDisk-SingleInstance\0".encode_utf16().collect();
        let h = unsafe { CreateMutexW(std::ptr::null_mut(), 0, nome.as_ptr()) };
        if h.is_null() {
            return Some(Guarda(h));
        }
        // ERROR_ALREADY_EXISTS = 183
        if unsafe { GetLastError() } == 183 {
            None
        } else {
            Some(Guarda(h))
        }
    }

    pub fn focar_janela() {
        #[link(name = "user32")]
        extern "system" {
            fn FindWindowW(classe: *const u16, titulo: *const u16) -> *mut c_void;
            fn SetForegroundWindow(h: *mut c_void) -> i32;
            fn ShowWindow(h: *mut c_void, cmd: i32) -> i32;
        }
        let titulo: Vec<u16> = "EliDisk\0".encode_utf16().collect();
        unsafe {
            let h = FindWindowW(std::ptr::null(), titulo.as_ptr());
            if !h.is_null() {
                ShowWindow(h, 9); // SW_RESTORE
                SetForegroundWindow(h);
            }
        }
    }
}

#[cfg(not(windows))]
mod instancia {
    pub struct Guarda;
    pub fn adquirir() -> Option<Guarda> {
        Some(Guarda)
    }
    pub fn focar_janela() {}
}

/// Identidade do app no Windows (agrupamento na barra e notificações).
#[cfg(windows)]
fn definir_app_user_model_id() {
    #[link(name = "shell32")]
    extern "system" {
        fn SetCurrentProcessExplicitAppUserModelID(id: *const u16) -> i32;
    }
    let id: Vec<u16> = "tech.elidisk.app\0".encode_utf16().collect();
    unsafe {
        SetCurrentProcessExplicitAppUserModelID(id.as_ptr());
    }
}

#[cfg(not(windows))]
fn definir_app_user_model_id() {}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();

    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!("EliDisk {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!(
            "EliDisk {}\n\n\
             Uso:\n  EliDisk.exe            abre a interface\n  EliDisk.exe --oculto   inicia só na bandeja\n  \
             EliDisk.exe --mcp      servidor MCP (stdio)\n  \
             EliDisk.exe --diagnostico  imprime o diagnóstico em JSON\n  EliDisk.exe --version  versão\n",
            env!("CARGO_PKG_VERSION")
        );
        return Ok(());
    }
    if args.iter().any(|a| a == "--mcp") {
        services::mcp::rodar()?;
        return Ok(());
    }
    if args.iter().any(|a| a == "--diagnostico") {
        let pasta = domain::pasta_dados_padrao();
        let d = services::diagnostico::executar(&pasta.to_string_lossy());
        println!("{}", serde_json::to_string_pretty(&d)?);
        return Ok(());
    }

    let guarda = instancia::adquirir();
    if guarda.is_none() {
        instancia::focar_janela();
        return Ok(());
    }

    definir_app_user_model_id();
    let event_loop = EventLoop::<UserEvent>::with_user_event().build()?;
    let proxy = event_loop.create_proxy();
    bandeja::instalar_ganchos(proxy.clone());
    let iniciar_oculto = args.iter().any(|a| a == "--oculto");
    let mut shell = Shell::new(proxy, iniciar_oculto);
    event_loop.run_app(&mut shell)?;
    drop(shell); // Backend::drop executa o shutdown uma única vez.
    drop(guarda);
    Ok(())
}

fn abrir_caminho(caminho: &str) {
    use std::process::Command;
    let mut cmd = Command::new("explorer.exe");
    cmd.arg(caminho);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let _ = cmd.spawn();
}

fn id_mensagem_ipc(body: &str) -> Option<u64> {
    let restante = body.strip_prefix("{\"id\":")?;
    let tamanho = restante.bytes().take_while(u8::is_ascii_digit).count();
    if tamanho == 0 || tamanho > 20 {
        return None;
    }
    restante.get(..tamanho)?.parse().ok()
}
