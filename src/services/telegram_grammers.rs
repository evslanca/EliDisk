//! Adapter MTProto **real** (crate `grammers` 0.12, assíncrona sobre tokio),
//! item 1 da lista de melhorias.
//!
//! Login de verdade com as credenciais do usuário (api_id/api_hash de
//! my.telegram.org): código por telefone (`request_login_code`/`sign_in`),
//! senha 2FA via SRP interno da lib (`check_password`) e QR Code via RPCs crus
//! `auth.exportLoginToken`/`auth.importLoginToken`. A sessão persiste num
//! arquivo próprio por conta (`sessions/<conta>.session`, JSON com home DC +
//! chaves de autenticação por DC) — sem depender do storage sqlite/libsql.
//!
//! A trait `TelegramService` é síncrona (roda na thread da UI): cada operação
//! bloqueia só o suficiente via `block_on` no runtime dedicado do adapter.
//! Sem api_id/api_hash na conta ativa, o backend usa o `TelegramMock`.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use base64::Engine as _;
use grammers_client::client::{LoginToken, PasswordToken};
use grammers_client::media::Uploaded;
use grammers_client::message::InputMessage;
use grammers_client::{Client, InvocationError, SenderPool, SignInError};
use grammers_session::types::{DcOption, PeerId, PeerInfo, PeerRef, UpdateState, UpdatesState};
use grammers_session::{BoxFuture, Session, SessionData};
use grammers_tl_types as tl;
use serde_json::{json, Value};

use super::telegram::{Conversa, EstadoLogin, MensagemCanal, TelegramService};
use super::transferencia::{
    atualizar, caminho_diario, caminho_parcial, id_arquivo_aleatorio, limitar_historico,
    pode_iniciar, DiarioEnvio, PedidoTransferencia, ProgressoTransferencia, TAMANHO_CHUNK,
};

// ---------------------------------------------------------------------------
// Persistência de sessão própria (substitui o SqliteSession/libsql)
// ---------------------------------------------------------------------------

struct SessaoArquivo {
    dados: Mutex<SessionData>,
    caminho: PathBuf,
}

impl SessaoArquivo {
    fn carregar(caminho: &Path) -> Result<Self, io::Error> {
        let conteudo = match std::fs::read_to_string(caminho) {
            Ok(txt) => Some(txt),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(e),
        };

        let mut migrar_legado = false;
        let dados = match conteudo {
            None => SessionData::default(),
            Some(txt) => {
                let envelope = serde_json::from_str::<Value>(&txt)
                    .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
                let sessao = if envelope.get("version").is_some()
                    || envelope.get("sessionEnc").is_some()
                {
                    if envelope.get("version").and_then(Value::as_i64) != Some(1) {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidData,
                            "versão da sessão Telegram protegida não suportada",
                        ));
                    }
                    let cifrado = envelope
                        .get("sessionEnc")
                        .and_then(Value::as_str)
                        .ok_or_else(|| {
                            io::Error::new(
                                io::ErrorKind::InvalidData,
                                "conteúdo protegido da sessão Telegram ausente",
                            )
                        })?;
                    let claro = crate::infra::segredo::revelar(cifrado).ok_or_else(|| {
                        io::Error::new(
                            io::ErrorKind::PermissionDenied,
                            "não foi possível descriptografar a sessão Telegram com a conta Windows atual",
                        )
                    })?;
                    serde_json::from_str::<Value>(&claro)
                        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?
                } else {
                    migrar_legado = true;
                    envelope
                };
                Self::interpretar(sessao)?
            }
        };

        let sessao = Self {
            dados: Mutex::new(dados),
            caminho: caminho.to_path_buf(),
        };
        if migrar_legado {
            if let Err(e) = sessao.persistir() {
                // Não deixe uma sessão legada em texto claro no disco se a
                // proteção não estiver disponível. O usuário terá de entrar
                // novamente caso a migração não possa ser concluída.
                let _ = std::fs::remove_file(caminho);
                return Err(io::Error::new(
                    e.kind(),
                    format!("falha ao proteger sessão Telegram legada; arquivo removido: {e}"),
                ));
            }
        }
        Ok(sessao)
    }

    fn interpretar(v: Value) -> Result<SessionData, io::Error> {
        let mut dados = SessionData::default();
        if let Some(dc) = v
            .get("home_dc")
            .and_then(Value::as_i64)
            .and_then(|dc| i32::try_from(dc).ok())
        {
            dados.home_dc = dc;
        }
        if let Some(arr) = v.get("dc_options").and_then(Value::as_array) {
            for item in arr {
                let Some(id) = item
                    .get("id")
                    .and_then(Value::as_i64)
                    .and_then(|id| i32::try_from(id).ok())
                    .filter(|id| *id != 0)
                else {
                    continue;
                };
                let Some(ipv4) = item
                    .get("ipv4")
                    .and_then(Value::as_str)
                    .and_then(|s| std::net::SocketAddrV4::from_str(s).ok())
                else {
                    continue;
                };
                let ipv6 = item
                    .get("ipv6")
                    .and_then(Value::as_str)
                    .and_then(|s| std::net::SocketAddrV6::from_str(s).ok())
                    .unwrap_or_else(|| std::net::SocketAddrV6::from_str("[::1]:443").unwrap());
                let auth_key = item
                    .get("auth_key")
                    .and_then(Value::as_str)
                    .and_then(|s| base64::engine::general_purpose::STANDARD.decode(s).ok())
                    .and_then(|b| <[u8; 256]>::try_from(b.as_slice()).ok());
                dados.dc_options.insert(
                    id,
                    DcOption {
                        id,
                        ipv4,
                        ipv6,
                        auth_key,
                    },
                );
            }
        }
        Ok(dados)
    }

    fn persistir(&self) -> Result<(), io::Error> {
        let dados = self.trancar()?;
        let lista: Vec<Value> = dados
            .dc_options
            .values()
            .filter(|o| o.auth_key.is_some())
            .map(|o| {
                json!({
                    "id": o.id,
                    "ipv4": o.ipv4.to_string(),
                    "ipv6": o.ipv6.to_string(),
                    "auth_key": o.auth_key.map(|k| base64::engine::general_purpose::STANDARD.encode(k)),
                })
            })
            .collect();
        let txt = json!({ "home_dc": dados.home_dc, "dc_options": lista }).to_string();
        let cifrado = crate::infra::segredo::proteger(&txt).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::Other,
                "DPAPI indisponível; sessão Telegram não foi gravada",
            )
        })?;
        let envelope = json!({ "version": 1, "sessionEnc": cifrado }).to_string();
        let tmp = self.caminho.with_extension("tmp");
        if let Err(e) = std::fs::write(&tmp, envelope) {
            let _ = std::fs::remove_file(&tmp);
            return Err(e);
        }
        if let Err(e) = std::fs::rename(&tmp, &self.caminho) {
            let _ = std::fs::remove_file(&tmp);
            return Err(e);
        }
        Ok(())
    }

    fn trancar(&self) -> Result<std::sync::MutexGuard<'_, SessionData>, io::Error> {
        self.dados
            .lock()
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))
    }
}

impl Session for SessaoArquivo {
    type Error = io::Error;

    fn home_dc_id(&self) -> Result<i32, io::Error> {
        Ok(self.trancar()?.home_dc)
    }

    fn set_home_dc_id(&self, dc_id: i32) -> BoxFuture<'_, Result<(), io::Error>> {
        Box::pin(async move {
            self.trancar()?.home_dc = dc_id;
            self.persistir()?;
            Ok(())
        })
    }

    fn dc_option(&self, dc_id: i32) -> Result<Option<DcOption>, io::Error> {
        Ok(self.trancar()?.dc_options.get(&dc_id).cloned())
    }

    fn set_dc_option(&self, dc_option: &DcOption) -> BoxFuture<'_, Result<(), io::Error>> {
        let dc_option = dc_option.clone();
        Box::pin(async move {
            self.trancar()?.dc_options.insert(dc_option.id, dc_option);
            self.persistir()?;
            Ok(())
        })
    }

    fn peer(&self, peer: PeerId) -> BoxFuture<'_, Result<Option<PeerInfo>, io::Error>> {
        Box::pin(async move { Ok(self.trancar()?.peer_infos.get(&peer).cloned()) })
    }

    fn cache_peer(&self, peer: PeerInfo) -> BoxFuture<'_, Result<(), io::Error>> {
        Box::pin(async move {
            let mut dados = self.trancar()?;
            dados
                .peer_infos
                .entry(peer.id())
                .or_insert_with(|| peer.clone())
                .extend_info(&peer);
            Ok(())
        })
    }

    fn updates_state(&self) -> BoxFuture<'_, Result<UpdatesState, io::Error>> {
        Box::pin(async move { Ok(self.trancar()?.updates_state.clone()) })
    }

    fn set_update_state(&self, update: UpdateState) -> BoxFuture<'_, Result<(), io::Error>> {
        Box::pin(async move {
            let mut dados = self.trancar()?;
            match update {
                UpdateState::All(estado) => dados.updates_state = estado,
                UpdateState::Primary { pts, date, seq } => {
                    dados.updates_state.pts = pts;
                    dados.updates_state.date = date;
                    dados.updates_state.seq = seq;
                }
                UpdateState::Secondary { qts } => dados.updates_state.qts = qts,
                UpdateState::Channel { id, pts } => {
                    dados.updates_state.channels.retain(|c| c.id != id);
                    dados
                        .updates_state
                        .channels
                        .push(grammers_session::types::ChannelState { id, pts });
                }
            }
            Ok(())
        })
    }
}

// ---------------------------------------------------------------------------
// Adapter
// ---------------------------------------------------------------------------

pub struct TelegramGrammers {
    api_id: i32,
    api_hash: String,
    session_path: PathBuf,
    runtime: tokio::runtime::Runtime,
    client: Arc<Mutex<Option<Client>>>,
    estado: EstadoLogin,
    telefone: String,
    login_token: Option<LoginToken>,
    password_token: Option<PasswordToken>,
    qr_token: Vec<u8>,
    transferencias: Arc<Mutex<Vec<ProgressoTransferencia>>>,
    cancelamentos: Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>,
}

impl TelegramGrammers {
    pub fn novo(api_id: i32, api_hash: String, session_path: PathBuf) -> Self {
        // Multi-thread: os jobs de transferência rodam em segundo plano e não
        // travam o laço de eventos da UI (o `block_on` do login continua valendo).
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("runtime tokio do adapter MTProto");
        Self {
            api_id,
            api_hash,
            session_path,
            runtime,
            client: Arc::new(Mutex::new(None)),
            estado: EstadoLogin::Desconectado,
            telefone: String::new(),
            login_token: None,
            password_token: None,
            qr_token: Vec::new(),
            transferencias: Arc::new(Mutex::new(Vec::new())),
            cancelamentos: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    fn garantir_cliente(&self) -> Result<Client, String> {
        // Fast path: client already exists
        if let Ok(guard) = self.client.lock() {
            if let Some(c) = guard.as_ref() {
                return Ok(c.clone());
            }
        }
        // Slow path: create client (needs mutable access)
        drop(self.client.lock()); // release lock before creating
        if let Some(pai) = self.session_path.parent() {
            let _ = std::fs::create_dir_all(pai);
        }
        let session = std::sync::Arc::new(
            SessaoArquivo::carregar(&self.session_path)
                .map_err(|e| format!("não foi possível carregar a sessão Telegram: {e}"))?,
        );
        let pool = SenderPool::new(session.clone(), self.api_id);
        let client = Client::new(pool.handle.clone());
        let SenderPool {
            runner, updates, ..
        } = pool;
        let mut updates_rx = updates;
        self.runtime.spawn(runner.run());
        self.runtime.spawn(async move {
            while updates_rx.recv().await.is_some() {
                // Drena updates para o canal não travar o runner (itens de sync vêm depois).
            }
        });
        if let Ok(mut guard) = self.client.lock() {
            *guard = Some(client.clone());
        }
        Ok(client)
    }

    fn traduzir_invocacao(e: &InvocationError) -> String {
        match e {
            InvocationError::Rpc(rpc) => traduzir_erro(&rpc.to_string()),
            outro => format!("Erro de conexão com o Telegram: {outro}"),
        }
    }
}

impl TelegramService for TelegramGrammers {
    fn real(&self) -> bool {
        true
    }
    fn estado(&self) -> &EstadoLogin {
        &self.estado
    }
    fn telefone(&self) -> &str {
        &self.telefone
    }

    fn iniciar_codigo(&mut self, telefone: &str) -> Result<(), String> {
        let t = telefone.trim().to_string();
        if t.len() < 8 || !t.starts_with('+') {
            return Err(
                "Informe o telefone no formato internacional, ex.: +5511999999999".to_string(),
            );
        }
        let client = self.garantir_cliente()?;
        let api_hash = self.api_hash.clone();
        let token = self
            .runtime
            .block_on(client.request_login_code(&t, &api_hash))
            .map_err(|e| Self::traduzir_invocacao(&e))?;
        self.telefone = t;
        self.login_token = Some(token);
        self.estado = EstadoLogin::AguardandoCodigo;
        Ok(())
    }

    fn restaurar_sessao(&mut self, telefone: &str) {
        self.telefone = telefone.trim().to_string();
        let ok = match self.garantir_cliente() {
            Ok(client) => matches!(self.runtime.block_on(client.is_authorized()), Ok(true)),
            Err(_) => false,
        };
        self.estado = if ok {
            EstadoLogin::Conectado
        } else {
            EstadoLogin::Desconectado
        };
    }

    fn confirmar_codigo(&mut self, codigo: &str) -> Result<(), String> {
        if self.estado != EstadoLogin::AguardandoCodigo {
            return Err("Nenhum login por código em andamento".to_string());
        }
        let client = self.garantir_cliente()?;
        let Some(token) = self.login_token.as_ref() else {
            return Err("Peça um novo código de login.".to_string());
        };
        let codigo = codigo.trim().to_string();
        match self.runtime.block_on(client.sign_in(token, &codigo)) {
            Ok(_user) => {
                self.login_token = None;
                self.estado = EstadoLogin::Conectado;
                Ok(())
            }
            Err(SignInError::PasswordRequired(pt)) => {
                self.password_token = Some(pt);
                self.estado = EstadoLogin::AguardandoSenha;
                Ok(())
            }
            Err(SignInError::InvalidCode) => {
                Err("Código incorreto. Confira os números e tente de novo.".to_string())
            }
            Err(SignInError::SignUpRequired) => Err(
                "Este número ainda não tem conta. Crie a conta primeiro no app oficial do Telegram."
                    .to_string(),
            ),
            Err(SignInError::InvalidPassword(pt)) => {
                self.password_token = Some(pt);
                self.estado = EstadoLogin::AguardandoSenha;
                Err("Senha de verificação em duas etapas incorreta.".to_string())
            }
            Err(SignInError::Other(e)) => Err(Self::traduzir_invocacao(&e)),
        }
    }

    fn confirmar_senha(&mut self, senha: &str) -> Result<(), String> {
        if self.estado != EstadoLogin::AguardandoSenha {
            return Err("Nenhuma verificação de senha em andamento".to_string());
        }
        if senha.is_empty() {
            return Err("Digite a senha 2FA".to_string());
        }
        let Some(pt) = self.password_token.take() else {
            return Err("Peça o código de login de novo para continuar.".to_string());
        };
        let client = self.garantir_cliente()?;
        let senha_bytes = senha.as_bytes().to_vec();
        match self
            .runtime
            .block_on(client.check_password(pt, senha_bytes))
        {
            Ok(_user) => {
                self.estado = EstadoLogin::Conectado;
                Ok(())
            }
            Err(SignInError::InvalidPassword(pt)) => {
                self.password_token = Some(pt);
                Err("Senha de verificação em duas etapas incorreta.".to_string())
            }
            Err(SignInError::PasswordRequired(pt)) => {
                self.password_token = Some(pt);
                Err("O Telegram ainda exige a senha de duas etapas.".to_string())
            }
            Err(SignInError::InvalidCode) => Err("Código inválido.".to_string()),
            Err(SignInError::SignUpRequired) => {
                Err("Cadastro necessário no app oficial.".to_string())
            }
            Err(SignInError::Other(e)) => Err(Self::traduzir_invocacao(&e)),
        }
    }

    fn iniciar_qr(&mut self) -> Result<String, String> {
        let client = self.garantir_cliente()?;
        let req = tl::functions::auth::ExportLoginToken {
            api_id: self.api_id,
            api_hash: self.api_hash.clone(),
            except_ids: Vec::new(),
        };
        let resp = self
            .runtime
            .block_on(client.invoke(&req))
            .map_err(|e| Self::traduzir_invocacao(&e))?;
        let token = match resp {
            tl::enums::auth::LoginToken::Token(t) => t.token,
            tl::enums::auth::LoginToken::MigrateTo(_) => {
                return Err(
                    "O Telegram pediu migração de servidor (DC). Use o login por telefone."
                        .to_string(),
                )
            }
            tl::enums::auth::LoginToken::Success(_) => {
                // Já autorizado por este token: trata como conectado.
                self.estado = EstadoLogin::Conectado;
                return Ok(String::new());
            }
        };
        self.qr_token = token.clone();
        self.estado = EstadoLogin::AguardandoQr;
        let b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(&token);
        Ok(format!("tg://login?token={b64}"))
    }

    fn confirmar_qr(&mut self) -> Result<(), String> {
        if self.estado != EstadoLogin::AguardandoQr {
            return Err("Nenhum QR Code em andamento".to_string());
        }
        let client = self.garantir_cliente()?;
        let req = tl::functions::auth::ImportLoginToken {
            token: self.qr_token.clone(),
        };
        match self.runtime.block_on(client.invoke(&req)) {
            Ok(tl::enums::auth::LoginToken::Token(_))
            | Ok(tl::enums::auth::LoginToken::Success(_)) => {
                self.estado = EstadoLogin::Conectado;
                self.qr_token.clear();
                Ok(())
            }
            Ok(tl::enums::auth::LoginToken::MigrateTo(_)) => {
                self.estado = EstadoLogin::Desconectado;
                self.qr_token.clear();
                Err("QR_MIGRATE: migração de DC não suportada nesta versão — use o login por telefone.".to_string())
            }
            Err(e) if e.is("TOKEN_EXPIRED") || e.is("TOKEN_INVALID") => {
                self.estado = EstadoLogin::Desconectado;
                self.qr_token.clear();
                Err("QR_EXPIRED".to_string())
            }
            Err(e) => Err(e.to_string()), // ainda não escaneado: o tick sonda de novo
        }
    }

    fn cancelar_qr(&mut self) {
        if self.estado == EstadoLogin::AguardandoQr {
            self.estado = EstadoLogin::Desconectado;
            self.qr_token.clear();
        }
    }

    fn sair(&mut self) {
        if let Ok(mapa) = self.cancelamentos.lock() {
            for flag in mapa.values() {
                flag.store(true, Ordering::SeqCst);
            }
        }
        if let Ok(mut lista) = self.transferencias.lock() {
            lista.clear();
        }
        if let Ok(mut mapa) = self.cancelamentos.lock() {
            mapa.clear();
        }
        if let Ok(client) = self.garantir_cliente() {
            let _ = self.runtime.block_on(client.sign_out());
            client.disconnect();
        }
        if let Ok(mut guard) = self.client.lock() {
            *guard = None;
        }
        self.login_token = None;
        self.password_token = None;
        self.estado = EstadoLogin::Desconectado;
        self.qr_token.clear();
        let _ = std::fs::remove_file(&self.session_path);
    }

    fn conversas(&self) -> Vec<Conversa> {
        // Diálogos reais entram no item de sincronização; por ora, só Salvas.
        if self.estado.conectado() {
            vec![Conversa {
                id: "salvas".into(),
                titulo: "Mensagens salvas".into(),
                tipo: "salvas".into(),
                mensagens: 0,
            }]
        } else {
            Vec::new()
        }
    }

    // ---------- pastas = canais privados (item 3) ----------
    fn criar_canal(&mut self, titulo: &str) -> Result<String, String> {
        if !self.estado.conectado() {
            return Err("Conecte-se ao Telegram primeiro.".to_string());
        }
        let client = self.garantir_cliente()?;
        let handle = self.runtime.handle().clone();
        let titulo_owned = titulo.to_string();
        let resultado = handle.block_on(async move {
            let req = tl::functions::channels::CreateChannel {
                broadcast: true, // canal (broadcast), não megagrupo
                megagroup: false,
                for_import: false,
                forum: false,
                title: titulo_owned,
                about: "Pasta do EliDisk - sincronização automática de arquivos".to_string(),
                geo_point: None,
                address: None,
                ttl_period: None,
            };
            let resp = client
                .invoke(&req)
                .await
                .map_err(|e| format!("Falha ao criar canal: {e}"))?;
            // O ID do canal está no updates (chats) - match em todas as variantes
            let chats = match resp {
                tl::enums::Updates::Updates(u) => u.chats,
                tl::enums::Updates::Combined(u) => u.chats,
                tl::enums::Updates::UpdateShort(_) => Vec::new(),
                tl::enums::Updates::UpdateShortSentMessage(_) => Vec::new(),
                _ => Vec::new(),
            };
            for chat in chats {
                if let tl::enums::Chat::Channel(c) = chat {
                    return Ok(c.id.to_string());
                }
            }
            Err("Canal criado mas não encontrado na resposta.".to_string())
        });
        resultado
    }

    fn listar_canais(&self) -> Vec<Conversa> {
        if !self.estado.conectado() {
            return Vec::new();
        }
        let client = match self.garantir_cliente() {
            Ok(c) => c,
            Err(_) => return Vec::new(),
        };
        let handle = self.runtime.handle().clone();
        handle.block_on(async move {
            let mut canais = Vec::new();
            let mut iter = client.iter_dialogs();
            while let Some(dialog) = iter.next().await.ok().flatten() {
                let peer = dialog.peer();
                match peer {
                    grammers_client::peer::Peer::Channel(c) => {
                        // Inclui canais (broadcast) e megagrupos
                        let tipo = if c.raw.broadcast {
                            "canal"
                        } else {
                            "megagrupo"
                        };
                        canais.push(Conversa {
                            id: c.id().to_string(),
                            titulo: c.title().to_string(),
                            tipo: tipo.into(),
                            mensagens: 0,
                        });
                    }
                    grammers_client::peer::Peer::Group(c) => {
                        canais.push(Conversa {
                            id: c.id().to_string(),
                            titulo: c.title().unwrap_or("").to_string(),
                            tipo: "grupo".into(),
                            mensagens: 0,
                        });
                    }
                    _ => {}
                }
            }
            // Adiciona "Mensagens salvas" no topo
            let mut resultado = vec![Conversa {
                id: "salvas".into(),
                titulo: "Mensagens salvas".into(),
                tipo: "salvas".into(),
                mensagens: 0,
            }];
            resultado.extend(canais);
            resultado
        })
    }

    fn mensagens_canal(&self, canal_id: &str, limite: usize) -> Result<Vec<MensagemCanal>, String> {
        if !self.estado.conectado() {
            return Err("Conecte-se ao Telegram primeiro.".to_string());
        }
        let client = self.garantir_cliente()?;
        let canal_id = canal_id
            .parse::<i64>()
            .map_err(|_| "ID do canal inválido".to_string())?
            .to_string();
        let handle = self.runtime.handle().clone();
        handle.block_on(async move {
            // Primeiro, encontra o PeerRef do canal iterando dialogs
            let mut peer_ref = None;
            let mut iter = client.iter_dialogs();
            while let Some(dialog) = iter.next().await.ok().flatten() {
                let p = dialog.peer();
                if let grammers_client::peer::Peer::Channel(c) = p {
                    if c.id().to_string() == canal_id {
                        peer_ref = Some(c.to_ref().await.ok().flatten());
                        break;
                    }
                }
            }
            let peer_ref = match peer_ref {
                Some(Some(pr)) => pr,
                _ => return Err("Canal não encontrado ou sem acesso.".to_string()),
            };

            let mut msgs = Vec::new();
            let mut iter = client.iter_messages(peer_ref);
            let mut count = 0;
            while let Some(msg) = iter.next().await.ok().flatten() {
                if count >= limite {
                    break;
                }
                if let Some(media) = msg.media() {
                    // Match no enum Media para extrair Document
                    if let grammers_client::media::Media::Document(doc) = media {
                        let nome = doc
                            .name()
                            .map(|s| s.to_string())
                            .unwrap_or_else(|| format!("arquivo_{}.bin", msg.id()));
                        // date() retorna Timestamp, usamos as_second() para pegar segundos
                        let data_ms = (msg.date().as_second() as u64) * 1000;
                        let tamanho = doc.size().unwrap_or(0) as u64;
                        let mime = doc
                            .mime_type()
                            .unwrap_or("application/octet-stream")
                            .to_string();
                        msgs.push(MensagemCanal {
                            id: msg.id(),
                            data_ms,
                            arquivo_nome: Some(nome),
                            arquivo_tamanho: Some(tamanho),
                            arquivo_mime: Some(mime),
                            msg_id: msg.id(),
                            hash_simples: None,
                        });
                    }
                }
                count += 1;
            }
            Ok(msgs)
        })
    }

    fn enviar_para_canal(
        &mut self,
        canal_id: &str,
        pedido: PedidoTransferencia,
    ) -> Result<(), String> {
        if !self.estado.conectado() {
            return Err("Conecte-se ao Telegram primeiro.".to_string());
        }
        // Modifica o pedido para usar o canal específico
        let mut pedido_canal = pedido;
        pedido_canal.conversa = canal_id.to_string();
        // O envio real usa o peer do canal em vez de "salvas"
        // Para isso, precisamos modificar a lógica de envio para aceitar peer customizado
        // Por enquanto, reusa a transferir_iniciar normal (vai para "salvas")
        // TODO: implementar envio para canal específico
        self.transferir_iniciar(pedido_canal)
    }

    fn transferir_iniciar(&mut self, pedido: PedidoTransferencia) -> Result<(), String> {
        if !self.estado.conectado() {
            return Err("Conecte-se ao Telegram primeiro para transferir arquivos.".to_string());
        }
        if !pode_iniciar(&self.transferencias, &pedido.direcao) {
            return Err(format!(
                "Limite de {} simultâneas atingido. Aguarde uma terminar.",
                if pedido.direcao == "enviar" {
                    "uploads"
                } else {
                    "downloads"
                }
            ));
        }
        let client = self.garantir_cliente()?;
        if let Ok(lista) = self.transferencias.lock() {
            if lista
                .iter()
                .any(|p| p.id == pedido.id && p.status == "rodando")
            {
                return Ok(());
            }
        }
        let flag = Arc::new(AtomicBool::new(false));
        if let Ok(mut mapa) = self.cancelamentos.lock() {
            mapa.insert(pedido.id.clone(), flag.clone());
        }
        if let Ok(mut lista) = self.transferencias.lock() {
            lista.retain(|p| p.id != pedido.id);
            lista.push(ProgressoTransferencia::novo(&pedido));
        }
        let lista = self.transferencias.clone();
        let cancelamentos_thread = self.cancelamentos.clone();
        let pedido_thread = pedido.clone();
        let flag_thread = flag.clone();
        // Job assíncrono no runtime do adapter: evita criar uma thread de SO por transferência.
        let _ = self.runtime.spawn(async move {
            let resultado = if pedido_thread.direcao == "enviar" {
                enviar_para_telegram(&client, &pedido_thread, &lista, &flag_thread).await
            } else {
                baixar_do_telegram(&client, &pedido_thread, &lista, &flag_thread).await
            };
            if let Ok(mut mapa) = cancelamentos_thread.lock() {
                mapa.remove(&pedido_thread.id);
            }
            match resultado {
                Ok(msg_id) => atualizar(&lista, &pedido_thread.id, |p| {
                    p.status = "concluida".into();
                    p.msg_id = msg_id;
                    p.retomavel = false;
                    p.mensagem = "Concluído.".into();
                    if p.total > 0 {
                        p.feito = p.total;
                    }
                }),
                Err(e) if e == "CANCELADO" => atualizar(&lista, &pedido_thread.id, |p| {
                    p.status = "cancelada".into();
                    p.retomavel = true;
                    p.mensagem = "Cancelado — pode retomar depois.".into();
                }),
                Err(e) => atualizar(&lista, &pedido_thread.id, |p| {
                    p.status = "erro".into();
                    p.retomavel = true;
                    p.mensagem = e;
                }),
            }
            limitar_historico(&lista);
        });
        Ok(())
    }

    fn transferir_cancelar(&mut self, id: &str) {
        if let Ok(mapa) = self.cancelamentos.lock() {
            if let Some(flag) = mapa.get(id) {
                flag.store(true, Ordering::SeqCst);
            }
        }
        if let Ok(mut lista) = self.transferencias.lock() {
            if let Some(p) = lista.iter_mut().find(|p| p.id == id) {
                if p.status == "rodando" {
                    p.mensagem = "Cancelando...".into();
                }
            }
        }
    }

    fn transferir_limpar(&mut self, id: &str) {
        if let Ok(mut lista) = self.transferencias.lock() {
            lista.retain(|p| !(p.id == id && p.status != "rodando"));
        }
        if let Ok(mut mapa) = self.cancelamentos.lock() {
            mapa.remove(id);
        }
    }

    fn transferencias(&self) -> Vec<ProgressoTransferencia> {
        self.transferencias
            .lock()
            .map(|l| l.clone())
            .unwrap_or_default()
    }
}

// ---------------------------------------------------------------------------
// Motor de transferência real (chunks, retomada, cancelamento e FloodWait)
// ---------------------------------------------------------------------------

async fn peer_salvas(client: &Client) -> Result<PeerRef, String> {
    let me = client
        .get_me()
        .await
        .map_err(|e| format!("Falha ao obter a conta conectada: {e}"))?;
    me.to_ref()
        .await
        .map_err(|e| format!("Falha ao resolver a conversa: {e}"))?
        .ok_or_else(|| "Não consegui abrir as Mensagens salvas.".to_string())
}

async fn esperar_flood(segundos: u64, flag: &Arc<AtomicBool>) -> Result<(), String> {
    let total = segundos.clamp(1, 300) * 4;
    for _ in 0..total {
        if flag.load(Ordering::SeqCst) {
            return Err("CANCELADO".into());
        }
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    }
    Ok(())
}

async fn invocar_save_big(
    client: &Client,
    req: &tl::functions::upload::SaveBigFilePart,
    flag: &Arc<AtomicBool>,
) -> Result<(), String> {
    let mut tentativas = 0u32;
    loop {
        if flag.load(Ordering::SeqCst) {
            return Err("CANCELADO".into());
        }
        match client.invoke(req).await {
            Ok(true) => return Ok(()),
            Ok(false) => {
                return Err("O Telegram não armazenou esta parte. Tente retomar o envio.".into())
            }
            Err(InvocationError::Rpc(e)) if e.name == "FLOOD_WAIT" => {
                let seg = e.value.unwrap_or(5) as u64;
                esperar_flood(seg, flag).await?;
                tentativas += 1;
                if tentativas > 6 {
                    return Err(format!(
                        "O Telegram pediu para aguardar {seg}s (limite de envios). Tente retomar mais tarde."
                    ));
                }
            }
            Err(InvocationError::Rpc(e)) if e.code >= 500 && tentativas < 3 => {
                tentativas += 1;
                tokio::time::sleep(std::time::Duration::from_secs(2)).await;
            }
            Err(e) => return Err(format!("Falha ao enviar uma parte: {e}")),
        }
    }
}

async fn invocar_save_pequeno(
    client: &Client,
    req: &tl::functions::upload::SaveFilePart,
    flag: &Arc<AtomicBool>,
) -> Result<(), String> {
    let mut tentativas = 0u32;
    loop {
        if flag.load(Ordering::SeqCst) {
            return Err("CANCELADO".into());
        }
        match client.invoke(req).await {
            Ok(true) => return Ok(()),
            Ok(false) => {
                return Err("O Telegram não armazenou esta parte. Tente retomar o envio.".into())
            }
            Err(InvocationError::Rpc(e)) if e.name == "FLOOD_WAIT" => {
                let seg = e.value.unwrap_or(5) as u64;
                esperar_flood(seg, flag).await?;
                tentativas += 1;
                if tentativas > 6 {
                    return Err(format!(
                        "O Telegram pediu para aguardar {seg}s (limite de envios). Tente retomar mais tarde."
                    ));
                }
            }
            Err(InvocationError::Rpc(e)) if e.code >= 500 && tentativas < 3 => {
                tentativas += 1;
                tokio::time::sleep(std::time::Duration::from_secs(2)).await;
            }
            Err(e) => return Err(format!("Falha ao enviar uma parte: {e}")),
        }
    }
}

async fn enviar_para_telegram(
    client: &Client,
    p: &PedidoTransferencia,
    lista: &Arc<Mutex<Vec<ProgressoTransferencia>>>,
    flag: &Arc<AtomicBool>,
) -> Result<i32, String> {
    use std::io::{Read, Seek, SeekFrom};

    let tamanho = std::fs::metadata(&p.caminho_local)
        .map(|m| m.len())
        .map_err(|e| format!("Falha ao ler o arquivo de envio: {e}"))?;
    if tamanho == 0 {
        return Err("Arquivo vazio: nada para enviar.".into());
    }
    if tamanho > 4_000_000_000 {
        return Err("Este arquivo passa do limite de 4 GB por arquivo do Telegram.".into());
    }
    let total_parts = tamanho.div_ceil(TAMANHO_CHUNK as u64) as i32;
    let grande = tamanho > super::transferencia::LIMITE_ARQUIVO_GRANDE;
    let diario_path = caminho_diario(&p.pasta_dados, &p.chave);
    let mut diario = match DiarioEnvio::carregar(&diario_path) {
        Some(d) if d.tamanho == tamanho && d.total_parts == total_parts => d,
        _ => DiarioEnvio {
            file_id: id_arquivo_aleatorio(),
            total_parts,
            tamanho,
            partes: Vec::new(),
        },
    };
    let mut arquivo = std::fs::File::open(&p.caminho_local)
        .map_err(|e| format!("Falha ao abrir o arquivo de envio: {e}"))?;
    let mut md5 = md5::Context::new();
    let mut feito: u64 = diario
        .partes
        .iter()
        .map(|parte| {
            let inicio = *parte as u64 * TAMANHO_CHUNK as u64;
            (tamanho - inicio).min(TAMANHO_CHUNK as u64)
        })
        .sum();
    atualizar(lista, &p.id, |x| x.feito = feito);

    for parte in 0..total_parts {
        if flag.load(Ordering::SeqCst) {
            diario.salvar(&diario_path);
            return Err("CANCELADO".into());
        }
        let inicio = parte as u64 * TAMANHO_CHUNK as u64;
        let len = (tamanho - inicio).min(TAMANHO_CHUNK as u64) as usize;
        arquivo
            .seek(SeekFrom::Start(inicio))
            .map_err(|e| format!("Falha ao posicionar no arquivo: {e}"))?;
        let mut bytes = vec![0u8; len];
        arquivo
            .read_exact(&mut bytes)
            .map_err(|e| format!("Falha ao ler o arquivo: {e}"))?;
        let ja_enviada = diario.partes.contains(&parte);
        if grande {
            if !ja_enviada {
                let req = tl::functions::upload::SaveBigFilePart {
                    file_id: diario.file_id,
                    file_part: parte,
                    file_total_parts: total_parts,
                    bytes,
                };
                invocar_save_big(client, &req, flag).await?;
            }
        } else {
            // O MD5 cobre o arquivo inteiro; precisa ser calculado mesmo quando
            // a parte já estava no servidor (retomada de arquivo pequeno).
            md5.consume(&bytes);
            if !ja_enviada {
                let req = tl::functions::upload::SaveFilePart {
                    file_id: diario.file_id,
                    file_part: parte,
                    bytes,
                };
                invocar_save_pequeno(client, &req, flag).await?;
            }
        }
        if !ja_enviada {
            diario.partes.push(parte);
            diario.salvar(&diario_path);
            feito += len as u64;
            atualizar(lista, &p.id, |x| x.feito = feito);
        }
    }

    let uploaded = if grande {
        Uploaded::from_raw(
            tl::types::InputFileBig {
                id: diario.file_id,
                parts: total_parts,
                name: p.nome.clone(),
            }
            .into(),
        )
    } else {
        Uploaded::from_raw(
            tl::types::InputFile {
                id: diario.file_id,
                parts: total_parts,
                name: p.nome.clone(),
                md5_checksum: format!("{:x}", md5.finalize()),
            }
            .into(),
        )
    };
    let peer = peer_salvas(client).await?;
    let mensagem = InputMessage::new().document(uploaded);
    let enviada = enviar_mensagem_com_retry(client, peer, mensagem, flag).await?;
    DiarioEnvio::remover(&diario_path);
    Ok(enviada.id())
}

async fn enviar_mensagem_com_retry(
    client: &Client,
    peer: PeerRef,
    mensagem: InputMessage,
    flag: &Arc<AtomicBool>,
) -> Result<grammers_client::message::Message, String> {
    let mut tentativas = 0u32;
    loop {
        if flag.load(Ordering::SeqCst) {
            return Err("CANCELADO".into());
        }
        match client.send_message(peer, mensagem.clone()).await {
            Ok(m) => return Ok(m),
            Err(InvocationError::Rpc(e)) if e.name == "FLOOD_WAIT" => {
                let seg = e.value.unwrap_or(5) as u64;
                esperar_flood(seg, flag).await?;
                tentativas += 1;
                if tentativas > 6 {
                    return Err(format!(
                        "O Telegram pediu para aguardar {seg}s antes de publicar. Tente retomar."
                    ));
                }
            }
            Err(InvocationError::Rpc(e)) if e.code >= 500 && tentativas < 3 => {
                tentativas += 1;
                tokio::time::sleep(std::time::Duration::from_secs(2)).await;
            }
            Err(e) => return Err(format!("Falha ao publicar o arquivo: {e}")),
        }
    }
}

async fn baixar_do_telegram(
    client: &Client,
    p: &PedidoTransferencia,
    lista: &Arc<Mutex<Vec<ProgressoTransferencia>>>,
    flag: &Arc<AtomicBool>,
) -> Result<i32, String> {
    use std::io::Write;

    if p.msg_id <= 0 {
        return Err("Este arquivo ainda não tem mensagem no Telegram para baixar.".into());
    }
    let peer = peer_salvas(client).await?;
    let mensagens = client
        .get_messages_by_id(peer, &[p.msg_id])
        .await
        .map_err(|e| format!("Falha ao localizar a mensagem no Telegram: {e}"))?;
    let mensagem = mensagens.into_iter().flatten().next().ok_or_else(|| {
        "A mensagem não existe mais no Telegram (pode ter sido apagada).".to_string()
    })?;
    let media = mensagem
        .media()
        .ok_or_else(|| "A mensagem não tem mídia para baixar.".to_string())?;
    let total = media
        .size()
        .map(|s| s as u64)
        .filter(|s| *s > 0)
        .unwrap_or(p.total);
    if total > 0 {
        atualizar(lista, &p.id, |x| x.total = total);
    }

    let parcial = caminho_parcial(&p.caminho_local);
    if let Some(pai) = parcial.parent() {
        let _ = std::fs::create_dir_all(pai);
    }
    let mut inicio = std::fs::metadata(&parcial).map(|m| m.len()).unwrap_or(0);
    if total > 0 && inicio > total {
        // Parcial inválido (maior que o arquivo): recomeça do zero.
        let _ = std::fs::remove_file(&parcial);
        inicio = 0;
    }
    // O iterador só aceita pular chunks inteiros: alinha para baixo e corta
    // o excesso do .part antes de continuar.
    let inicio = inicio / TAMANHO_CHUNK as u64 * TAMANHO_CHUNK as u64;
    if parcial.exists() {
        if let Ok(f) = std::fs::OpenOptions::new().write(true).open(&parcial) {
            let _ = f.set_len(inicio);
        }
    }
    let mut saida = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&parcial)
        .map_err(|e| format!("Falha ao abrir o arquivo parcial: {e}"))?;
    atualizar(lista, &p.id, |x| x.feito = inicio);

    let mut iter = client.iter_download(&media);
    if inicio > 0 {
        iter = iter.skip_chunks((inicio / TAMANHO_CHUNK as u64) as i32);
    }
    let mut feito = inicio;
    loop {
        if flag.load(Ordering::SeqCst) {
            return Err("CANCELADO".into());
        }
        match iter.next().await {
            Ok(Some(chunk)) => {
                saida
                    .write_all(&chunk)
                    .map_err(|e| format!("Falha ao gravar o download: {e}"))?;
                feito += chunk.len() as u64;
                atualizar(lista, &p.id, |x| x.feito = feito.min(x.total.max(feito)));
            }
            Ok(None) => break,
            Err(InvocationError::Rpc(e)) if e.name == "FLOOD_WAIT" => {
                let seg = e.value.unwrap_or(5) as u64;
                esperar_flood(seg, flag).await?;
            }
            Err(e) => return Err(format!("Falha no download: {e}")),
        }
    }
    saida.flush().ok();
    drop(saida);
    std::fs::rename(&parcial, &p.caminho_local)
        .map_err(|e| format!("Falha ao concluir o download: {e}"))?;
    Ok(p.msg_id)
}

/// Traduz nomes de erro RPC do Telegram para mensagens claras em PT-BR.
fn traduzir_erro(msg: &str) -> String {
    let mapa: &[(&str, &str)] = &[
        (
            "PHONE_CODE_INVALID",
            "Código incorreto. Confira os números e tente de novo.",
        ),
        ("PHONE_CODE_EXPIRED", "Código expirou. Peça outro código."),
        (
            "PHONE_CODE_EMPTY",
            "Digite o código que chegou no Telegram.",
        ),
        (
            "PASSWORD_HASH_INVALID",
            "Senha de verificação em duas etapas incorreta.",
        ),
        ("PASSWORD_EMPTY", "Digite a senha 2FA."),
        (
            "API_ID_INVALID",
            "api_id inválido. Confira em my.telegram.org (Apps).",
        ),
        (
            "API_HASH_INVALID",
            "api_hash inválido. Confira em my.telegram.org (Apps).",
        ),
        (
            "PHONE_NUMBER_INVALID",
            "Número de telefone inválido. Digite com DDD, ex.: +55 00 00000-0000.",
        ),
        (
            "PHONE_NUMBER_UNOCCUPIED",
            "Este número não tem conta no Telegram.",
        ),
        (
            "PHONE_NUMBER_BANNED",
            "Esse número está banido pelo Telegram.",
        ),
        (
            "SESSION_PASSWORD_NEEDED",
            "Esta conta tem senha de duas etapas.",
        ),
        ("TOKEN_EXPIRED", "O QR Code expirou. Gere um novo."),
        (
            "AUTH_TOKEN_INVALID",
            "Token de sessão inválido — faça login de novo.",
        ),
        (
            "AUTH_KEY_UNREGISTERED",
            "Sessão expirada — faça login de novo.",
        ),
        ("USER_DEACTIVATED", "Esta conta foi desativada."),
    ];
    for (chave, texto) in mapa {
        if msg.contains(chave) {
            return texto.to_string();
        }
    }
    if msg.contains("FLOOD_WAIT") {
        let seg = msg
            .split("(value:")
            .nth(1)
            .map(|s| s.trim_end_matches([')', ' ']))
            .filter(|s| !s.is_empty())
            .unwrap_or("alguns");
        return format!("Muitas tentativas. Aguarde {seg} segundos.");
    }
    format!("Erro do Telegram: {}", msg.trim())
}
