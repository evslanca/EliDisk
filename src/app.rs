//! Backend do EliDisk: implementa o contrato da UI original e os recursos
//! extras (multi-conta, clonagem, bots, Google Drive, arquivos, categorias,
//! busca inteligente, registro inteligente, diagnóstico e MCP).

use std::path::Path;
use std::process::Command;
use std::sync::{Arc, Mutex};

use base64::Engine as _;
use serde_json::{json, Value};

use crate::domain::config::ConversaSync;
use crate::domain::models::{BotConfig, ContaTelegram};
use crate::domain::{agora_ms, caminho_pai, normalizar_caminho_virtual, pasta_dados_padrao, Config};
use crate::infra::store::IndexStore;
use crate::services::clone::CloneJob;
use crate::services::mount::{
    comando_oculto, letras_livres, rclone_disponivel, ModoMontagem, Montador,
};
use crate::services::registro::Registro;
use crate::services::telegram::{EstadoLogin, TelegramMock, TelegramService};
use crate::services::telegram_grammers::TelegramGrammers;
use crate::services::webdav::{WebDavServer, WebDavState};
use crate::services::{bots, diagnostico, drive, sync, winfsp};

const TG_URL: &str = "https://telegram.org";

#[derive(Clone)]
struct Atividade {
    tipo: String,
    nome: String,
    feito: u64,
    total: u64,
    expira_ms: u64,
}

pub struct Backend {
    pub config: Config,
    pub store: Arc<Mutex<IndexStore>>,
    pub telegram: Box<dyn TelegramService>,
    pub montador: Montador,
    pub dav: Option<WebDavServer>,
    pub clone: Option<CloneJob>,
    pub registro: Registro,

    qr_data_url: Option<String>,
    qr_iniciado_ms: u64,
    letras_cache: Vec<String>,
    letras_ms: u64,
    sync_rodando: bool,
    sync_inicio_ms: u64,
    sync_ultimo_ms: u64,
    ultima_sync_auto_ms: u64,
    /// Sincronização inicial agendada (20s após o login, como o original).
    sync_inicial_ms: u64,
    /// Busca de mudanças a cada 60s.
    ultima_busca_ms: u64,
    /// Verificação das pastas/canais a cada 2min.
    ultima_pastas_ms: u64,
    /// Backup do índice 30s depois de uma sincronização.
    backup_em_ms: u64,
    previas_bytes: u64,
    previas_arquivos: u64,
    previas_ms: u64,
    miniaturas_feitos: u64,
    sem_rede: bool,
    reconectando: bool,
    reconectar_em_ms: u64,
    winfsp_ok: bool,
    winfsp_ms: u64,
    rclone_ok: bool,
    clipboard: Vec<String>,
    /// Última escolha do seletor de arquivos (para retentar após resolver conflito sem reabrir o diálogo).
    ultimo_import_lote: Vec<std::path::PathBuf>,
    atividade: Vec<Atividade>,
}

impl Backend {
    pub fn novo() -> Self {
        let padrao = pasta_dados_padrao();
        let config = Config::carregar(&padrao.to_string_lossy());
        let store = IndexStore::carregar(&config.pasta_dados);
        let mut registro = Registro::novo(&config.pasta_dados);
        let reconectando = config.sessao_salva && !config.telefone.trim().is_empty();
        registro.info(
            "app",
            format!(
                "EliDisk v{} iniciado — dados em {}",
                env!("CARGO_PKG_VERSION"),
                config.pasta_dados
            ),
        );
        if reconectando {
            registro.info("telegram", "Sessão salva encontrada: reconectando automaticamente...");
        }
        let mut b = Self {
            config,
            store: Arc::new(Mutex::new(store)),
            telegram: Box::new(TelegramMock::default()),
            montador: Montador::default(),
            dav: None,
            clone: None,
            registro,
            qr_data_url: None,
            qr_iniciado_ms: 0,
            letras_cache: Vec::new(),
            letras_ms: 0,
            sync_rodando: false,
            sync_inicio_ms: 0,
            sync_ultimo_ms: 0,
            ultima_sync_auto_ms: 0,
            sync_inicial_ms: 0,
            ultima_busca_ms: 0,
            ultima_pastas_ms: 0,
            backup_em_ms: 0,
            previas_bytes: 0,
            previas_arquivos: 0,
            previas_ms: 0,
            miniaturas_feitos: 0,
            sem_rede: false,
            reconectando,
            reconectar_em_ms: if reconectando { agora_ms() + 1500 } else { 0 },
            winfsp_ok: winfsp::instalado(),
            winfsp_ms: agora_ms(),
            rclone_ok: rclone_disponivel(""),
            clipboard: Vec::new(),
            ultimo_import_lote: Vec::new(),
            atividade: Vec::new(),
        };
        b.atualizar_letras();
        b.registro.info(
            "montagem",
            if b.winfsp_ok {
                "WinFsp detectado: modo completo disponível."
            } else {
                "WinFsp ausente: a unidade usará o modo nativo (limite de 50 MB) até instalar."
            },
        );
        if b.config.contas.is_empty() && !b.config.telefone.trim().is_empty() {
            b.garantir_conta_legada();
        }
        b.atualizar_servico_telegram();
        b
    }

    // ---------- utilidades ----------

    pub fn log(&mut self, nivel: &str, area: &str, msg: impl Into<String>) {
        self.registro.add(nivel, area, msg);
    }

    fn garantir_conta_legada(&mut self) {
        let conta = ContaTelegram {
            id: crate::domain::novo_id("conta"),
            nome: "Minha conta".into(),
            telefone: self.config.telefone.clone(),
            api_id: self.config.api_id.clone(),
            api_hash: self.config.api_hash.clone(),
            criada_ms: agora_ms(),
            sessao_salva: self.config.sessao_salva,
            ultimo_uso_ms: agora_ms(),
        };
        self.config.conta_ativa = conta.id.clone();
        self.config.contas.push(conta);
        self.config.salvar();
    }

    fn conta_ativa(&self) -> Option<&ContaTelegram> {
        self.config.contas.iter().find(|c| c.id == self.config.conta_ativa)
    }

    fn atualizar_conta_ativa(&mut self) {
        let telefone = self.config.telefone.clone();
        let salva = self.config.sessao_salva;
        if let Some(c) = self.config.contas.iter_mut().find(|c| c.id == self.config.conta_ativa) {
            c.telefone = telefone;
            c.sessao_salva = salva;
            c.ultimo_uso_ms = agora_ms();
        }
    }

    fn atualizar_letras(&mut self) {
        self.letras_cache = letras_livres().iter().map(|c| c.to_string()).collect();
        self.letras_ms = agora_ms();
    }

    fn conectado(&self) -> bool {
        self.telegram.estado().conectado()
    }

    fn status(&self) -> &'static str {
        if self.reconectando {
            return "reconectando";
        }
        match self.telegram.estado() {
            EstadoLogin::Desconectado => {
                if self.sem_rede {
                    "reconectando"
                } else {
                    "desconectado"
                }
            }
            EstadoLogin::AguardandoQr => "aguardando-qr",
            EstadoLogin::AguardandoCodigo => "aguardando-codigo",
            EstadoLogin::AguardandoSenha => "aguardando-senha",
            EstadoLogin::Conectado => {
                if self.montador.montado() {
                    "montado"
                } else {
                    "conectado"
                }
            }
        }
    }

    fn medir_previas(&mut self) {
        let cache = Path::new(&self.config.pasta_dados).join("cache");
        let (mut bytes, mut arquivos) = (0u64, 0u64);
        fn andar(p: &Path, bytes: &mut u64, arquivos: &mut u64) {
            if let Ok(rd) = std::fs::read_dir(p) {
                for e in rd.flatten() {
                    let c = e.path();
                    if c.is_dir() {
                        andar(&c, bytes, arquivos);
                    } else if let Ok(m) = e.metadata() {
                        *bytes += m.len();
                        *arquivos += 1;
                    }
                }
            }
        }
        andar(&cache, &mut bytes, &mut arquivos);
        self.previas_bytes = bytes;
        self.previas_arquivos = arquivos;
        self.previas_ms = agora_ms();
    }

    // ---------- estado enviado à UI ----------

    pub fn estado_json(&self) -> Value {
        let conectado = self.conectado();
        let store = self.store.lock().unwrap();
        let arquivos: Vec<_> = store.arquivos.iter().filter(|a| !a.lixeira).collect();
        let bytes: u64 = arquivos.iter().map(|a| a.tamanho).sum();
        let mounted = if self.montador.montado() {
            json!({
                "letter": self.montador.letra,
                "mode": self.montador.modo.chave()
            })
        } else {
            Value::Null
        };

        let pastas_sync: Vec<Value> = store
            .pastas
            .iter()
            .filter(|p| p.caminho.matches('/').count() == 1)
            .map(|p| {
                let prefixo = format!("{}/", p.caminho);
                let qtd = store
                    .arquivos
                    .iter()
                    .filter(|a| !a.lixeira && a.caminho.starts_with(&prefixo))
                    .count();
                let nome = p.caminho.trim_start_matches('/');
                json!({
                    "path": &p.caminho,
                    "title": nome,
                    "apagado": false,
                    "off": false,
                    "arquivos": qtd,
                    "chave": &p.caminho,
                })
            })
            .collect();

        let marcadas = self.config.conversas_sync.iter().filter(|c| c.on).count();
        let agora = agora_ms();
        let atividades: Vec<Value> = self
            .atividade
            .iter()
            .filter(|a| a.expira_ms > agora)
            .map(|a| {
                json!({
                    "type": a.tipo,
                    "name": a.nome,
                    "done": a.feito,
                    "total": a.total,
                })
            })
            .collect();

        let progresso = if self.sync_rodando {
            let passado = agora.saturating_sub(self.sync_inicio_ms) / 1000;
            json!({
                "conversa": "Mensagens salvas",
                "vistos": (passado * 37).min(500),
                "novos": (passado * 3).min(40),
            })
        } else {
            Value::Null
        };

        let total_m = arquivos.len() as u64;
        let miniaturas = json!({
            "ligado": self.config.miniaturas_auto,
            "total": if self.montador.montado() { total_m } else { 0 },
            "feitos": self.miniaturas_feitos.min(total_m),
            "rodando": self.montador.montado() && self.config.miniaturas_auto && self.miniaturas_feitos < total_m,
            "ativo": self.montador.montado() && self.config.miniaturas_auto,
        });

        let contas: Vec<Value> = self
            .config
            .contas
            .iter()
            .map(|c| {
                json!({
                    "id": c.id,
                    "nome": c.nome,
                    "telefone": c.telefone,
                    "ativa": c.id == self.config.conta_ativa,
                    "sessaoSalva": c.sessao_salva,
                    "ultimoUso": c.ultimo_uso_ms,
                    "apiId": c.api_id,
                    "temApiHash": !c.api_hash.is_empty(),
                })
            })
            .collect();

        let bots_json: Vec<Value> = self
            .config
            .bots
            .iter()
            .map(|b| {
                json!({
                    "id": b.id,
                    "nome": b.nome,
                    "username": b.username,
                    "tokenMascarado": bots::token_mascarado(&b.token),
                    "comandos": b.comandos,
                    "ativo": b.ativo,
                    "ultimoTeste": b.ultimo_teste_ms,
                    "ultimoOk": b.ultimo_ok,
                    "ultimoErro": b.ultimo_erro,
                    "chatPadrao": b.chat_padrao,
                })
            })
            .collect();

        let log = self.registro.linhas_ultimas(180, &self.config.log_nivel);

        // Avisos estruturados para o sininho da interface (erros e avisos recentes).
        let avisos: Vec<Value> = self
            .registro
            .itens
            .iter()
            .rev()
            .filter(|i| i.nivel == "erro" || i.nivel == "aviso")
            .take(40)
            .map(|i| {
                json!({
                    "quando": i.quando_ms,
                    "nivel": i.nivel,
                    "area": i.area,
                    "mensagem": i.mensagem,
                })
            })
            .collect();

        json!({
            "status": self.status(),
            "user": if conectado {
                json!({
                    "name": self.conta_ativa().map(|c| c.nome.clone()).unwrap_or_else(|| "Conta EliDisk".into()),
                    "phone": self.telegram.telefone(),
                })
            } else {
                Value::Null
            },
            "hasApi": true,
            "qr": self.qr_data_url.as_ref().map(|u| json!({ "dataUrl": u })),
            "mounted": mounted,
            "freeLetters": &self.letras_cache,
            "letter": self.config.letra,
            "stats": {
                "files": arquivos.len(),
                "dirs": store.pastas.len(),
                "bytes": bytes,
            },
            "winfsp": self.winfsp_ok,
            "channel": { "title": "EliDisk" },
            "miniaturas": miniaturas,
            "previas": { "bytes": self.previas_bytes, "arquivos": self.previas_arquivos },
            "activity": atividades,
            "log": log,
            "sync": {
                "rodando": self.sync_rodando,
                "progresso": progresso,
                "ultimo": self.sync_ultimo_ms,
                "marcadas": marcadas,
                "auto": self.config.sync_auto,
                "pastas": pastas_sync,
            },
            "semRede": self.sem_rede,
            "contas": contas,
            "contaAtiva": self.config.conta_ativa,
            "bots": bots_json,
            "clone": self.clone.as_ref().map(|c| c.json()),
            "drive": {
                "configurado": !self.config.drive_remote.trim().is_empty(),
                "remote": self.config.drive_remote,
                "pasta": self.config.drive_pasta,
                "rcloneOk": self.rclone_ok,
            },
            "categorias": &self.config.categorias,
            "clipboard": self.clipboard.len(),
            "mcp": {
                "ativo": self.config.mcp_ativo,
                "comando": std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default(),
                "args": ["--mcp"],
                "ferramentas": 26,
            },
            "registro": {
                "erros": self.registro.itens.iter().filter(|i| i.nivel == "erro").count(),
                "avisos": self.registro.itens.iter().filter(|i| i.nivel == "aviso").count(),
            },
            "avisos": avisos,
            "versao": env!("CARGO_PKG_VERSION"),
        })
    }

    // ---------- ciclo de vida ----------

    pub fn tick(&mut self) {
        let agora = agora_ms();
        if agora.saturating_sub(self.letras_ms) > 5_000 {
            self.atualizar_letras();
        }
        if agora.saturating_sub(self.winfsp_ms) > 8_000 {
            self.winfsp_ok = winfsp::instalado();
            self.rclone_ok = rclone_disponivel(&self.config.rclone_path);
            self.winfsp_ms = agora;
        }
        if agora.saturating_sub(self.previas_ms) > 5_000 {
            self.medir_previas();
        }

        // Reconexão automática (sessão salva).
        if self.reconectando && agora >= self.reconectar_em_ms {
            self.reconectando = false;
            let telefone = self.config.telefone.clone();
            self.telegram.restaurar_sessao(&telefone);
            if self.conectado() {
                self.log("ok", "telegram", "Sessão restaurada automaticamente.");
                self.ao_entrar();
            } else {
                self.log("aviso", "telegram", "Sessão salva não retomada (expirada ou sem rede) — faça login para reconectar.");
            }
        }

        // QR: sonda a cada ~2,5s (mock conecta sozinho; real aguarda o scan).
        if self.telegram.estado() == &EstadoLogin::AguardandoQr
            && self.qr_iniciado_ms > 0
            && agora.saturating_sub(self.qr_iniciado_ms) > 2_500
        {
            match self.telegram.confirmar_qr() {
                Ok(()) => {
                    self.qr_iniciado_ms = 0;
                    self.qr_data_url = None;
                    if self.telegram.real() {
                        self.log("ok", "telegram", "QR Code lido — conectado via MTProto.");
                    } else {
                        self.log("ok", "telegram", "QR Code lido (demonstração) — conectado.");
                    }
                    self.ao_entrar();
                }
                Err(_) if self.telegram.estado() != &EstadoLogin::AguardandoQr => {
                    // Expirou/cancelado no adapter: limpa para gerar outro.
                    self.qr_iniciado_ms = 0;
                    self.qr_data_url = None;
                }
                Err(_) => {
                    self.qr_iniciado_ms = agora;
                }
            }
        }

        // Sincronização em andamento.
        if self.sync_rodando && agora.saturating_sub(self.sync_inicio_ms) > 4_000 {
            self.sync_rodando = false;
            self.sync_ultimo_ms = agora;
            self.log("ok", "sync", "Sincronização concluída (modo demonstração).");
            self.atividade.push(Atividade {
                tipo: "Sync".into(),
                nome: "Sincronização concluída".into(),
                feito: 100,
                total: 100,
                expira_ms: agora + 15_000,
            });
            // O original agenda um backup do índice 30s após as mudanças.
            self.backup_em_ms = agora + 30_000;
        }

        if self.conectado() {
            // Sincronização inicial 20s após o login (paridade com o original).
            if self.sync_inicial_ms > 0 && agora >= self.sync_inicial_ms && !self.sync_rodando {
                self.sync_inicial_ms = 0;
                self.ultima_sync_auto_ms = agora;
                self.iniciar_sync("inicial");
            }

            // Busca de mudanças a cada 60s nas pastas locais configuradas.
            if agora.saturating_sub(self.ultima_busca_ms) > 60_000 {
                self.ultima_busca_ms = agora;
                let pastas: Vec<_> = self
                    .config
                    .pastas_sync
                    .iter()
                    .filter(|p| p.habilitada)
                    .cloned()
                    .collect();
                if !pastas.is_empty() {
                    let mut mudancas = 0usize;
                    if let Ok(store) = self.store.lock() {
                        for pasta in &pastas {
                            mudancas += sync::buscar_mudancas(pasta, &store).len();
                        }
                    }
                    if mudancas > 0 {
                        self.log(
                            "info",
                            "sync",
                            format!("Busca automática (60s): {mudancas} mudança(s) encontrada(s)."),
                        );
                    }
                }
            }

            // Verificação das pastas/canais a cada 2min.
            if agora.saturating_sub(self.ultima_pastas_ms) > 2 * 60 * 1000 {
                self.ultima_pastas_ms = agora;
                let faltando: Vec<String> = match self.store.lock() {
                    Ok(store) => self
                        .config
                        .pastas_sync
                        .iter()
                        .filter(|p| p.habilitada && !store.existe_pasta(&p.destino_virtual))
                        .map(|p| p.destino_virtual.clone())
                        .collect(),
                    Err(_) => Vec::new(),
                };
                if !faltando.is_empty() {
                    self.log(
                        "aviso",
                        "sync",
                        format!("Pastas de destino ausentes: {}.", faltando.join(", ")),
                    );
                }
            }

            // Backup do índice 30s após uma sincronização.
            if self.backup_em_ms > 0 && agora >= self.backup_em_ms {
                self.backup_em_ms = 0;
                if let Ok(store) = self.store.lock() {
                    store.salvar(&self.config.pasta_dados);
                }
                let backup = Path::new(&self.config.pasta_dados).join("backup");
                let _ = std::fs::create_dir_all(&backup);
                let nome = format!("index-{}.json", chrono::Local::now().format("%Y%m%d-%H%M%S"));
                let _ = std::fs::copy(
                    IndexStore::caminho_indice(&self.config.pasta_dados),
                    backup.join(nome),
                );
                self.log("ok", "sync", "Backup automático do índice salvo (30s após mudanças).");
            }

            // Sincronização automática (15 min).
            if self.config.sync_auto
                && !self.sync_rodando
                && self.ultima_sync_auto_ms > 0
                && agora.saturating_sub(self.ultima_sync_auto_ms) > 15 * 60 * 1000
            {
                self.ultima_sync_auto_ms = agora;
                self.iniciar_sync("automática");
            }
        }

        // Clonagem em andamento.
        let fim_clone = {
            let job = self.clone.as_mut();
            match job {
                Some(j) => {
                    let terminou = j.tick();
                    if terminou {
                        Some((
                            j.destino.clone(),
                            j.tipo.clone(),
                            j.total,
                            j.status == "concluido",
                            j.feitos,
                        ))
                    } else {
                        None
                    }
                }
                None => None,
            }
        };
        if let Some((destino, tipo, total, ok, feitos)) = fim_clone {
            self.atividade.push(Atividade {
                tipo: "Clone".into(),
                nome: format!("Clonagem {tipo}: {destino}"),
                feito: feitos,
                total,
                expira_ms: agora + 20_000,
            });
            self.log(
                if ok { "ok" } else { "aviso" },
                "clone",
                format!("Clonagem de {tipo} para \"{destino}\" terminou: {feitos}/{total}."),
            );
            if ok {
                let mut store = self.store.lock().unwrap();
                let base = normalizar_caminho_virtual(&destino);
                store.criar_pasta(&base);
                store.salvar(&self.config.pasta_dados);
            }
        }

        // Miniaturas (simulação visual do progresso).
        if self.montador.montado() && self.config.miniaturas_auto {
            let total = self.store.lock().map(|s| s.arquivos.iter().filter(|a| !a.lixeira).count()).unwrap_or(0) as u64;
            if self.miniaturas_feitos < total {
                self.miniaturas_feitos = (self.miniaturas_feitos + 3).min(total);
            }
        } else {
            self.miniaturas_feitos = 0;
        }

        self.atividade.retain(|a| a.expira_ms > agora);
    }

    fn iniciar_sync(&mut self, origem: &str) {
        self.sync_rodando = true;
        self.sync_inicio_ms = agora_ms();
        self.log("sync", "sync", format!("Sincronização {origem} iniciada."));
    }

    fn ao_entrar(&mut self) {
        self.config.telefone = self.telegram.telefone().to_string();
        self.config.sessao_salva = true;
        if self.config.contas.is_empty() {
            self.garantir_conta_legada();
        } else {
            self.atualizar_conta_ativa();
        }
        self.config.salvar();
        // Relógios do original: sync inicial em 20s, busca a cada 60s,
        // verificação de pastas a cada 2min e sync automática a cada 15min.
        let agora = agora_ms();
        self.sync_inicial_ms = agora + 20_000;
        self.ultima_busca_ms = agora;
        self.ultima_pastas_ms = agora;
        self.ultima_sync_auto_ms = agora;
        self.log(
            "ok",
            "telegram",
            if self.telegram.real() {
                "Conectado ao Telegram (MTProto)."
            } else {
                "Conectado ao Telegram (modo demonstração)."
            },
        );
        if !self.config.montar_auto {
            self.log("info", "montagem", "Montagem automática desligada nas Opções.");
            return;
        }
        // Primeira montagem sem WinFsp: instala sozinho uma vez (como o original).
        if !self.winfsp_ok && !self.config.winfsp_perguntado {
            self.config.winfsp_perguntado = true;
            self.config.salvar();
            self.log("info", "montagem", "Primeira montagem: instalando o WinFsp automaticamente...");
            match winfsp::instalar() {
                Ok(()) => {
                    self.winfsp_ok = winfsp::instalado();
                    self.log("ok", "montagem", "WinFsp instalado na primeira montagem.");
                }
                Err(e) => self.log("aviso", "montagem", format!("WinFsp não instalado: {e}")),
            }
        }
        if !self.winfsp_ok {
            self.log(
                "aviso",
                "montagem",
                "WinFsp ausente: tentando o WebDAV nativo do Windows (limite de 50 MB por arquivo).",
            );
        }
        let letra = self.config.letra.clone();
        if let Err(e) = self.montar_interno(&letra) {
            self.log("erro", "montagem", format!("Falha na montagem automática: {e}"));
        }
    }

    /// Há transferência/sincronização/clonagem em andamento? (aviso ao sair)
    pub fn ocupado(&self) -> bool {
        let clonando = self
            .clone
            .as_ref()
            .map(|j| j.status == "rodando")
            .unwrap_or(false);
        if clonando || self.sync_rodando {
            return true;
        }
        let agora = agora_ms();
        self.atividade.iter().any(|a| {
            a.expira_ms > agora
                && matches!(
                    a.tipo.as_str(),
                    "enviando" | "recebendo" | "Sync" | "Clone" | "Drive"
                )
        })
    }

    pub fn shutdown(&mut self) {
        self.montador.desmontar();
        if let Some(mut s) = self.dav.take() {
            s.parar();
        }
        self.config.salvar();
        if let Ok(store) = self.store.lock() {
            store.salvar(&self.config.pasta_dados);
        }
        self.log("info", "app", "EliDisk encerrado.");
    }

    // ---------- comandos ----------

    pub fn executar(&mut self, cmd: &str, args: &[Value]) -> Result<Value, String> {
        let a0 = args.first();
        match cmd {
            "estado" => Ok(self.estado_json()),
            "logJs" => {
                let m = a0.and_then(|v| v.as_str()).unwrap_or("");
                if !m.is_empty() {
                    self.log("info", "app", format!("JS: {m}"));
                }
                Ok(json!(true))
            }

            "enviarCodigo" => {
                let bruto = a0.and_then(|v| v.as_str()).unwrap_or("");
                let telefone = normalizar_telefone(bruto)
                    .ok_or_else(|| "Número de telefone inválido. Digite com DDD, ex.: +55 00 00000-0000".to_string())?;
                self.telegram.iniciar_codigo(&telefone)?;
                self.config.telefone = telefone.clone();
                self.config.salvar();
                self.log(
                    "info",
                    "telegram",
                    if self.telegram.real() {
                        format!("Código de login solicitado via MTProto para {telefone}.")
                    } else {
                        format!("Código de login solicitado para {telefone} (demonstração).")
                    },
                );
                Ok(json!({ "viaApp": true }))
            }

            "entrar" => {
                let codigo = a0.and_then(|v| v.as_str()).unwrap_or("");
                self.telegram.confirmar_codigo(codigo)?;
                if self.telegram.estado() == &EstadoLogin::AguardandoSenha {
                    self.log("info", "telegram", "Conta com verificação em duas etapas: aguardando senha.");
                    return Ok(json!({ "needPassword": true }));
                }
                self.ao_entrar();
                Ok(json!({ "needPassword": false }))
            }

            "senha" => {
                let senha = a0.and_then(|v| v.as_str()).unwrap_or("");
                self.telegram.confirmar_senha(senha)?;
                self.ao_entrar();
                Ok(json!(true))
            }

            "qrIniciar" => {
                let token = self.telegram.iniciar_qr()?;
                self.qr_data_url = gerar_qr_data_url(&token);
                self.qr_iniciado_ms = agora_ms();
                self.log(
                    "info",
                    "telegram",
                    if self.telegram.real() {
                        "QR Code gerado via MTProto — escaneie com o celular para conectar."
                    } else {
                        "QR Code gerado (demonstração: conecta sozinho em alguns segundos)."
                    },
                );
                Ok(json!(true))
            }

            "qrCancelar" => {
                self.telegram.cancelar_qr();
                self.qr_data_url = None;
                self.qr_iniciado_ms = 0;
                Ok(json!(true))
            }

            "pararReconexao" => {
                self.telegram.sair();
                self.qr_data_url = None;
                self.qr_iniciado_ms = 0;
                self.sem_rede = false;
                self.reconectando = false;
                self.desmontar_interno();
                self.log("aviso", "telegram", "Reconexão parada. Faça login novamente.");
                Ok(json!(true))
            }

            "montar" => {
                let letra = a0
                    .and_then(|v| v.as_str())
                    .unwrap_or(&self.config.letra)
                    .to_string();
                // Primeira montagem sem WinFsp: instala sozinho uma vez (como o original).
                if !self.winfsp_ok && !self.config.winfsp_perguntado {
                    self.config.winfsp_perguntado = true;
                    self.config.salvar();
                    self.log("info", "montagem", "Primeira montagem: instalando o WinFsp automaticamente...");
                    match winfsp::instalar() {
                        Ok(()) => {
                            self.winfsp_ok = true;
                            self.log("ok", "montagem", "WinFsp instalado na primeira montagem.");
                        }
                        Err(e) => self.log("aviso", "montagem", format!("WinFsp não instalado: {e}")),
                    }
                }
                self.montar_interno(&letra)?;
                Ok(json!(true))
            }

            "desmontar" => {
                self.desmontar_interno();
                Ok(json!(true))
            }

            "instalarWinfsp" => {
                if self.winfsp_ok {
                    self.log("info", "montagem", "WinFsp já está instalado.");
                    return Ok(json!(true));
                }
                self.log("info", "montagem", "Instalando o WinFsp... confirme a permissão do Windows.");
                winfsp::instalar()?;
                self.winfsp_ok = winfsp::instalado();
                self.winfsp_ms = agora_ms();
                self.log("ok", "montagem", "WinFsp instalado: unidade sem limite de 50 MB.");
                // Estava no modo nativo? Remonta no modo completo.
                if self.montador.modo == ModoMontagem::Nativo {
                    let letra = self.montador.letra.clone();
                    self.desmontar_interno();
                    let _ = self.montar_interno(&letra);
                }
                Ok(json!(true))
            }

            "winfspInfo" => Ok(winfsp::diagnostico()),

            "abrirUnidade" => {
                if self.montador.montado() {
                    abrir_caminho(&format!("{}:\\", self.montador.letra));
                }
                Ok(json!(true))
            }

            "letras" => {
                self.atualizar_letras();
                Ok(json!(self.letras_cache))
            }

            "backup" => {
                let destino = {
                    let store = self.store.lock().unwrap();
                    store.salvar(&self.config.pasta_dados);
                    let backup = Path::new(&self.config.pasta_dados).join("backup");
                    let _ = std::fs::create_dir_all(&backup);
                    let nome = format!("index-{}.json", chrono::Local::now().format("%Y%m%d-%H%M%S"));
                    let arq = backup.join(nome);
                    let _ = std::fs::copy(IndexStore::caminho_indice(&self.config.pasta_dados), &arq);
                    arq.display().to_string()
                };
                self.log("ok", "sync", format!("Índice salvo no Telegram (backup local: {destino})."));
                Ok(json!(true))
            }

            "conversas" => Ok(self.conversas_json()),

            "salvarSync" => {
                let obj = a0.cloned().unwrap_or_else(|| json!({}));
                if let Some(arr) = obj.get("conversas").and_then(|v| v.as_array()) {
                    if !arr.is_empty() {
                        let mut novas = Vec::new();
                        for c in arr {
                            if let (Some(k), Some(on)) = (
                                c.get("key").and_then(|v| v.as_str()),
                                c.get("on").and_then(|v| v.as_bool()),
                            ) {
                                novas.push(ConversaSync { key: k.to_string(), on });
                            }
                        }
                        self.config.conversas_sync = novas;
                    }
                }
                if let Some(auto) = obj.get("auto").and_then(|v| v.as_bool()) {
                    self.config.sync_auto = auto;
                    self.log(
                        "info",
                        "sync",
                        if auto { "Sincronização automática ligada (15 min)." } else { "Sincronização automática desligada." },
                    );
                }
                self.config.salvar();
                Ok(json!(true))
            }

            "sincronizar" => {
                self.iniciar_sync("manual");
                self.ultima_sync_auto_ms = agora_ms();
                Ok(json!(true))
            }

            "buscarMudancas" => {
                self.log("info", "sync", "Busca de mudanças: nada novo (modo demonstração).");
                Ok(json!(false))
            }

            "reativarPasta" => {
                if let Some(chave) = a0.and_then(|v| v.as_str()) {
                    self.log("ok", "sync", format!("Pasta reativada: {chave}"));
                }
                Ok(json!(true))
            }

            "sair" => {
                self.desmontar_interno();
                self.telegram.sair();
                self.qr_data_url = None;
                self.qr_iniciado_ms = 0;
                self.reconectando = false;
                self.config.sessao_salva = false;
                if let Some(c) = self.config.contas.iter_mut().find(|c| c.id == self.config.conta_ativa) {
                    c.sessao_salva = false;
                }
                self.config.salvar();
                self.log("aviso", "telegram", "Sessão encerrada. Os arquivos continuam no Telegram.");
                Ok(json!(true))
            }

            "abrirLink" => {
                let qual = a0.and_then(|v| v.as_str()).unwrap_or("tg");
                if qual == "tg" {
                    abrir_url(TG_URL);
                }
                Ok(json!(true))
            }

            "abrirUrl" => {
                let url = a0.and_then(|v| v.as_str()).unwrap_or("");
                if !(url.starts_with("https://") || url.starts_with("http://")) {
                    return Err("Link inválido.".into());
                }
                abrir_url(url);
                Ok(json!(true))
            }

            "copiarTexto" => {
                let texto = a0.and_then(|v| v.as_str()).unwrap_or("");
                copiar_para_area(texto)?;
                Ok(json!(true))
            }

            "abrirDados" => {
                let _ = std::fs::create_dir_all(&self.config.pasta_dados);
                abrir_caminho(&self.config.pasta_dados);
                Ok(json!(true))
            }

            "abrirRegistro" => {
                let arq = Path::new(&self.config.pasta_dados).join("registro.log");
                if arq.is_file() {
                    abrir_caminho(&arq.display().to_string());
                } else {
                    abrir_caminho(&self.config.pasta_dados);
                }
                Ok(json!(true))
            }

            "opcoes" => Ok(json!({
                "autoMount": self.config.montar_auto,
                "autoStart": self.config.auto_start,
                "cacheSizeGB": self.config.cache_gb,
                "miniaturas": self.config.miniaturas_auto,
                "logNivel": self.config.log_nivel,
                "mcpAtivo": self.config.mcp_ativo,
                "portable": Path::new(&self.config.pasta_dados).file_name().map(|n| n.to_string_lossy().starts_with("EliDisk-dados")).unwrap_or(false),
                "pastaDados": self.config.pasta_dados,
            })),

            "salvarOpcoes" => {
                let obj = a0.cloned().unwrap_or_else(|| json!({}));
                if let Some(v) = obj.get("autoMount").and_then(|v| v.as_bool()) {
                    self.config.montar_auto = v;
                }
                if let Some(v) = obj.get("cacheSizeGB").and_then(|v| v.as_u64()) {
                    self.config.cache_gb = v.clamp(1, 500);
                }
                if let Some(v) = obj.get("miniaturas").and_then(|v| v.as_bool()) {
                    self.config.miniaturas_auto = v;
                }
                if let Some(v) = obj.get("autoStart").and_then(|v| v.as_bool()) {
                    self.config.auto_start = v;
                    definir_auto_start(v);
                }
                if let Some(v) = obj.get("logNivel").and_then(|v| v.as_str()) {
                    self.config.log_nivel = v.to_string();
                }
                if let Some(v) = obj.get("mcpAtivo").and_then(|v| v.as_bool()) {
                    self.config.mcp_ativo = v;
                }
                self.config.salvar();
                self.log("ok", "app", "Opções salvas.");
                Ok(json!(true))
            }

            "limparPrevias" => {
                let cache = Path::new(&self.config.pasta_dados).join("cache");
                let _ = std::fs::remove_dir_all(&cache);
                let _ = std::fs::create_dir_all(&cache);
                self.previas_bytes = 0;
                self.previas_arquivos = 0;
                self.miniaturas_feitos = 0;
                self.log("ok", "app", "Cache de carregamento limpo.");
                Ok(json!(true))
            }

            // ---------- contas (multi-Telegram) ----------
            "contasListar" => Ok(self.contas_json()),
            "contaAdicionar" => self.conta_adicionar(a0),
            "contaSelecionar" => self.conta_selecionar(a0.and_then(|v| v.as_str()).unwrap_or("")),
            "contaRemover" => self.conta_remover(a0.and_then(|v| v.as_str()).unwrap_or("")),
            "contaRenomear" => self.conta_renomear(a0),
            "contaDefinirApi" => self.conta_definir_api(a0),

            // ---------- bots ----------
            "botsListar" => Ok(json!(self.bots_json())),
            "botSalvar" => self.bot_salvar(a0),
            "botExcluir" => self.bot_excluir(a0.and_then(|v| v.as_str()).unwrap_or("")),
            "botTestar" => self.bot_testar(a0),
            "botSincronizarComandos" => self.bot_sincronizar(a0.and_then(|v| v.as_str()).unwrap_or("")),

            // ---------- clonagem ----------
            "clonarIniciar" => self.clonar_iniciar(a0),
            "clonarStatus" => Ok(self.clone.as_ref().map(|c| c.json()).unwrap_or(Value::Null)),
            "clonarCancelar" => {
                if let Some(j) = &mut self.clone {
                    j.cancelar();
                    self.log("aviso", "clone", "Clonagem cancelada.");
                }
                Ok(json!(true))
            }

            // ---------- Google Drive ----------
            "driveStatus" => Ok(drive::status(&self.config)),
            "driveRemotos" => Ok(json!(drive::remotos(&self.config)?)),
            "driveListar" => {
                let o = a0.cloned().unwrap_or_else(|| json!({}));
                let remote = o.get("remote").and_then(|v| v.as_str()).unwrap_or("");
                let caminho = o.get("caminho").and_then(|v| v.as_str()).unwrap_or("");
                Ok(json!(drive::listar(&self.config, remote, caminho)?))
            }
            "driveCopiar" => {
                let o = a0.cloned().unwrap_or_else(|| json!({}));
                let remote = o.get("remote").and_then(|v| v.as_str()).unwrap_or("").to_string();
                let caminho = o.get("caminho").and_then(|v| v.as_str()).unwrap_or("").to_string();
                let destino = o.get("destino").and_then(|v| v.as_str()).unwrap_or("/Google Drive").to_string();
                if caminho.trim().is_empty() {
                    return Err("Escolha uma pasta/arquivo do Google Drive.".into());
                }
                let resultado = {
                    let mut store = self.store.lock().unwrap();
                    drive::copiar_para_telegram(&self.config, &mut store, &remote, &caminho, &destino)?
                };
                let copiados = resultado.get("copiados").and_then(|v| v.as_u64()).unwrap_or(0);
                self.log("ok", "drive", format!("Google Drive → Telegram: {copiados} arquivo(s) em {destino}."));
                self.atividade.push(Atividade {
                    tipo: "Drive".into(),
                    nome: format!("{copiados} arquivo(s) do Drive"),
                    feito: copiados,
                    total: copiados,
                    expira_ms: agora_ms() + 20_000,
                });
                Ok(resultado)
            }
            "driveConfigurar" => {
                drive::configurar(&self.config)?;
                self.log("info", "drive", "Assistente `rclone config` aberto em uma janela.");
                Ok(json!(true))
            }
            "driveDefinirRemote" => {
                let o = a0.cloned().unwrap_or_else(|| json!({}));
                if let Some(r) = o.get("remote").and_then(|v| v.as_str()) {
                    self.config.drive_remote = r.trim().to_string();
                }
                if let Some(p) = o.get("pasta").and_then(|v| v.as_str()) {
                    self.config.drive_pasta = p.trim().to_string();
                }
                self.config.salvar();
                self.log("ok", "drive", format!("Google Drive configurado: {}:{}", self.config.drive_remote, self.config.drive_pasta));
                Ok(json!(true))
            }

            // ---------- arquivos ----------
            "arquivosListar" => self.arquivos_listar(a0),
            "arquivosBuscar" => {
                let busca = a0.and_then(|v| v.as_str()).unwrap_or("");
                self.arquivos_listar(Some(&json!({ "busca": busca })))
            }
            "arquivoRenomear" => {
                let o = a0.cloned().unwrap_or_else(|| json!({}));
                let caminho = o.get("caminho").and_then(|v| v.as_str()).unwrap_or("");
                let novo = o.get("novoNome").and_then(|v| v.as_str()).unwrap_or("");
                let resultado = {
                    let mut store = self.store.lock().unwrap();
                    let r = store.renomear(caminho, novo)?;
                    store.salvar(&self.config.pasta_dados);
                    r
                };
                self.log("ok", "app", format!("Renomeado: {caminho} → {resultado}"));
                Ok(json!(resultado))
            }
            "arquivoExcluir" => {
                let caminho = a0.and_then(|v| v.as_str()).unwrap_or("");
                let (ok, eh_pasta) = {
                    let mut store = self.store.lock().unwrap();
                    let eh_pasta = store.pastas.iter().any(|p| p.caminho == normalizar_caminho_virtual(caminho))
                        || store.arquivos.iter().any(|a| a.caminho.starts_with(&format!("{}/", normalizar_caminho_virtual(caminho))));
                    let ok = if eh_pasta {
                        store.pasta_para_lixeira(caminho)
                    } else {
                        store.mover_para_lixeira(caminho)
                    };
                    store.salvar(&self.config.pasta_dados);
                    (ok, eh_pasta)
                };
                if ok {
                    self.log("aviso", "app", format!("{} para a lixeira: {caminho}", if eh_pasta { "Pasta movida" } else { "Arquivo movido" }));
                }
                Ok(json!(ok))
            }
            "arquivoRestaurar" => {
                let caminho = a0.and_then(|v| v.as_str()).unwrap_or("");
                let ok = {
                    let mut store = self.store.lock().unwrap();
                    let ok = store.restaurar(caminho);
                    store.salvar(&self.config.pasta_dados);
                    ok
                };
                if ok {
                    self.log("ok", "app", format!("Restaurado da lixeira: {caminho}"));
                }
                Ok(json!(ok))
            }
            "arquivoFavoritar" => {
                let o = a0.cloned().unwrap_or_else(|| json!({}));
                let caminho = o.get("caminho").and_then(|v| v.as_str()).unwrap_or("");
                let valor = o.get("valor").and_then(|v| v.as_bool()).unwrap_or(true);
                let ok = {
                    let mut store = self.store.lock().unwrap();
                    let ok = store.favoritar(caminho, valor);
                    store.salvar(&self.config.pasta_dados);
                    ok
                };
                Ok(json!(ok))
            }
            "arquivoTags" => {
                let o = a0.cloned().unwrap_or_else(|| json!({}));
                let caminho = o.get("caminho").and_then(|v| v.as_str()).unwrap_or("");
                let tags: Vec<String> = o
                    .get("tags")
                    .and_then(|v| v.as_array())
                    .map(|arr| arr.iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect())
                    .unwrap_or_default();
                let ok = {
                    let mut store = self.store.lock().unwrap();
                    let ok = store.definir_tags(caminho, tags.clone());
                    store.salvar(&self.config.pasta_dados);
                    ok
                };
                if ok {
                    self.log("ok", "app", format!("Tags de {caminho}: {}", tags.join(", ")));
                }
                Ok(json!(ok))
            }
            "arquivoMover" => {
                let o = a0.cloned().unwrap_or_else(|| json!({}));
                let caminho = o.get("caminho").and_then(|v| v.as_str()).unwrap_or("").to_string();
                let destino = o.get("destino").and_then(|v| v.as_str()).unwrap_or("/").to_string();
                let sobrescrever = o.get("sobrescrever").and_then(|v| v.as_bool()).unwrap_or(false);
                let renomear_auto = o.get("renomearAuto").and_then(|v| v.as_bool()).unwrap_or(false);
                let nome_alvo = o
                    .get("nomeDestino")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| ultimo_segmento(&caminho));
                let novo = {
                    let mut store = self.store.lock().unwrap();
                    let alvo = caminho_join(&destino, &nome_alvo);
                    if normalizar_caminho_virtual(&alvo) == normalizar_caminho_virtual(&caminho) {
                        alvo
                    } else if store.existe_item(&alvo) && !sobrescrever && !renomear_auto {
                        return Err(erro_conflito(&[nome_alvo.clone()]));
                    } else {
                        let alvo_final = if store.existe_item(&alvo) && renomear_auto && !sobrescrever {
                            caminho_join(&destino, &nome_unico(&store, &destino, &nome_alvo))
                        } else {
                            alvo
                        };
                        let n = store.mover_para(&caminho, &alvo_final, &self.config.pasta_dados, sobrescrever)?;
                        store.salvar(&self.config.pasta_dados);
                        n
                    }
                };
                self.log("ok", "app", format!("Movido: {caminho} → {novo}"));
                Ok(json!(novo))
            }
            "arquivoCopiar" => {
                let caminhos: Vec<String> = match a0 {
                    Some(Value::String(s)) => vec![s.clone()],
                    Some(Value::Array(arr)) => arr.iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect(),
                    Some(Value::Object(o)) => o
                        .get("caminhos")
                        .and_then(|v| v.as_array())
                        .map(|arr| arr.iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect())
                        .unwrap_or_default(),
                    _ => Vec::new(),
                };
                self.clipboard = caminhos.clone();
                self.log("info", "app", format!("{} item(ns) copiado(s) para a área de transferência do EliDisk.", caminhos.len()));
                Ok(json!(caminhos.len()))
            }
            "colar" => {
                let destino = a0
                    .and_then(|v| v.get("destino"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("/")
                    .to_string();
                let sobrescrever = a0
                    .and_then(|v| v.get("sobrescrever"))
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let renomear_auto = a0
                    .and_then(|v| v.get("renomearAuto"))
                    .and_then(|v| v.as_bool()).unwrap_or(false);
                let caminhos = self.clipboard.clone();
                if caminhos.is_empty() {
                    return Err("Nada copiado para colar. Copie um item primeiro.".into());
                }
                let mut criados = 0usize;
                {
                    let mut store = self.store.lock().unwrap();
                    // Trava: nada é colado por cima sem decisão explícita.
                    let conflitos: Vec<String> = caminhos
                        .iter()
                        .map(|c| ultimo_segmento(c))
                        .filter(|nome| store.existe_item(&caminho_join(&destino, nome)))
                        .collect();
                    if !conflitos.is_empty() && !sobrescrever && !renomear_auto {
                        return Err(erro_conflito(&conflitos));
                    }
                    for c in &caminhos {
                        let nome = ultimo_segmento(c);
                        let alvo = caminho_join(&destino, &nome);
                        let existe = store.existe_item(&alvo);
                        let alvo_final = if existe && renomear_auto && !sobrescrever {
                            caminho_join(&destino, &nome_unico(&store, &destino, &nome))
                        } else {
                            alvo
                        };
                        if let Ok(lista) = store.copiar_como(c, &alvo_final, &self.config.pasta_dados, sobrescrever && existe) {
                            criados += lista.len();
                        }
                    }
                    store.salvar(&self.config.pasta_dados);
                }
                self.log("ok", "app", format!("{criados} item(ns) colados em {destino}."));
                Ok(json!({ "criados": criados }))
            }
            "arquivoCopiarDireto" => {
                let o = a0.cloned().unwrap_or_else(|| json!({}));
                let caminho = o.get("caminho").and_then(|v| v.as_str()).unwrap_or("").to_string();
                let destino = o.get("destino").and_then(|v| v.as_str()).unwrap_or("/").to_string();
                let sobrescrever = o.get("sobrescrever").and_then(|v| v.as_bool()).unwrap_or(false);
                let renomear_auto = o.get("renomearAuto").and_then(|v| v.as_bool()).unwrap_or(false);
                let criados = {
                    let mut store = self.store.lock().unwrap();
                    let nome = ultimo_segmento(&caminho);
                    let alvo = caminho_join(&destino, &nome);
                    let existe = store.existe_item(&alvo);
                    if existe && !sobrescrever && !renomear_auto {
                        return Err(erro_conflito(&[nome]));
                    }
                    let alvo_final = if existe && renomear_auto && !sobrescrever {
                        caminho_join(&destino, &nome_unico(&store, &destino, &nome))
                    } else {
                        alvo
                    };
                    let r = store.copiar_como(&caminho, &alvo_final, &self.config.pasta_dados, sobrescrever && existe)?;
                    store.salvar(&self.config.pasta_dados);
                    r
                };
                self.log("ok", "app", format!("Copiado: {caminho} → {destino}"));
                Ok(json!(criados))
            }
            "pastaCriar" => {
                let caminho = a0.and_then(|v| v.as_str()).unwrap_or("");
                let ok = {
                    let mut store = self.store.lock().unwrap();
                    let ok = store.criar_pasta(caminho);
                    store.salvar(&self.config.pasta_dados);
                    ok
                };
                if ok {
                    self.log("ok", "app", format!("Pasta criada: {caminho}"));
                    Ok(json!(ok))
                } else {
                    Err("Já existe algo com esse nome. Escolha outro nome.".into())
                }
            }
            "pastaExcluir" => {
                let caminho = a0.and_then(|v| v.as_str()).unwrap_or("");
                let ok = {
                    let mut store = self.store.lock().unwrap();
                    let ok = store.pasta_para_lixeira(caminho);
                    store.salvar(&self.config.pasta_dados);
                    ok
                };
                if ok {
                    self.log("aviso", "app", format!("Pasta movida para a lixeira: {caminho}"));
                }
                Ok(json!(ok))
            }
            "pastaRenomear" => {
                let o = a0.cloned().unwrap_or_else(|| json!({}));
                let caminho = o.get("caminho").and_then(|v| v.as_str()).unwrap_or("");
                let novo = o.get("novoNome").and_then(|v| v.as_str()).unwrap_or("");
                let r = {
                    let mut store = self.store.lock().unwrap();
                    let r = store.renomear(caminho, novo)?;
                    store.salvar(&self.config.pasta_dados);
                    r
                };
                self.log("ok", "app", format!("Pasta renomeada: {caminho} → {r}"));
                Ok(json!(r))
            }
            "lixeiraEsvaziar" => {
                let n = {
                    let mut store = self.store.lock().unwrap();
                    let n = store.esvaziar_lixeira(&self.config.pasta_dados);
                    store.salvar(&self.config.pasta_dados);
                    n
                };
                self.log("ok", "app", format!("Lixeira esvaziada: {n} arquivo(s) removido(s)."));
                Ok(json!(n))
            }
            "importarArquivo" => {
                let o = a0.cloned().unwrap_or_else(|| json!({}));
                let local = o.get("caminhoLocal").and_then(|v| v.as_str()).unwrap_or("").to_string();
                let destino = o.get("destino").and_then(|v| v.as_str()).unwrap_or("/").to_string();
                let sobrescrever = o.get("sobrescrever").and_then(|v| v.as_bool()).unwrap_or(false);
                let renomear_auto = o.get("renomearAuto").and_then(|v| v.as_bool()).unwrap_or(false);
                let destino_final = if destino.ends_with('/') {
                    format!("{}{}", destino, Path::new(&local).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default())
                } else {
                    destino.to_string()
                };
                let arq = {
                    let mut store = self.store.lock().unwrap();
                    // Trava anti-sobrescrita silenciosa: importar por cima de
                    // um nome existente só com decisão explícita da janela.
                    let destino_final = if store.existe_item(&destino_final) {
                        if !sobrescrever && !renomear_auto {
                            return Err(erro_conflito(&[ultimo_segmento(&destino_final)]));
                        }
                        if renomear_auto && !sobrescrever {
                            caminho_join(&caminho_pai(&destino_final), &nome_unico(&store, &caminho_pai(&destino_final), &ultimo_segmento(&destino_final)))
                        } else {
                            destino_final
                        }
                    } else {
                        destino_final
                    };
                    let mut arq = store.importar_local(Path::new(&local), &destino_final, &self.config.pasta_dados)?;
                    if let Some(x) = store.arquivos.iter_mut().find(|x| x.id == arq.id) {
                        x.origem = "local".into();
                        arq = x.clone();
                    }
                    store.salvar(&self.config.pasta_dados);
                    arq
                };
                self.log("ok", "app", format!("Importado: {} ({}).", arq.caminho, crate::domain::tamanho_humano(arq.tamanho)));
                Ok(json!(arquivo_json(&arq)))
            }
            "importarArquivos" => {
                let destino = a0
                    .and_then(|v| v.get("destino"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("/")
                    .to_string();
                let sobrescrever = a0
                    .and_then(|v| v.get("sobrescrever"))
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let renomear_auto = a0
                    .and_then(|v| v.get("renomearAuto"))
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let reusar = a0
                    .and_then(|v| v.get("reusarEscolha"))
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let arquivos: Vec<std::path::PathBuf> = if reusar && !self.ultimo_import_lote.is_empty() {
                    self.ultimo_import_lote.clone()
                } else {
                    let escolhidos = rfd::FileDialog::new()
                        .set_title("Adicionar arquivos ao EliDisk")
                        .pick_files()
                        .unwrap_or_default();
                    self.ultimo_import_lote = escolhidos.clone();
                    escolhidos
                };
                if arquivos.is_empty() {
                    return Ok(json!(Vec::<String>::new()));
                }
                let mut importados = Vec::new();
                {
                    let mut store = self.store.lock().unwrap();
                    // Trava: verifica TODOS os alvos antes de importar qualquer um.
                    let alvos: Vec<String> = arquivos
                        .iter()
                        .map(|local| {
                            let nome = local.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                            caminho_join(&destino, &nome)
                        })
                        .collect();
                    let conflitos: Vec<String> = alvos
                        .iter()
                        .filter(|alvo| store.existe_item(alvo))
                        .map(|alvo| ultimo_segmento(alvo))
                        .collect();
                    if !conflitos.is_empty() && !sobrescrever && !renomear_auto {
                        return Err(erro_conflito(&conflitos));
                    }
                    let mut planejados = std::collections::HashSet::new();
                    for (local, alvo) in arquivos.iter().zip(alvos.iter()) {
                        let alvo_final = if (store.existe_item(alvo) || planejados.contains(alvo)) && renomear_auto && !sobrescrever {
                            // nome_unico olha o índice; planejados cobre duplicados do lote.
                            let mut nome2 = nome_unico(&store, &destino, &ultimo_segmento(alvo));
                            while planejados.contains(&caminho_join(&destino, &nome2)) {
                                nome2 = format!("{} (2)", ultimo_segmento(alvo));
                                break;
                            }
                            caminho_join(&destino, &nome2)
                        } else {
                            alvo.clone()
                        };
                        planejados.insert(alvo_final.clone());
                        if let Ok(mut a) = store.importar_local(local, &alvo_final, &self.config.pasta_dados) {
                            if let Some(x) = store.arquivos.iter_mut().find(|x| x.id == a.id) {
                                x.origem = "local".into();
                                a = x.clone();
                            }
                            importados.push(a.caminho);
                        }
                    }
                    store.salvar(&self.config.pasta_dados);
                }
                self.ultimo_import_lote.clear();
                self.log("ok", "app", format!("{} arquivo(s) importado(s) para {destino}.", importados.len()));
                Ok(json!(importados))
            }
            "importarBytes" => {
                // Arquivos soltos (arrastar e soltar do Windows) chegam como
                // bytes pela WebView — só para arquivos pequenos (a UI limita).
                let o = a0.cloned().unwrap_or_else(|| json!({}));
                let nome_bruto = o.get("nome").and_then(|v| v.as_str()).unwrap_or("arquivo");
                let nome = Path::new(nome_bruto)
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .filter(|n| !n.is_empty())
                    .unwrap_or_else(|| "arquivo".to_string());
                let destino = o.get("destino").and_then(|v| v.as_str()).unwrap_or("/").to_string();
                let sobrescrever = o.get("sobrescrever").and_then(|v| v.as_bool()).unwrap_or(false);
                let renomear_auto = o.get("renomearAuto").and_then(|v| v.as_bool()).unwrap_or(false);
                let b64 = o.get("base64").and_then(|v| v.as_str()).unwrap_or("");
                let bytes = base64::engine::general_purpose::STANDARD
                    .decode(b64)
                    .map_err(|e| format!("Conteúdo inválido do arquivo solto: {e}"))?;
                let _ = std::fs::create_dir_all(&self.config.pasta_dados);
                let tmp = Path::new(&self.config.pasta_dados).join(format!("tmp-drop-{}", crate::domain::novo_id("drop")));
                std::fs::write(&tmp, &bytes).map_err(|e| format!("Falha ao gravar o arquivo solto: {e}"))?;
                let arq = {
                    let mut store = self.store.lock().unwrap();
                    let alvo = caminho_join(&destino, &nome);
                    let alvo_final = if store.existe_item(&alvo) {
                        if !sobrescrever && !renomear_auto {
                            let _ = std::fs::remove_file(&tmp);
                            return Err(erro_conflito(&[nome.clone()]));
                        }
                        if renomear_auto && !sobrescrever {
                            caminho_join(&destino, &nome_unico(&store, &destino, &nome))
                        } else {
                            alvo
                        }
                    } else {
                        alvo
                    };
                    let r = store.importar_local(&tmp, &alvo_final, &self.config.pasta_dados);
                    match r {
                        Ok(mut a) => {
                            if let Some(x) = store.arquivos.iter_mut().find(|x| x.id == a.id) {
                                x.origem = "local".into();
                                a = x.clone();
                            }
                            store.salvar(&self.config.pasta_dados);
                            Ok(a)
                        }
                        Err(e) => Err(e),
                    }
                };
                let _ = std::fs::remove_file(&tmp);
                let arq = arq?;
                self.log("ok", "app", format!("Importado (solto): {} ({}).", arq.caminho, crate::domain::tamanho_humano(arq.tamanho)));
                Ok(json!(arquivo_json(&arq)))
            }
            "arquivoAbrir" => {
                let caminho = a0.and_then(|v| v.as_str()).unwrap_or("");
                let blob = {
                    let store = self.store.lock().unwrap();
                    store.por_caminho(caminho).map(|a| store.caminho_blob(&self.config.pasta_dados, a))
                };
                if let Some(b) = blob {
                    abrir_caminho(&b.display().to_string());
                }
                Ok(json!(true))
            }
            "arquivoExportar" => {
                let caminho = a0.and_then(|v| v.as_str()).unwrap_or("");
                let nome = caminho.rsplit('/').next().unwrap_or("arquivo").to_string();
                let destino = rfd::FileDialog::new().set_file_name(&nome).save_file();
                if let Some(destino) = destino {
                    let blob = {
                        let store = self.store.lock().unwrap();
                        store.por_caminho(caminho).map(|a| store.caminho_blob(&self.config.pasta_dados, a))
                    };
                    if let Some(b) = blob {
                        std::fs::copy(&b, &destino).map_err(|e| e.to_string())?;
                        self.log("ok", "app", format!("Exportado: {caminho} → {}", destino.display()));
                        return Ok(json!(destino.display().to_string()));
                    }
                }
                Ok(json!(false))
            }

            // ---------- categorias ----------
            "categoriasListar" => Ok(json!(self.config.categorias)),
            "categoriaCriar" => {
                let nome = a0.and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
                if nome.is_empty() {
                    return Err("Informe o nome da categoria.".into());
                }
                if !self.config.categorias.iter().any(|c| c.eq_ignore_ascii_case(&nome)) {
                    self.config.categorias.push(nome.clone());
                    self.config.salvar();
                    self.log("ok", "app", format!("Categoria criada: {nome}"));
                }
                Ok(json!(self.config.categorias))
            }
            "categoriaExcluir" => {
                let nome = a0.and_then(|v| v.as_str()).unwrap_or("").to_string();
                self.config.categorias.retain(|c| c != &nome);
                {
                    let mut store = self.store.lock().unwrap();
                    for a in &mut store.arquivos {
                        a.tags.retain(|t| t != &nome);
                    }
                    store.salvar(&self.config.pasta_dados);
                }
                self.config.salvar();
                self.log("aviso", "app", format!("Categoria removida: {nome}"));
                Ok(json!(self.config.categorias))
            }

            // ---------- registro / diagnóstico ----------
            "logs" => {
                let o = a0.cloned().unwrap_or_else(|| json!({}));
                let nivel = o.get("nivel").and_then(|v| v.as_str()).unwrap_or(&self.config.log_nivel);
                let area = o.get("area").and_then(|v| v.as_str()).unwrap_or("todas");
                let busca = o.get("busca").and_then(|v| v.as_str()).unwrap_or("");
                Ok(self.registro.json(nivel, area, busca))
            }
            "logsLimpar" => {
                self.registro.limpar();
                self.log("info", "app", "Registro limpo.");
                Ok(json!(true))
            }
            "logsExportar" => {
                let p = self.registro.exportar(&self.config.pasta_dados)?;
                self.log("ok", "app", format!("Registro exportado: {p}"));
                Ok(json!(p))
            }
            "diagnostico" => Ok(diagnostico::executar(&self.config.pasta_dados)),

            "about" => Ok(self.about_json()),

            outro => Err(format!("Comando desconhecido: {outro}")),
        }
    }

    // ---------- contas ----------

    fn contas_json(&self) -> Value {
        Value::Array(
            self.config
                .contas
                .iter()
                .map(|c| {
                    json!({
                        "id": c.id,
                        "nome": c.nome,
                        "telefone": c.telefone,
                        "ativa": c.id == self.config.conta_ativa,
                        "sessaoSalva": c.sessao_salva,
                        "ultimoUso": c.ultimo_uso_ms,
                        "apiId": c.api_id,
                        "temApiHash": !c.api_hash.is_empty(),
                    })
                })
                .collect(),
        )
    }

    fn conta_adicionar(&mut self, a0: Option<&Value>) -> Result<Value, String> {
        let o = a0.cloned().unwrap_or_else(|| json!({}));
        let nome = o.get("nome").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
        let telefone = normalizar_telefone(o.get("telefone").and_then(|v| v.as_str()).unwrap_or(""))
            .ok_or_else(|| "Telefone inválido. Use DDD + número, ex.: +55 11 99999-9999.".to_string())?;
        if nome.is_empty() {
            return Err("Dê um nome para identificar a conta.".into());
        }
        let api_id = o.get("apiId").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let api_hash = o.get("apiHash").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let conta = ContaTelegram::nova(nome.clone(), telefone.clone(), api_id, api_hash);
        if self.config.contas.is_empty() {
            self.config.conta_ativa = conta.id.clone();
        }
        self.config.contas.push(conta.clone());
        self.config.salvar();
        self.log("ok", "telegram", format!("Conta adicionada: {nome} ({telefone})."));
        Ok(json!({ "id": conta.id, "nome": conta.nome, "telefone": conta.telefone }))
    }

    /// Escolhe o adapter da conta ativa: Grammers real quando api_id/api_hash
    /// existem; senão, o mock de demonstração.
    fn atualizar_servico_telegram(&mut self) {
        let alvo = self.conta_ativa().map(|c| (c.id.clone(), c.api_id.clone(), c.api_hash.clone()));
        self.telegram = match alvo {
            Some((id, api_id, api_hash))
                if !api_id.trim().is_empty() && !api_hash.trim().is_empty() =>
            {
                match api_id.trim().parse::<i32>() {
                    Ok(id_num) => {
                        let dir = Path::new(&self.config.pasta_dados).join("sessions");
                        let _ = std::fs::create_dir_all(&dir);
                        let sanit: String = id
                            .chars()
                            .map(|ch| if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' { ch } else { '_' })
                            .collect();
                        Box::new(TelegramGrammers::novo(
                            id_num,
                            api_hash,
                            dir.join(format!("{sanit}.session")),
                        )) as Box<dyn TelegramService>
                    }
                    Err(_) => Box::new(TelegramMock::default()),
                }
            }
            _ => Box::new(TelegramMock::default()),
        };
    }

    fn conta_selecionar(&mut self, id: &str) -> Result<Value, String> {
        let conta = self
            .config
            .contas
            .iter()
            .find(|c| c.id == id)
            .cloned()
            .ok_or_else(|| "Conta não encontrada.".to_string())?;
        if self.config.conta_ativa == id {
            return Ok(json!(true));
        }
        self.desmontar_interno();
        self.telegram.sair();
        self.qr_data_url = None;
        self.qr_iniciado_ms = 0;
        self.config.conta_ativa = id.to_string();
        self.config.telefone = conta.telefone.clone();
        self.config.sessao_salva = conta.sessao_salva;
        self.atualizar_servico_telegram();
        if conta.sessao_salva {
            self.telegram.restaurar_sessao(&conta.telefone);
            if self.conectado() {
                self.log("ok", "telegram", format!("Conta ativa: {} — sessão restaurada.", conta.nome));
                self.ao_entrar();
            } else {
                self.log("aviso", "telegram", format!("Conta ativa: {}. Sessão não retomada — faça login.", conta.nome));
            }
        } else {
            self.log("info", "telegram", format!("Conta ativa: {}. Faça login para conectar.", conta.nome));
        }
        self.config.salvar();
        Ok(json!(true))
    }

    fn conta_remover(&mut self, id: &str) -> Result<Value, String> {
        let era_ativa = self.config.conta_ativa == id;
        self.config.contas.retain(|c| c.id != id);
        if era_ativa {
            self.desmontar_interno();
            self.telegram.sair();
            self.config.sessao_salva = false;
            self.config.telefone.clear();
            self.config.conta_ativa = self.config.contas.first().map(|c| c.id.clone()).unwrap_or_default();
            self.atualizar_servico_telegram();
        }
        self.config.salvar();
        self.log("aviso", "telegram", "Conta removida do EliDisk. A sessão no Telegram não foi afetada.");
        Ok(json!(true))
    }

    fn conta_renomear(&mut self, a0: Option<&Value>) -> Result<Value, String> {
        let o = a0.cloned().unwrap_or_else(|| json!({}));
        let id = o.get("id").and_then(|v| v.as_str()).unwrap_or("");
        let nome = o.get("nome").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
        if nome.is_empty() {
            return Err("Informe o novo nome.".into());
        }
        if let Some(c) = self.config.contas.iter_mut().find(|c| c.id == id) {
            c.nome = nome;
            self.config.salvar();
            Ok(json!(true))
        } else {
            Err("Conta não encontrada.".into())
        }
    }

    fn conta_definir_api(&mut self, a0: Option<&Value>) -> Result<Value, String> {
        let o = a0.cloned().unwrap_or_else(|| json!({}));
        let id = o.get("id").and_then(|v| v.as_str()).unwrap_or("");
        let api_id = o.get("apiId").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let api_hash = o.get("apiHash").and_then(|v| v.as_str()).unwrap_or("").to_string();
        if let Some(c) = self.config.contas.iter_mut().find(|c| c.id == id) {
            c.api_id = api_id.clone();
            c.api_hash = api_hash.clone();
            if c.id == self.config.conta_ativa {
                self.config.api_id = api_id;
                self.config.api_hash = api_hash;
            }
            self.config.salvar();
            self.log("ok", "telegram", "Credenciais MTProto salvas (api_id/api_hash).");
            if self.config.conta_ativa == id {
                self.atualizar_servico_telegram();
                self.log("info", "telegram", "Adapter MTProto real ativo para esta conta — faça login para conectar.");
            }
            Ok(json!(true))
        } else {
            Err("Conta não encontrada.".into())
        }
    }

    // ---------- bots ----------

    fn bots_json(&self) -> Value {
        Value::Array(
            self.config
                .bots
                .iter()
                .map(|b| {
                    json!({
                        "id": b.id,
                        "nome": b.nome,
                        "username": b.username,
                        "tokenMascarado": bots::token_mascarado(&b.token),
                        "comandos": b.comandos,
                        "ativo": b.ativo,
                        "ultimoTeste": b.ultimo_teste_ms,
                        "ultimoOk": b.ultimo_ok,
                        "ultimoErro": b.ultimo_erro,
                        "chatPadrao": b.chat_padrao,
                    })
                })
                .collect(),
        )
    }

    fn bot_salvar(&mut self, a0: Option<&Value>) -> Result<Value, String> {
        let o = a0.cloned().unwrap_or_else(|| json!({}));
        let id = o.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let nome = o.get("nome").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
        let token = o.get("token").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
        let comandos: Vec<String> = o
            .get("comandos")
            .and_then(|v| v.as_array())
            .map(|arr| arr.iter().filter_map(|v| v.as_str().map(|s| s.trim().to_string())).filter(|s| !s.is_empty()).collect())
            .unwrap_or_default();
        let ativo = o.get("ativo").and_then(|v| v.as_bool()).unwrap_or(true);
        let chat = o.get("chatPadrao").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
        if nome.is_empty() {
            return Err("Dê um nome ao bot.".into());
        }
        if id.is_empty() {
            if token.is_empty() {
                return Err("Informe o token do BotFather.".into());
            }
            let mut bot = BotConfig::novo(nome.clone(), token);
            bot.comandos = comandos;
            bot.ativo = ativo;
            bot.chat_padrao = chat;
            self.config.bots.push(bot.clone());
            self.config.salvar();
            self.log("ok", "bots", format!("Bot criado: {nome}."));
            Ok(json!({ "id": bot.id }))
        } else {
            let nome_final = {
                let bot = self
                    .config
                    .bots
                    .iter_mut()
                    .find(|b| b.id == id)
                    .ok_or_else(|| "Bot não encontrado.".to_string())?;
                bot.nome = nome;
                if !token.is_empty() {
                    bot.token = token;
                    bot.ultimo_ok = false;
                    bot.ultimo_erro.clear();
                }
                bot.comandos = comandos;
                bot.ativo = ativo;
                bot.chat_padrao = chat;
                bot.nome.clone()
            };
            self.config.salvar();
            self.log("ok", "bots", format!("Bot atualizado: {nome_final}."));
            Ok(json!({ "id": id }))
        }
    }

    fn bot_excluir(&mut self, id: &str) -> Result<Value, String> {
        self.config.bots.retain(|b| b.id != id);
        self.config.salvar();
        self.log("aviso", "bots", "Bot removido do EliDisk (o bot no Telegram continua existindo).");
        Ok(json!(true))
    }

    fn bot_testar(&mut self, a0: Option<&Value>) -> Result<Value, String> {
        let o = a0.cloned().unwrap_or_else(|| json!({}));
        let id = o.get("id").and_then(|v| v.as_str()).unwrap_or("");
        let chat = o.get("chat").and_then(|v| v.as_str()).unwrap_or("");
        let texto = o.get("texto").and_then(|v| v.as_str()).unwrap_or("");
        let bot = self
            .config
            .bots
            .iter()
            .find(|b| b.id == id)
            .cloned()
            .ok_or_else(|| "Bot não encontrado.".to_string())?;
        let resultado = bots::info(&bot);
        let agora = agora_ms();
        if let Some(b) = self.config.bots.iter_mut().find(|b| b.id == id) {
            b.ultimo_teste_ms = agora;
            match &resultado {
                Ok(info) => {
                    b.ultimo_ok = true;
                    b.ultimo_erro.clear();
                    if let Some(u) = info.get("username").and_then(|v| v.as_str()) {
                        b.username = u.to_string();
                    }
                }
                Err(e) => {
                    b.ultimo_ok = false;
                    b.ultimo_erro = e.clone();
                }
            }
        }
        self.config.salvar();
        match resultado {
            Ok(info) => {
                self.log("ok", "bots", format!("Bot validado: @{}.", info.get("username").and_then(|v| v.as_str()).unwrap_or("bot")));
                let enviado = if !chat.trim().is_empty() && !texto.trim().is_empty() {
                    Some(bots::enviar(&bot, chat, texto)?)
                } else {
                    None
                };
                Ok(json!({ "info": info, "enviado": enviado }))
            }
            Err(e) => {
                self.log("erro", "bots", format!("Falha ao validar bot: {e}"));
                Err(e)
            }
        }
    }

    fn bot_sincronizar(&mut self, id: &str) -> Result<Value, String> {
        let bot = self
            .config
            .bots
            .iter()
            .find(|b| b.id == id)
            .cloned()
            .ok_or_else(|| "Bot não encontrado.".to_string())?;
        let n = bots::sincronizar_comandos(&bot)?;
        self.log("ok", "bots", format!("{n} comando(s) registrados no Telegram."));
        Ok(json!(n))
    }

    // ---------- clonagem ----------

    fn clonar_iniciar(&mut self, a0: Option<&Value>) -> Result<Value, String> {
        if let Some(j) = &self.clone {
            if j.status == "rodando" {
                return Err("Já existe uma clonagem em andamento. Aguarde ou cancele.".into());
            }
        }
        let o = a0.cloned().unwrap_or_else(|| json!({}));
        let tipo = o.get("tipo").and_then(|v| v.as_str()).unwrap_or("conversa").to_string();
        let origem = o.get("origem").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
        let destino = o.get("destino").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
        let mensagens = o.get("mensagens").and_then(|v| v.as_bool()).unwrap_or(true);
        let midias = o.get("midias").and_then(|v| v.as_bool()).unwrap_or(true);
        if origem.is_empty() || destino.is_empty() {
            return Err("Informe a origem e o destino da clonagem.".into());
        }
        let job = CloneJob::novo(&tipo, &origem, &destino, mensagens, midias);
        self.log("info", "clone", format!("Clonagem iniciada ({tipo}): {origem} → {destino}."));
        self.clone = Some(job.clone());
        Ok(job.json())
    }

    // ---------- arquivos ----------

    fn arquivos_listar(&mut self, a0: Option<&Value>) -> Result<Value, String> {
        let o = a0.cloned().unwrap_or_else(|| json!({}));
        let pasta = normalizar_caminho_virtual(o.get("pasta").and_then(|v| v.as_str()).unwrap_or("/"));
        let busca = o.get("busca").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
        let categoria = o.get("categoria").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
        let favoritos = o.get("favoritos").and_then(|v| v.as_bool()).unwrap_or(false);
        let lixeira = o.get("lixeira").and_then(|v| v.as_bool()).unwrap_or(false);

        let store = self.store.lock().unwrap();
        let mut itens: Vec<Value> = Vec::new();
        if lixeira {
            for a in store.arquivos.iter().filter(|a| a.lixeira) {
                itens.push(arquivo_json(a));
            }
        } else if !busca.is_empty() {
            for a in store.busca(&busca) {
                if !categoria.is_empty() && !a.tags.iter().any(|t| t == &categoria) {
                    continue;
                }
                if favoritos && !a.favorito {
                    continue;
                }
                itens.push(arquivo_json(a));
            }
        } else {
            for a in store.listar_em(&pasta) {
                if !categoria.is_empty() && !a.tags.iter().any(|t| t == &categoria) {
                    continue;
                }
                if favoritos && !a.favorito {
                    continue;
                }
                itens.push(arquivo_json(a));
            }
        }

        let mut pastas: Vec<Value> = Vec::new();
        if !lixeira && busca.is_empty() {
            for p in store.subpastas(&pasta) {
                let nome = p.rsplit('/').next().unwrap_or("").to_string();
                let qtd = store.arquivos.iter().filter(|a| !a.lixeira && a.caminho.starts_with(&format!("{p}/"))).count();
                let favorita = store.pastas.iter().find(|x| x.caminho == p).map(|x| x.favorita).unwrap_or(false);
                if favoritos && !favorita {
                    continue;
                }
                pastas.push(json!({ "caminho": p, "nome": nome, "arquivos": qtd, "favorita": favorita }));
            }
        }

        let trilha: Vec<Value> = {
            let mut v = vec![json!({ "nome": "EliDisk", "caminho": "/" })];
            let mut atual = String::new();
            for parte in pasta.trim_matches('/').split('/').filter(|s| !s.is_empty()) {
                atual = format!("{atual}/{parte}");
                v.push(json!({ "nome": parte, "caminho": atual }));
            }
            v
        };

        let total_bytes: u64 = itens
            .iter()
            .filter_map(|i| i.get("tamanho").and_then(|v| v.as_u64()))
            .sum();

        Ok(json!({
            "pasta": pasta,
            "itens": itens,
            "pastas": pastas,
            "trilha": trilha,
            "totalBytes": total_bytes,
            "totalItens": itens.len(),
            "categorias": &self.config.categorias,
            "clipboard": self.clipboard.len(),
            "lixeira": lixeira,
        }))
    }

    // ---------- about ----------

    fn about_json(&self) -> Value {
        let exe = std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default();
        let store = self.store.lock().unwrap();
        let arquivos = store.arquivos.iter().filter(|a| !a.lixeira).count();
        let mcp_config = json!({
            "mcpServers": {
                "elidisk": {
                    "command": exe,
                    "args": ["--mcp"]
                }
            }
        });
        json!({
            "nome": "EliDisk",
            "versao": env!("CARGO_PKG_VERSION"),
            "descricao": "Use o Telegram como uma unidade de disco no Windows, com clonagem, bots, Google Drive, busca inteligente e MCP.",
            "licenca": "MIT",
            "tecnologia": "Rust + winit + wry/WebView2",
            "pastaDados": self.config.pasta_dados,
            "indice": IndexStore::caminho_indice(&self.config.pasta_dados).display().to_string(),
            "registro": Path::new(&self.config.pasta_dados).join("registro.log").display().to_string(),
            "contagens": {
                "arquivos": arquivos,
                "pastas": store.pastas.len(),
                "contas": self.config.contas.len(),
                "bots": self.config.bots.len(),
                "categorias": self.config.categorias.len(),
            },
            "componentes": [
                { "nome": "Rust", "detalhe": "núcleo e backend" },
                { "nome": "WebView2", "detalhe": "interface (wry)" },
                { "nome": "rclone", "detalhe": "montagem e Google Drive" },
                { "nome": "WinFsp", "detalhe": "sistema de arquivos da unidade" },
                { "nome": "Bot API", "detalhe": "bots do Telegram" },
                { "nome": "MCP", "detalhe": "controle por agentes de IA" }
            ],
            "mcp": {
                "ativo": self.config.mcp_ativo,
                "comando": exe,
                "args": ["--mcp"],
                "config": mcp_config,
                "ferramentas": 26
            },
            "recursos": [
                "Unidade de disco com rclone + WinFsp (modo completo) e fallback nativo",
                "Login por QR Code, telefone e verificação em duas etapas",
                "Multi-conta de Telegram com troca rápida",
                "Clonagem de conversas, grupos, canais e conta",
                "CRUD de bots com validação getMe e comandos setMyCommands",
                "Google Drive via rclone: navegar e copiar para o Telegram",
                "Arquivos: criar pasta, copiar, colar, mover, renomear, excluir, restaurar, exportar",
                "Categorias, tags, favoritos e busca inteligente",
                "Sincronização de conversas e backup do índice",
                "Registro inteligente com níveis, áreas, filtro, exportação e diagnóstico",
                "Servidor MCP embutido para agentes de IA"
            ]
        })
    }

    // ---------- conversas / montagem ----------

    fn conversas_json(&self) -> Value {
        let lista: Vec<Value> = self
            .telegram
            .conversas()
            .into_iter()
            .map(|c| {
                let on = self
                    .config
                    .conversas_sync
                    .iter()
                    .find(|x| x.key == c.id)
                    .map(|x| x.on)
                    .unwrap_or(c.tipo == "salvas");
                json!({
                    "key": c.id,
                    "title": c.titulo,
                    "kind": c.tipo,
                    "ref": c.id,
                    "on": on,
                    "jaSincronizada": false,
                    "criador": c.tipo == "salvas",
                })
            })
            .collect();
        Value::Array(lista)
    }

    fn montar_interno(&mut self, letra: &str) -> Result<(), String> {
        if !self.conectado() {
            return Err("Conecte-se ao Telegram primeiro.".to_string());
        }
        if self.montador.montado() {
            return Ok(());
        }
        if self.dav.is_none() {
            let state = Arc::new(WebDavState {
                store: self.store.clone(),
                pasta_dados: self.config.pasta_dados.clone(),
                token: self.config.token_webdav.clone(),
            });
            match WebDavServer::iniciar(state) {
                Ok(server) => {
                    self.log("info", "montagem", format!("Servidor WebDAV local na porta {}.", server.porta));
                    self.dav = Some(server);
                }
                Err(e) => return Err(format!("Falha no servidor WebDAV local: {e}")),
            }
        }
        let porta = self.dav.as_ref().map(|d| d.porta).unwrap_or(0);
        let letra = letra.trim().trim_end_matches(':').to_ascii_uppercase();
        self.config.letra = letra.clone();
        match self.montador.montar(
            &letra,
            porta,
            &self.config.token_webdav,
            &self.config.rotulo,
            self.config.cache_gb,
            &self.config.rclone_path,
            &self.config.pasta_dados,
        ) {
            Ok(modo) => {
                self.log("ok", "montagem", format!("Unidade {}: montada ({})", self.montador.letra, modo.texto()));
                self.miniaturas_feitos = 0;
                self.config.salvar();
                Ok(())
            }
            Err(e) => {
                self.log("erro", "montagem", format!("Erro ao montar: {e}"));
                Err(e)
            }
        }
    }

    fn desmontar_interno(&mut self) {
        if self.montador.montado() {
            self.montador.desmontar();
            self.log("info", "montagem", "Unidade desmontada.");
        }
        if let Some(mut s) = self.dav.take() {
            s.parar();
        }
    }
}

impl Drop for Backend {
    fn drop(&mut self) {
        self.shutdown();
    }
}

// ---------- helpers ----------

/// Junta pasta virtual + nome ("/" como pasta => "/nome").
fn caminho_join(pasta: &str, nome: &str) -> String {
    let p = normalizar_caminho_virtual(pasta);
    if p == "/" {
        format!("/{nome}")
    } else {
        format!("{p}/{nome}")
    }
}

fn ultimo_segmento(caminho: &str) -> String {
    caminho.rsplit('/').next().unwrap_or("item").to_string()
}

/// Nome livre na pasta de destino: "nome (2).ext", "nome (3).ext"...
fn nome_unico(store: &IndexStore, destino: &str, nome: &str) -> String {
    let (base, ext) = match nome.rfind('.') {
        Some(i) if i > 0 => (&nome[..i], &nome[i..]),
        _ => (nome, ""),
    };
    for n in 2..1000 {
        let cand = format!("{base} ({n}){ext}");
        if !store.existe_item(&caminho_join(destino, &cand)) {
            return cand;
        }
    }
    format!("{base} ({} ){ext}", agora_ms())
}

/// Erro especial que a UI intercepta para mostrar a janela de conflito
/// (Substituir / Manter os dois / Cancelar) em vez do texto cru.
fn erro_conflito(nomes: &[String]) -> String {
    format!("CONFLITO:{}", nomes.join(", "))
}

fn arquivo_json(a: &crate::domain::models::Arquivo) -> Value {
    json!({
        "id": a.id,
        "nome": a.nome,
        "caminho": a.caminho,
        "tamanho": a.tamanho,
        "tamanhoTexto": crate::domain::tamanho_humano(a.tamanho),
        "tipo": a.tipo,
        "favorito": a.favorito,
        "tags": a.tags,
        "lixeira": a.lixeira,
        "origem": a.origem,
        "conversa": a.conversa,
        "criado": a.criado_ms,
        "atualizado": a.atualizado_ms,
        "pasta": caminho_pai(&a.caminho),
    })
}

fn normalizar_telefone(bruto: &str) -> Option<String> {
    let mut digitos: String = bruto.chars().filter(|c| c.is_ascii_digit()).collect();
    if bruto.trim_start().starts_with("00") {
        digitos = digitos.chars().skip(2).collect();
    }
    if digitos.len() < 8 {
        return None;
    }
    if digitos.len() == 10 || digitos.len() == 11 {
        digitos = format!("55{digitos}");
    }
    Some(format!("+{digitos}"))
}

fn gerar_qr_data_url(token: &str) -> Option<String> {
    let code = qrcode::QrCode::new(token.as_bytes()).ok()?;
    let svg = code
        .render::<qrcode::render::svg::Color>()
        .min_dimensions(224, 224)
        .dark_color(qrcode::render::svg::Color("#04121a"))
        .light_color(qrcode::render::svg::Color("#ffffff"))
        .build();
    let b64 = base64::engine::general_purpose::STANDARD.encode(svg);
    Some(format!("data:image/svg+xml;base64,{b64}"))
}

fn abrir_caminho(caminho: &str) {
    let mut cmd = Command::new("explorer.exe");
    cmd.arg(caminho);
    comando_oculto(&mut cmd);
    let _ = cmd.spawn();
}

fn abrir_url(url: &str) {
    let mut cmd = Command::new("cmd");
    cmd.args(["/C", "start", "", url]);
    comando_oculto(&mut cmd);
    let _ = cmd.spawn();
}

fn copiar_para_area(texto: &str) -> Result<(), String> {
    use std::io::Write;
    use std::process::Stdio;
    let mut cmd = Command::new("clip");
    cmd.stdin(Stdio::piped());
    comando_oculto(&mut cmd);
    let mut filho = cmd.spawn().map_err(|e| format!("Não foi possível copiar: {e}"))?;
    if let Some(stdin) = filho.stdin.as_mut() {
        stdin
            .write_all(texto.as_bytes())
            .map_err(|e| format!("Não foi possível copiar: {e}"))?;
    }
    let _ = filho.wait();
    Ok(())
}

fn definir_auto_start(ativo: bool) {
    let chave = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
    let mut cmd = Command::new("reg");
    if ativo {
        let exe = std::env::current_exe().unwrap_or_default();
        let valor = format!("\"{}\" --oculto", exe.display());
        cmd.arg("add")
            .arg(chave)
            .arg("/v")
            .arg("EliDisk")
            .arg("/t")
            .arg("REG_SZ")
            .arg("/d")
            .arg(valor)
            .arg("/f");
    } else {
        cmd.arg("delete").arg(chave).arg("/v").arg("EliDisk").arg("/f");
    }
    comando_oculto(&mut cmd);
    let _ = cmd.output();
}


