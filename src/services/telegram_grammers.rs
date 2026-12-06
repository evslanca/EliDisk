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

use std::io;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::Mutex;

use base64::Engine as _;
use grammers_client::client::{LoginToken, PasswordToken};
use grammers_client::{Client, InvocationError, SenderPool, SignInError};
use grammers_session::types::{DcOption, PeerId, PeerInfo, UpdateState, UpdatesState};
use grammers_session::{BoxFuture, Session, SessionData};
use grammers_tl_types as tl;
use serde_json::{json, Value};

use super::telegram::{Conversa, EstadoLogin, TelegramService};

// ---------------------------------------------------------------------------
// Persistência de sessão própria (substitui o SqliteSession/libsql)
// ---------------------------------------------------------------------------

struct SessaoArquivo {
    dados: Mutex<SessionData>,
    caminho: PathBuf,
}

impl SessaoArquivo {
    fn carregar(caminho: &Path) -> Self {
        let mut dados = SessionData::default();
        if let Ok(txt) = std::fs::read_to_string(caminho) {
            if let Ok(v) = serde_json::from_str::<Value>(&txt) {
                if let Some(dc) = v.get("home_dc").and_then(Value::as_i64) {
                    dados.home_dc = dc as i32;
                }
                if let Some(arr) = v.get("dc_options").and_then(Value::as_array) {
                    for item in arr {
                        let id = item.get("id").and_then(Value::as_i64).unwrap_or(0) as i32;
                        let ipv4 = item
                            .get("ipv4")
                            .and_then(Value::as_str)
                            .and_then(|s| std::net::SocketAddrV4::from_str(s).ok());
                        let ipv6 = item
                            .get("ipv6")
                            .and_then(Value::as_str)
                            .and_then(|s| std::net::SocketAddrV6::from_str(s).ok());
                        if id == 0 || ipv4.is_none() {
                            continue;
                        }
                        let auth_key = item
                            .get("auth_key")
                            .and_then(Value::as_str)
                            .and_then(|s| base64::engine::general_purpose::STANDARD.decode(s).ok())
                            .and_then(|b| <[u8; 256]>::try_from(b.as_slice()).ok());
                        dados.dc_options.insert(
                            id,
                            DcOption {
                                id,
                                ipv4: ipv4.unwrap(),
                                ipv6: ipv6.unwrap_or_else(|| {
                                    std::net::SocketAddrV6::from_str("[::1]:443").unwrap()
                                }),
                                auth_key,
                            },
                        );
                    }
                }
            }
        }
        Self {
            dados: Mutex::new(dados),
            caminho: caminho.to_path_buf(),
        }
    }

    fn persistir(&self) {
        let dados = match self.dados.lock() {
            Ok(d) => d,
            Err(_) => return,
        };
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
        let tmp = self.caminho.with_extension("tmp");
        if std::fs::write(&tmp, txt).is_ok() {
            let _ = std::fs::rename(&tmp, &self.caminho);
        }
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
            self.persistir();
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
            self.persistir();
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
                    dados.updates_state.channels.push(grammers_session::types::ChannelState { id, pts });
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
    client: Option<Client>,
    estado: EstadoLogin,
    telefone: String,
    login_token: Option<LoginToken>,
    password_token: Option<PasswordToken>,
    qr_token: Vec<u8>,
}

impl TelegramGrammers {
    pub fn novo(api_id: i32, api_hash: String, session_path: PathBuf) -> Self {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime tokio do adapter MTProto");
        Self {
            api_id,
            api_hash,
            session_path,
            runtime,
            client: None,
            estado: EstadoLogin::Desconectado,
            telefone: String::new(),
            login_token: None,
            password_token: None,
            qr_token: Vec::new(),
        }
    }

    fn garantir_cliente(&mut self) -> Result<Client, String> {
        if let Some(c) = &self.client {
            return Ok(c.clone());
        }
        if let Some(pai) = self.session_path.parent() {
            let _ = std::fs::create_dir_all(pai);
        }
        let session = std::sync::Arc::new(SessaoArquivo::carregar(&self.session_path));
        let pool = SenderPool::new(session.clone(), self.api_id);
        let client = Client::new(pool.handle.clone());
        let SenderPool { runner, updates, .. } = pool;
        let mut updates_rx = updates;
        self.runtime.spawn(runner.run());
        self.runtime.spawn(async move {
            while updates_rx.recv().await.is_some() {
                // Drena updates para o canal não travar o runner (itens de sync vêm depois).
            }
        });
        self.client = Some(client.clone());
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
            return Err("Informe o telefone no formato internacional, ex.: +5511999999999".to_string());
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
        match self.runtime.block_on(client.check_password(pt, senha_bytes)) {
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
            Err(SignInError::SignUpRequired) => Err("Cadastro necessário no app oficial.".to_string()),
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
        if let Ok(client) = self.garantir_cliente() {
            let _ = self.runtime.block_on(client.sign_out());
            client.disconnect();
        }
        self.client = None;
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

    fn usuario_texto(&self) -> String {
        if self.telefone.is_empty() {
            "Conectado (MTProto)".to_string()
        } else {
            format!("{} (MTProto)", self.telefone)
        }
    }
}

/// Traduz nomes de erro RPC do Telegram para mensagens claras em PT-BR.
fn traduzir_erro(msg: &str) -> String {
    let mapa: &[(&str, &str)] = &[
        ("PHONE_CODE_INVALID", "Código incorreto. Confira os números e tente de novo."),
        ("PHONE_CODE_EXPIRED", "Código expirou. Peça outro código."),
        ("PHONE_CODE_EMPTY", "Digite o código que chegou no Telegram."),
        ("PASSWORD_HASH_INVALID", "Senha de verificação em duas etapas incorreta."),
        ("PASSWORD_EMPTY", "Digite a senha 2FA."),
        ("API_ID_INVALID", "api_id inválido. Confira em my.telegram.org (Apps)."),
        ("API_HASH_INVALID", "api_hash inválido. Confira em my.telegram.org (Apps)."),
        ("PHONE_NUMBER_INVALID", "Número de telefone inválido. Digite com DDD, ex.: +55 00 00000-0000."),
        ("PHONE_NUMBER_UNOCCUPIED", "Este número não tem conta no Telegram."),
        ("PHONE_NUMBER_BANNED", "Esse número está banido pelo Telegram."),
        ("SESSION_PASSWORD_NEEDED", "Esta conta tem senha de duas etapas."),
        ("TOKEN_EXPIRED", "O QR Code expirou. Gere um novo."),
        ("AUTH_TOKEN_INVALID", "Token de sessão inválido — faça login de novo."),
        ("AUTH_KEY_UNREGISTERED", "Sessão expirada — faça login de novo."),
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
