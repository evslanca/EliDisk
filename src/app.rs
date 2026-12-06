//! Backend do EliDisk: implementa o contrato da UI original e os recursos
//! extras (multi-conta, clonagem, bots, Google Drive, arquivos, categorias,
//! busca inteligente, registro inteligente, diagnóstico e MCP).

use std::io::Read;
use std::path::Path;
use std::process::Command;
use std::sync::{Arc, Mutex};

use base64::Engine as _;
use serde_json::{json, Value};

use crate::domain::config::ConversaSync;
use crate::domain::models::{Arquivo, BotConfig, ContaTelegram};
use crate::domain::{
    agora_ms, caminho_pai, normalizar_caminho_virtual, pasta_dados_padrao, Config,
};
use crate::infra::store::IndexStore;
use crate::services::clone::CloneJob;
use crate::services::mount::{
    comando_oculto, letras_livres, rclone_disponivel, ModoMontagem, Montador,
};
use crate::services::registro::Registro;
use crate::services::telegram::{EstadoLogin, TelegramMock, TelegramService};
use crate::services::telegram_grammers::TelegramGrammers;
use crate::services::transferencia::{caminho_diario, limpar_orfaos, rodando, PedidoTransferencia};
use crate::services::webdav::{WebDavServer, WebDavState};
use crate::services::{bots, diagnostico, drive, sync, winfsp};
use std::collections::HashMap;

const TG_URL: &str = "https://telegram.org";
const MAX_TRANSFERENCIAS_CONTA_HISTORICO: usize = 100;
const MAX_IMPORTAR_BYTES: usize = 25 * 1024 * 1024;
const MAX_IMPORTAR_BASE64_BYTES: usize = ((MAX_IMPORTAR_BYTES + 2) / 3) * 4;

#[derive(Clone)]
struct Atividade {
    tipo: String,
    nome: String,
    feito: u64,
    total: u64,
    expira_ms: u64,
}

/// Job de cópia de um arquivo entre duas contas do Telegram.
///
/// O fluxo tem duas fases encadeadas: baixar da conta de origem para um
/// arquivo temporário e, ao concluir, reenviar da conta de destino para as
/// Mensagens salvas dela. O `tick()` avança o estado a cada 400 ms.
#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct JobConta {
    id: String,
    nome: String,
    caminho_virtual: String,
    origem: String,
    origem_nome: String,
    destino: String,
    destino_nome: String,
    total: u64,
    feito: u64,
    /// "baixando" | "enviando" | "concluida" | "erro" | "cancelada"
    fase: String,
    mensagem: String,
    temp: String,
    id_download: String,
    id_upload: String,
    msg_id_destino: i32,
    criado_ms: u64,
}

#[derive(Clone)]
enum AcaoDesfazer {
    RestaurarMovimento {
        atual: String,
        origem: String,
        descricao: String,
    },
    RestaurarLixeira {
        caminho: String,
        pastas: Vec<String>,
        descricao: String,
    },
    RecolocarNaLixeira {
        caminho: String,
        descricao: String,
    },
    RemoverPastasVazias {
        caminhos: Vec<String>,
        descricao: String,
    },
}

impl AcaoDesfazer {
    fn descricao(&self) -> &str {
        match self {
            Self::RestaurarMovimento { descricao, .. }
            | Self::RestaurarLixeira { descricao, .. }
            | Self::RecolocarNaLixeira { descricao, .. }
            | Self::RemoverPastasVazias { descricao, .. } => descricao,
        }
    }
}

fn pastas_abaixo(store: &IndexStore, caminho: &str) -> Vec<String> {
    let c = normalizar_caminho_virtual(caminho);
    let prefixo = format!("{c}/");
    store
        .pastas
        .iter()
        .filter(|p| p.caminho == c || p.caminho.starts_with(&prefixo))
        .map(|p| p.caminho.clone())
        .collect()
}

fn pastas_ausentes(store: &IndexStore, caminho: &str) -> Vec<String> {
    let mut resultado = Vec::new();
    let mut atual = normalizar_caminho_virtual(caminho);
    while atual != "/" {
        if !store.existe_pasta(&atual) {
            resultado.push(atual.clone());
        }
        atual = caminho_pai(&atual);
    }
    resultado
}

pub struct Backend {
    pub config: Config,
    pub store: Arc<Mutex<IndexStore>>,
    /// Múltiplos adapters Telegram (um por conta com credenciais).
    /// Chave = ID da conta. A conta ativa é `config.conta_ativa`.
    pub telegram: HashMap<String, Box<dyn TelegramService>>,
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
    /// Última varredura de parciais e diários antigos.
    limpeza_orfaos_ms: u64,
    /// Última reconciliação dos IDs de jobs já aplicados.
    ultima_poda_transferencias_ms: u64,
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
    historico_desfazer: Vec<AcaoDesfazer>,
    /// Última escolha do seletor de arquivos (para retentar após resolver conflito sem reabrir o diálogo).
    ultimo_import_lote: Vec<std::path::PathBuf>,
    atividade: Vec<Atividade>,
    /// Jobs de transferência já refletidos no índice/registro (evita duplicar).
    transferencias_aplicadas: std::collections::HashSet<String>,
    /// Cópias de arquivos entre contas do Telegram (download + upload).
    transferencias_contas: Vec<JobConta>,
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
            registro.info(
                "telegram",
                "Sessão salva encontrada: reconectando automaticamente...",
            );
        }
        let mut telegram: HashMap<String, Box<dyn TelegramService>> = HashMap::new();
        // Cria um serviço para cada conta que tenha credenciais; mock para as demais
        for conta in &config.contas {
            let service: Box<dyn TelegramService> =
                if !conta.api_id.trim().is_empty() && !conta.api_hash.trim().is_empty() {
                    match conta.api_id.trim().parse::<i32>() {
                        Ok(api_id) => {
                            let session_dir =
                                std::path::Path::new(&config.pasta_dados).join("sessions");
                            let _ = std::fs::create_dir_all(&session_dir);
                            let session_path = session_dir.join(format!("{}.session", conta.id));
                            Box::new(TelegramGrammers::novo(
                                api_id,
                                conta.api_hash.clone(),
                                session_path,
                            ))
                        }
                        Err(_) => Box::new(TelegramMock::default()),
                    }
                } else {
                    Box::new(TelegramMock::default())
                };
            telegram.insert(conta.id.clone(), service);
        }
        // Garante que a conta ativa tenha um serviço (mock se não existir)
        if !telegram.contains_key(&config.conta_ativa) {
            telegram.insert(
                config.conta_ativa.clone(),
                Box::new(TelegramMock::default()),
            );
        }

        let mut b = Self {
            config,
            store: Arc::new(Mutex::new(store)),
            telegram,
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
            limpeza_orfaos_ms: 0,
            ultima_poda_transferencias_ms: 0,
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
            historico_desfazer: Vec::new(),
            ultimo_import_lote: Vec::new(),
            atividade: Vec::new(),
            transferencias_aplicadas: std::collections::HashSet::new(),
            transferencias_contas: Vec::new(),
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
        // Migra config legado (telefone/api_id/api_hash soltos) para contas
        if b.config.contas.is_empty() && !b.config.telefone.trim().is_empty() {
            b.garantir_conta_legada();
        }
        // Restaura sessão da conta ativa se houver
        let conta_ativa_id = b.config.conta_ativa.clone();
        if let Some(ativa) = b.config.contas.iter().find(|c| c.id == conta_ativa_id) {
            if ativa.sessao_salva {
                b.telegram
                    .get_mut(&conta_ativa_id)
                    .map(|s| s.restaurar_sessao(&ativa.telefone));
            }
        }
        b
    }

    // ---------- utilidades ----------

    fn guardar_desfazer(&mut self, acao: AcaoDesfazer) {
        const LIMITE: usize = 32;
        if self.historico_desfazer.len() == LIMITE {
            self.historico_desfazer.remove(0);
        }
        self.historico_desfazer.push(acao);
    }

    fn desfazer_estado(&self) -> Value {
        json!({
            "disponivel": !self.historico_desfazer.is_empty(),
            "descricao": self.historico_desfazer.last().map(AcaoDesfazer::descricao),
        })
    }

    fn desfazer_ultima(&mut self) -> Result<Value, String> {
        let Some(acao) = self.historico_desfazer.pop() else {
            return Ok(json!({ "ok": false, "descricao": "Nada para desfazer." }));
        };
        let descricao = acao.descricao().to_string();
        let resultado = {
            let mut store = self.store.lock().unwrap();
            let aplicado = match &acao {
                AcaoDesfazer::RestaurarMovimento { atual, origem, .. } => store
                    .mover_para(atual, origem, &self.config.pasta_dados, false)
                    .map(|_| true),
                AcaoDesfazer::RestaurarLixeira {
                    caminho, pastas, ..
                } => {
                    let arquivos = store.restaurar(caminho);
                    let mut alguma_pasta = false;
                    for pasta in pastas {
                        if !store.existe_pasta(pasta) {
                            alguma_pasta |= store.criar_pasta(pasta);
                        } else {
                            alguma_pasta = true;
                        }
                    }
                    Ok(arquivos || alguma_pasta)
                }
                AcaoDesfazer::RecolocarNaLixeira { caminho, .. } => {
                    Ok(store.pasta_para_lixeira(caminho))
                }
                AcaoDesfazer::RemoverPastasVazias { caminhos, .. } => {
                    Ok(store.remover_pastas_vazias(caminhos))
                }
            };
            match aplicado {
                Ok(true) => {
                    store.salvar(&self.config.pasta_dados);
                    Ok(())
                }
                Ok(false) => {
                    Err("A ação não pode ser desfeita porque o caminho mudou.".to_string())
                }
                Err(e) => Err(e),
            }
        };
        if let Err(e) = resultado {
            self.historico_desfazer.push(acao);
            return Err(e);
        }
        self.log("ok", "app", format!("Desfeito: {descricao}"));
        Ok(json!({ "ok": true, "descricao": descricao }))
    }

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
        self.config
            .contas
            .iter()
            .find(|c| c.id == self.config.conta_ativa)
    }

    /// Retorna o serviço Telegram da conta ativa (mutable).
    fn telegram_ativo(&mut self) -> &mut dyn TelegramService {
        // Usa entry API para obter ou criar o serviço atomicamente
        self.telegram
            .entry(self.config.conta_ativa.clone())
            .or_insert_with(|| Box::new(TelegramMock::default()))
            .as_mut()
    }

    /// Retorna o serviço Telegram da conta ativa (imutável).
    fn telegram_ativo_ref(&self) -> Option<&dyn TelegramService> {
        self.telegram
            .get(&self.config.conta_ativa)
            .map(|b| b.as_ref())
    }

    fn atualizar_conta_ativa(&mut self) {
        let telefone = self.config.telefone.clone();
        let salva = self.config.sessao_salva;
        if let Some(c) = self
            .config
            .contas
            .iter_mut()
            .find(|c| c.id == self.config.conta_ativa)
        {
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
        self.telegram_ativo_ref()
            .map(|t| t.estado().conectado())
            .unwrap_or(false)
    }

    fn status(&self) -> &'static str {
        if self.reconectando {
            return "reconectando";
        }
        match self.telegram_ativo_ref().map(|t| t.estado()) {
            Some(EstadoLogin::Desconectado) => {
                if self.sem_rede {
                    "reconectando"
                } else {
                    "desconectado"
                }
            }
            Some(EstadoLogin::AguardandoQr) => "aguardando-qr",
            Some(EstadoLogin::AguardandoCodigo) => "aguardando-codigo",
            Some(EstadoLogin::AguardandoSenha) => "aguardando-senha",
            Some(EstadoLogin::Conectado) => {
                if self.montador.montado() {
                    "montado"
                } else {
                    "conectado"
                }
            }
            None => "desconectado",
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

    /// Estado mínimo usado pela bandeja enquanto a janela está oculta.
    /// Evita reconstruir o snapshot completo do app só para atualizar o menu.
    pub(crate) fn estado_bandeja(&self) -> (bool, &str, bool) {
        let montado = self.montador.montado();
        let letra = if montado { self.montador.letra.as_str() } else { "" };
        (montado, letra, self.conectado())
    }

    pub fn estado_json(&self) -> Value {
        let conectado = self.conectado();
        let store = self.store.lock().unwrap();
        let arquivos: Vec<_> = store.arquivos.iter().filter(|a| !a.lixeira).collect();
        let bytes: u64 = arquivos.iter().map(|a| a.tamanho).sum();
        let mut arquivos_por_pasta: HashMap<&str, usize> = HashMap::new();
        for arquivo in &arquivos {
            if let Some(pasta) = arquivo.caminho.strip_prefix('/').and_then(|c| c.split('/').next()) {
                *arquivos_por_pasta.entry(pasta).or_default() += 1;
            }
        }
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
                let nome = p.caminho.trim_start_matches('/');
                let qtd = arquivos_por_pasta.get(nome).copied().unwrap_or(0);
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
                    "conectada": self.telegram.get(&c.id).map(|t| t.estado().conectado()).unwrap_or(false),
                    "real": self.telegram.get(&c.id).map(|t| t.real()).unwrap_or(false),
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

        let tel = self.telegram_ativo_ref();
        let ativa = self.conta_ativa();
        let mtproto = tel.map(|t| t.real()).unwrap_or(false);
        json!({
            "status": self.status(),
            "user": if conectado {
                json!({
                    "name": ativa.as_ref().map(|c| c.nome.clone()).unwrap_or_else(|| "Conta EliDisk".into()),
                    "phone": tel.map(|t| t.telefone()).unwrap_or(""),
                    "mtproto": mtproto,
                    "contaId": ativa.as_ref().map(|c| c.id.clone()).unwrap_or_default(),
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
            "desfazer": self.desfazer_estado(),
            "winfsp": self.winfsp_ok,
            "channel": { "title": "EliDisk" },
            "miniaturas": miniaturas,
            "previas": { "bytes": self.previas_bytes, "arquivos": self.previas_arquivos },
            "activity": atividades,
            "transferencias": self.telegram_ativo_ref().map(|t| t.transferencias()).unwrap_or_default(),
            "transferenciasContas": &self.transferencias_contas,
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
            "webdav": {
                "porta": self.dav.as_ref().map(|d| d.porta).unwrap_or(0),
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
            self.telegram_ativo().restaurar_sessao(&telefone);
            if self.conectado() {
                self.log("ok", "telegram", "Sessão restaurada automaticamente.");
                self.ao_entrar();
            } else {
                self.log("aviso", "telegram", "Sessão salva não retomada (expirada ou sem rede) — faça login para reconectar.");
            }
        }

        // QR: sonda a cada ~2,5s (mock conecta sozinho; real aguarda o scan).
        let precisa_confirmar_qr = self
            .telegram_ativo_ref()
            .map(|t| {
                t.estado() == &EstadoLogin::AguardandoQr
                    && self.qr_iniciado_ms > 0
                    && agora.saturating_sub(self.qr_iniciado_ms) > 2_500
            })
            .unwrap_or(false);

        if precisa_confirmar_qr {
            let is_real = self.telegram_ativo_ref().map(|t| t.real()).unwrap_or(false);
            match self.telegram_ativo().confirmar_qr() {
                Ok(()) => {
                    self.qr_iniciado_ms = 0;
                    self.qr_data_url = None;
                    if is_real {
                        self.log("ok", "telegram", "QR Code lido — conectado via MTProto.");
                    } else {
                        self.log("ok", "telegram", "QR Code lido (demonstração) — conectado.");
                    }
                    self.ao_entrar();
                }
                Err(_)
                    if self.telegram_ativo_ref().map(|t| t.estado())
                        != Some(&EstadoLogin::AguardandoQr) =>
                {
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
                            mudancas += sync::buscar_mudancas(pasta, &store);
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
                let nome = format!(
                    "index-{}.json",
                    chrono::Local::now().format("%Y%m%d-%H%M%S")
                );
                let _ = std::fs::copy(
                    IndexStore::caminho_indice(&self.config.pasta_dados),
                    backup.join(nome),
                );
                self.log(
                    "ok",
                    "sync",
                    "Backup automático do índice salvo (30s após mudanças).",
                );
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
            let total = self
                .store
                .lock()
                .map(|s| s.arquivos.iter().filter(|a| !a.lixeira).count())
                .unwrap_or(0) as u64;
            if self.miniaturas_feitos < total {
                self.miniaturas_feitos = (self.miniaturas_feitos + 3).min(total);
            }
        } else {
            self.miniaturas_feitos = 0;
        }

        self.atividade.retain(|a| a.expira_ms > agora);
        self.sincronizar_transferencias();
        self.processar_transferencias_contas();
        if agora.saturating_sub(self.limpeza_orfaos_ms) >= 60 * 60 * 1000 {
            limpar_orfaos(&self.config.pasta_dados);
            self.limpeza_orfaos_ms = agora;
        }
        if agora.saturating_sub(self.ultima_poda_transferencias_ms) >= 60_000 {
            let ids_presentes: std::collections::HashSet<String> = self
                .telegram
                .values()
                .flat_map(|servico| servico.transferencias().into_iter().map(|p| p.id))
                .collect();
            self.transferencias_aplicadas
                .retain(|id| ids_presentes.contains(id));
            self.ultima_poda_transferencias_ms = agora;
        }
    }

    /// Reflete no índice e no registro o resultado dos jobs de transferência.
    fn sincronizar_transferencias(&mut self) {
        let atuais = self
            .telegram_ativo_ref()
            .map(|t| t.transferencias())
            .unwrap_or_default();
        for t in &atuais {
            if t.status == "rodando" {
                continue;
            }
            if !self.transferencias_aplicadas.insert(t.id.clone()) {
                continue;
            }
            match t.status.as_str() {
                "concluida" if t.direcao == "enviar" => {
                    let mut store = self.store.lock().unwrap();
                    if let Some(a) = store
                        .arquivos
                        .iter_mut()
                        .find(|a| a.caminho == t.caminho_virtual)
                    {
                        a.msg_id = t.msg_id;
                        a.origem = "telegram".into();
                        if a.conversa.is_empty() {
                            a.conversa = t.conversa.clone();
                        }
                        a.atualizado_ms = agora_ms();
                        store.salvar(&self.config.pasta_dados);
                    }
                    drop(store);
                    self.log(
                        "ok",
                        "telegram",
                        format!("Enviado ao Telegram: \"{}\" (msg {}).", t.nome, t.msg_id),
                    );
                }
                "concluida" => {
                    self.log(
                        "ok",
                        "telegram",
                        format!("Baixado do Telegram: \"{}\".", t.nome),
                    );
                }
                "erro" => {
                    self.log(
                        "aviso",
                        "telegram",
                        format!("Transferência de \"{}\" falhou: {}", t.nome, t.mensagem),
                    );
                }
                "cancelada" => {
                    self.log(
                        "info",
                        "telegram",
                        format!("Transferência de \"{}\" cancelada — pode retomar.", t.nome),
                    );
                }
                _ => {}
            }
        }
    }

    // ---------- transferência de arquivos entre contas do Telegram ----------

    /// Inicia a cópia de um arquivo que está no Telegram de uma conta para outra.
    fn iniciar_transferencia_conta(
        &mut self,
        caminho: &str,
        origem_id: &str,
        destino_id: &str,
    ) -> Result<Value, String> {
        if origem_id.trim().is_empty() || destino_id.trim().is_empty() {
            return Err("Escolha a conta de origem e a conta de destino.".into());
        }
        if origem_id == destino_id {
            return Err("Escolha contas diferentes para origem e destino.".into());
        }
        let origem_nome = self
            .config
            .contas
            .iter()
            .find(|c| c.id == origem_id)
            .map(|c| c.nome.clone())
            .ok_or_else(|| "Conta de origem não encontrada.".to_string())?;
        let destino_nome = self
            .config
            .contas
            .iter()
            .find(|c| c.id == destino_id)
            .map(|c| c.nome.clone())
            .ok_or_else(|| "Conta de destino não encontrada.".to_string())?;
        let arq = {
            let store = self.store.lock().unwrap();
            store.por_caminho(caminho).cloned()
        }
        .ok_or_else(|| "Arquivo não encontrado no índice.".to_string())?;
        if arq.msg_id <= 0 {
            return Err("Este arquivo ainda não está no Telegram (envie primeiro).".into());
        }
        let origem_ok = self.garantir_conta_conectada(origem_id);
        let destino_ok = self.garantir_conta_conectada(destino_id);
        if !origem_ok {
            return Err(format!(
                "A conta de origem ({origem_nome}) não está conectada."
            ));
        }
        if !destino_ok {
            return Err(format!(
                "A conta de destino ({destino_nome}) não está conectada. Ative-a e faça login."
            ));
        }
        if self.transferencias_contas.iter().any(|j| {
            j.caminho_virtual == arq.caminho
                && j.origem == origem_id
                && j.destino == destino_id
                && matches!(j.fase.as_str(), "baixando" | "enviando")
        }) {
            return Err("Já existe uma transferência deste arquivo entre essas contas.".into());
        }

        let id = crate::domain::novo_id("ctf");
        let dir = Path::new(&self.config.pasta_dados)
            .join("transferencias")
            .join("entre_contas");
        let _ = std::fs::create_dir_all(&dir);
        let sanit = |s: &str| -> String {
            s.chars()
                .map(|ch| {
                    if ch.is_ascii_alphanumeric() || ch == '.' || ch == '-' || ch == '_' {
                        ch
                    } else {
                        '_'
                    }
                })
                .collect()
        };
        let temp = dir
            .join(format!(
                "{}_{}_{}",
                sanit(origem_id),
                sanit(destino_id),
                sanit(&arq.nome)
            ))
            .to_string_lossy()
            .to_string();
        let blob = IndexStore::caminho_blob_por_nome(&self.config.pasta_dados, &arq.blob, &arq.id);
        let id_download = crate::domain::novo_id("trf");
        let pedido = PedidoTransferencia {
            id: id_download.clone(),
            direcao: "receber".into(),
            nome: arq.nome.clone(),
            caminho_virtual: arq.caminho.clone(),
            caminho_local: temp.clone(),
            cache_local: blob.to_string_lossy().to_string(),
            conversa: if arq.conversa.is_empty() {
                "salvas".into()
            } else {
                arq.conversa.clone()
            },
            total: arq.tamanho,
            msg_id: arq.msg_id,
            pasta_dados: self.config.pasta_dados.clone(),
            chave: format!("{}-{}", arq.hash_simples, arq.tamanho),
        };
        self.telegram
            .get_mut(origem_id)
            .ok_or_else(|| "Serviço da conta de origem indisponível.".to_string())?
            .transferir_iniciar(pedido)?;

        let job = JobConta {
            id: id.clone(),
            nome: arq.nome.clone(),
            caminho_virtual: arq.caminho.clone(),
            origem: origem_id.to_string(),
            origem_nome: origem_nome.clone(),
            destino: destino_id.to_string(),
            destino_nome: destino_nome.clone(),
            total: arq.tamanho,
            feito: 0,
            fase: "baixando".into(),
            mensagem: "Baixando da conta de origem...".into(),
            temp,
            id_download,
            id_upload: String::new(),
            msg_id_destino: 0,
            criado_ms: agora_ms(),
        };
        self.transferencias_contas.push(job);
        self.log(
            "info",
            "telegram",
            format!(
                "Transferindo \"{}\" de {origem_nome} para {destino_nome}...",
                arq.nome
            ),
        );
        Ok(json!({ "id": id }))
    }

    /// Avança os jobs de cópia entre contas: ao terminar o download, dispara o
    /// upload na conta de destino; ao terminar o upload, conclui e limpa o
    /// arquivo temporário.
    fn processar_transferencias_contas(&mut self) {
        if self.transferencias_contas.is_empty() {
            return;
        }
        let mut uploads: Vec<(String, PedidoTransferencia)> = Vec::new();
        let mut finalizados: Vec<(String, bool)> = Vec::new();

        for job in self.transferencias_contas.iter_mut() {
            let prog = match job.fase.as_str() {
                "baixando" => self
                    .telegram
                    .get(&job.origem)
                    .map(|t| t.transferencias())
                    .unwrap_or_default()
                    .into_iter()
                    .find(|p| p.id == job.id_download),
                "enviando" => self
                    .telegram
                    .get(&job.destino)
                    .map(|t| t.transferencias())
                    .unwrap_or_default()
                    .into_iter()
                    .find(|p| p.id == job.id_upload),
                _ => None,
            };
            let Some(p) = prog else { continue };
            job.feito = p.feito;
            job.total = p.total.max(job.total);
            if p.status == "rodando" {
                continue;
            }
            match (job.fase.as_str(), p.status.as_str()) {
                ("baixando", "concluida") => {
                    let pedido = PedidoTransferencia {
                        id: crate::domain::novo_id("trf"),
                        direcao: "enviar".into(),
                        nome: job.nome.clone(),
                        caminho_virtual: job.caminho_virtual.clone(),
                        caminho_local: job.temp.clone(),
                        cache_local: String::new(),
                        conversa: "salvas".into(),
                        total: job.total,
                        msg_id: 0,
                        pasta_dados: self.config.pasta_dados.clone(),
                        chave: format!("ctf-{}-{}", job.id, job.total),
                    };
                    uploads.push((job.id.clone(), pedido));
                }
                ("baixando", "erro") => {
                    job.fase = "erro".into();
                    job.mensagem = p.mensagem.clone();
                    finalizados.push((job.id.clone(), false));
                }
                ("baixando", "cancelada") => {
                    job.fase = "cancelada".into();
                    job.mensagem = p.mensagem.clone();
                }
                ("enviando", "concluida") => {
                    job.fase = "concluida".into();
                    job.feito = job.total;
                    job.msg_id_destino = p.msg_id;
                    job.mensagem = "Concluída.".into();
                    finalizados.push((job.id.clone(), true));
                }
                ("enviando", "erro") => {
                    job.fase = "erro".into();
                    job.mensagem = p.mensagem.clone();
                    finalizados.push((job.id.clone(), false));
                }
                ("enviando", "cancelada") => {
                    job.fase = "cancelada".into();
                    job.mensagem = p.mensagem.clone();
                }
                _ => {}
            }
        }

        for (job_id, pedido) in uploads {
            let destino = self
                .transferencias_contas
                .iter()
                .find(|j| j.id == job_id)
                .map(|j| j.destino.clone())
                .unwrap_or_default();
            let id_upload = pedido.id.clone();
            let resultado = match self.telegram.get_mut(&destino) {
                Some(servico) => servico.transferir_iniciar(pedido),
                None => Err("Serviço da conta de destino indisponível.".to_string()),
            };
            if let Some(job) = self
                .transferencias_contas
                .iter_mut()
                .find(|j| j.id == job_id)
            {
                match resultado {
                    Ok(()) => {
                        job.fase = "enviando".into();
                        job.id_upload = id_upload;
                        job.feito = 0;
                        job.mensagem = "Enviando para a conta de destino...".into();
                    }
                    Err(e) => {
                        job.fase = "erro".into();
                        job.mensagem = e;
                        finalizados.push((job_id.clone(), false));
                    }
                }
            }
        }

        for (job_id, ok) in finalizados {
            let Some(job) = self.transferencias_contas.iter().find(|j| j.id == job_id) else {
                continue;
            };
            let nome = job.nome.clone();
            let origem_nome = job.origem_nome.clone();
            let destino_nome = job.destino_nome.clone();
            let mensagem = job.mensagem.clone();
            let temp = job.temp.clone();
            if ok {
                let _ = std::fs::remove_file(&temp);
                let _ = std::fs::remove_file(format!("{temp}.part"));
                self.log(
                    "ok",
                    "telegram",
                    format!("Copiado \"{nome}\" de {origem_nome} para {destino_nome}."),
                );
                self.atividade.push(Atividade {
                    tipo: "Conta".into(),
                    nome: format!("{nome}: {origem_nome} → {destino_nome}"),
                    feito: 1,
                    total: 1,
                    expira_ms: agora_ms() + 20_000,
                });
            } else {
                self.log(
                    "aviso",
                    "telegram",
                    format!("Cópia de \"{nome}\" entre contas falhou: {mensagem}"),
                );
            }
        }
        self.podar_historico_transferencias_contas();
    }

    /// Limita o histórico das cópias entre contas e descarta seus temporários antigos.
    fn podar_historico_transferencias_contas(&mut self) {
        let concluidas = self
            .transferencias_contas
            .iter()
            .filter(|job| !matches!(job.fase.as_str(), "baixando" | "enviando"))
            .count();
        let remover = concluidas.saturating_sub(MAX_TRANSFERENCIAS_CONTA_HISTORICO);
        if remover == 0 {
            return;
        }

        let mut removidos = std::collections::HashSet::with_capacity(remover);
        let mut vistas = 0;
        for job in &self.transferencias_contas {
            if matches!(job.fase.as_str(), "baixando" | "enviando") {
                continue;
            }
            vistas += 1;
            if vistas <= remover {
                removidos.insert(job.id.clone());
                let _ = std::fs::remove_file(&job.temp);
                let _ = std::fs::remove_file(format!("{}.part", job.temp));
                let _ = std::fs::remove_file(caminho_diario(
                    &self.config.pasta_dados,
                    &format!("ctf-{}-{}", job.id, job.total),
                ));
            }
        }
        self.transferencias_contas
            .retain(|job| !removidos.contains(&job.id));
    }

    /// Cancela a fase atual de um job entre contas.
    fn cancelar_transferencia_conta(&mut self, id: &str) {
        let alvo = self
            .transferencias_contas
            .iter()
            .find(|j| j.id == id)
            .map(|j| {
                if j.fase == "baixando" {
                    (j.origem.clone(), j.id_download.clone())
                } else {
                    (j.destino.clone(), j.id_upload.clone())
                }
            });
        if let Some((conta, sub)) = alvo {
            if let Some(servico) = self.telegram.get_mut(&conta) {
                servico.transferir_cancelar(&sub);
            }
        }
        if let Some(job) = self.transferencias_contas.iter_mut().find(|j| j.id == id) {
            if matches!(job.fase.as_str(), "baixando" | "enviando") {
                job.mensagem = "Cancelando...".into();
            }
        }
        self.log(
            "info",
            "telegram",
            "Cancelamento da cópia entre contas solicitado.",
        );
    }

    /// Retoma um job entre contas cancelado ou com erro.
    fn retomar_transferencia_conta(&mut self, id: &str) -> Result<Value, String> {
        let (origem, destino, nome, caminho_virtual, total, temp) = {
            let Some(job) = self.transferencias_contas.iter().find(|j| j.id == id) else {
                return Err("Transferência não encontrada.".into());
            };
            if matches!(job.fase.as_str(), "baixando" | "enviando") {
                return Ok(json!({ "jaRodando": true }));
            }
            (
                job.origem.clone(),
                job.destino.clone(),
                job.nome.clone(),
                job.caminho_virtual.clone(),
                job.total,
                job.temp.clone(),
            )
        };
        if !self.garantir_conta_conectada(&origem) {
            return Err("A conta de origem não está conectada.".into());
        }
        if !self.garantir_conta_conectada(&destino) {
            return Err("A conta de destino não está conectada.".into());
        }
        let temp_completo = total > 0
            && std::fs::metadata(&temp)
                .map(|m| m.len() >= total)
                .unwrap_or(false);
        if temp_completo {
            // A fase de download já terminou: só falta reenviar.
            let pedido = PedidoTransferencia {
                id: crate::domain::novo_id("trf"),
                direcao: "enviar".into(),
                nome: nome.clone(),
                caminho_virtual: caminho_virtual.clone(),
                caminho_local: temp,
                cache_local: String::new(),
                conversa: "salvas".into(),
                total,
                msg_id: 0,
                pasta_dados: self.config.pasta_dados.clone(),
                chave: format!("ctf-{id}-{total}"),
            };
            let id_upload = pedido.id.clone();
            self.telegram
                .get_mut(&destino)
                .ok_or_else(|| "Serviço da conta de destino indisponível.".to_string())?
                .transferir_iniciar(pedido)?;
            if let Some(job) = self.transferencias_contas.iter_mut().find(|j| j.id == id) {
                job.fase = "enviando".into();
                job.id_upload = id_upload;
                job.feito = 0;
                job.mensagem = "Enviando para a conta de destino...".into();
            }
        } else {
            // Recomeça o download reaproveitando o `.part`.
            let arq = {
                let store = self.store.lock().unwrap();
                store.por_caminho(&caminho_virtual).cloned()
            }
            .ok_or_else(|| "Arquivo não encontrado no índice.".to_string())?;
            if arq.msg_id <= 0 {
                return Err("Este arquivo ainda não está no Telegram (envie primeiro).".into());
            }
            let blob = IndexStore::caminho_blob_por_nome(&self.config.pasta_dados, &arq.blob, &arq.id);
            let pedido = PedidoTransferencia {
                id: crate::domain::novo_id("trf"),
                direcao: "receber".into(),
                nome: nome.clone(),
                caminho_virtual: caminho_virtual.clone(),
                caminho_local: temp,
                cache_local: blob.to_string_lossy().to_string(),
                conversa: if arq.conversa.is_empty() {
                    "salvas".into()
                } else {
                    arq.conversa.clone()
                },
                total,
                msg_id: arq.msg_id,
                pasta_dados: self.config.pasta_dados.clone(),
                chave: format!("{}-{}", arq.hash_simples, arq.tamanho),
            };
            let id_download = pedido.id.clone();
            self.telegram
                .get_mut(&origem)
                .ok_or_else(|| "Serviço da conta de origem indisponível.".to_string())?
                .transferir_iniciar(pedido)?;
            if let Some(job) = self.transferencias_contas.iter_mut().find(|j| j.id == id) {
                job.fase = "baixando".into();
                job.id_download = id_download;
                job.feito = 0;
                job.mensagem = "Baixando da conta de origem...".into();
            }
        }
        self.log(
            "info",
            "telegram",
            format!("Retomando cópia de \"{nome}\" entre contas..."),
        );
        Ok(json!(true))
    }

    /// Remove um job terminado da lista e apaga o temporário.
    fn limpar_transferencia_conta(&mut self, id: &str) {
        let alvo = self
            .transferencias_contas
            .iter()
            .find(|j| j.id == id && j.fase != "baixando" && j.fase != "enviando")
            .map(|j| (j.temp.clone(), j.total));
        if let Some((temp, total)) = alvo {
            let _ = std::fs::remove_file(&temp);
            let _ = std::fs::remove_file(format!("{temp}.part"));
            let _ = std::fs::remove_file(caminho_diario(
                &self.config.pasta_dados,
                &format!("ctf-{id}-{total}"),
            ));
            self.transferencias_contas.retain(|j| j.id != id);
        }
    }

    /// Arquivos que já estão no Telegram (têm `msg_id`), para o seletor da UI.
    fn conta_arquivos_json(&self, busca: &str) -> Value {
        let termo = busca.trim().to_lowercase();
        let store = self.store.lock().unwrap();
        let mut itens: Vec<&Arquivo> = store
            .arquivos
            .iter()
            .filter(|a| {
                !a.lixeira
                    && a.msg_id > 0
                    && (termo.is_empty()
                        || a.nome.to_lowercase().contains(&termo)
                        || a.caminho.to_lowercase().contains(&termo))
            })
            .collect();
        itens.sort_by(|a, b| {
            b.atualizado_ms
                .cmp(&a.atualizado_ms)
                .then_with(|| a.nome.to_lowercase().cmp(&b.nome.to_lowercase()))
        });
        let lista: Vec<Value> = itens.iter().take(400).map(|a| arquivo_json(a)).collect();
        json!(lista)
    }

    /// Coloca um arquivo do índice na fila de envio para o Telegram.
    fn iniciar_envio_arquivo(&mut self, arq: &Arquivo) {
        if !self.conectado() {
            return;
        }
        let blob = IndexStore::caminho_blob_por_nome(&self.config.pasta_dados, &arq.blob, &arq.id);
        if !blob.is_file() {
            return;
        }
        let total = std::fs::metadata(&blob)
            .map(|m| m.len())
            .unwrap_or(arq.tamanho);
        let pedido = PedidoTransferencia {
            id: crate::domain::novo_id("trf"),
            direcao: "enviar".into(),
            nome: arq.nome.clone(),
            caminho_virtual: arq.caminho.clone(),
            caminho_local: blob.to_string_lossy().to_string(),
            cache_local: String::new(),
            conversa: if arq.conversa.is_empty() {
                "salvas".into()
            } else {
                arq.conversa.clone()
            },
            total,
            msg_id: arq.msg_id,
            pasta_dados: self.config.pasta_dados.clone(),
            chave: format!("{}-{}", arq.hash_simples, total),
        };
        match self.telegram_ativo().transferir_iniciar(pedido) {
            Ok(()) => self.log(
                "info",
                "telegram",
                format!(
                    "Enviando \"{}\" em chunks ({})...",
                    arq.nome,
                    crate::domain::tamanho_humano(total)
                ),
            ),
            Err(e) => self.log(
                "aviso",
                "telegram",
                format!("Envio de \"{}\" não iniciado: {e}", arq.nome),
            ),
        }
    }

    /// Inicia o download de um arquivo do Telegram para um caminho local.
    fn iniciar_download_arquivo(&mut self, arq: &Arquivo, destino: &str) -> Result<(), String> {
        let cache = IndexStore::caminho_blob_por_nome(&self.config.pasta_dados, &arq.blob, &arq.id);
        let pedido = PedidoTransferencia {
            id: crate::domain::novo_id("trf"),
            direcao: "receber".into(),
            nome: arq.nome.clone(),
            caminho_virtual: arq.caminho.clone(),
            caminho_local: destino.to_string(),
            cache_local: cache.to_string_lossy().to_string(),
            conversa: if arq.conversa.is_empty() {
                "salvas".into()
            } else {
                arq.conversa.clone()
            },
            total: arq.tamanho,
            msg_id: arq.msg_id,
            pasta_dados: self.config.pasta_dados.clone(),
            chave: format!("{}-{}", arq.hash_simples, arq.tamanho),
        };
        self.telegram_ativo().transferir_iniciar(pedido)?;
        self.log(
            "info",
            "telegram",
            format!("Baixando \"{}\" em chunks para {destino}...", arq.nome),
        );
        Ok(())
    }

    fn iniciar_sync(&mut self, origem: &str) {
        self.sync_rodando = true;
        self.sync_inicio_ms = agora_ms();
        self.log("sync", "sync", format!("Sincronização {origem} iniciada."));
    }

    fn ao_entrar(&mut self) {
        self.config.telefone = self
            .telegram_ativo_ref()
            .map(|t| t.telefone())
            .unwrap_or("")
            .to_string();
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
            if self.telegram_ativo_ref().map(|t| t.real()).unwrap_or(false) {
                "Conectado ao Telegram (MTProto)."
            } else {
                "Conectado ao Telegram (modo demonstração)."
            },
        );
        if !self.config.montar_auto {
            self.log(
                "info",
                "montagem",
                "Montagem automática desligada nas Opções.",
            );
            return;
        }
        // Primeira montagem sem WinFsp: instala sozinho uma vez (como o original).
        if !self.winfsp_ok && !self.config.winfsp_perguntado {
            self.config.winfsp_perguntado = true;
            self.config.salvar();
            self.log(
                "info",
                "montagem",
                "Primeira montagem: instalando o WinFsp automaticamente...",
            );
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
            self.log(
                "erro",
                "montagem",
                format!("Falha na montagem automática: {e}"),
            );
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
        if self
            .telegram_ativo_ref()
            .map(|t| t.transferencias())
            .unwrap_or_default()
            .iter()
            .any(rodando)
        {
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
            "desfazerAcao" => self.desfazer_ultima(),
            "logJs" => {
                let m = a0.and_then(|v| v.as_str()).unwrap_or("");
                if !m.is_empty() {
                    self.log("info", "app", format!("JS: {m}"));
                }
                Ok(json!(true))
            }

            "enviarCodigo" => {
                let bruto = a0.and_then(|v| v.as_str()).unwrap_or("");
                let telefone = normalizar_telefone(bruto).ok_or_else(|| {
                    "Número de telefone inválido. Digite com DDD, ex.: +55 00 00000-0000"
                        .to_string()
                })?;
                self.telegram_ativo().iniciar_codigo(&telefone)?;
                self.config.telefone = telefone.clone();
                self.config.salvar();
                self.log(
                    "info",
                    "telegram",
                    if self.telegram_ativo_ref().map(|t| t.real()).unwrap_or(false) {
                        format!("Código de login solicitado via MTProto para {telefone}.")
                    } else {
                        format!("Código de login solicitado para {telefone} (demonstração).")
                    },
                );
                Ok(json!({ "viaApp": true }))
            }

            "entrar" => {
                let codigo = a0.and_then(|v| v.as_str()).unwrap_or("");
                self.telegram_ativo().confirmar_codigo(codigo)?;
                if self.telegram_ativo_ref().map(|t| t.estado())
                    == Some(&EstadoLogin::AguardandoSenha)
                {
                    self.log(
                        "info",
                        "telegram",
                        "Conta com verificação em duas etapas: aguardando senha.",
                    );
                    return Ok(json!({ "needPassword": true }));
                }
                self.ao_entrar();
                Ok(json!({ "needPassword": false }))
            }

            "senha" => {
                let senha = a0.and_then(|v| v.as_str()).unwrap_or("");
                self.telegram_ativo().confirmar_senha(senha)?;
                self.ao_entrar();
                Ok(json!(true))
            }

            "qrIniciar" => {
                let token = self.telegram_ativo().iniciar_qr()?;
                self.qr_data_url = gerar_qr_data_url(&token);
                self.qr_iniciado_ms = agora_ms();
                self.log(
                    "info",
                    "telegram",
                    if self.telegram_ativo_ref().map(|t| t.real()).unwrap_or(false) {
                        "QR Code gerado via MTProto — escaneie com o celular para conectar."
                    } else {
                        "QR Code gerado (demonstração: conecta sozinho em alguns segundos)."
                    },
                );
                Ok(json!(true))
            }

            "qrCancelar" => {
                self.telegram_ativo().cancelar_qr();
                self.qr_data_url = None;
                self.qr_iniciado_ms = 0;
                Ok(json!(true))
            }

            "pararReconexao" => {
                self.telegram_ativo().sair();
                self.qr_data_url = None;
                self.qr_iniciado_ms = 0;
                self.sem_rede = false;
                self.reconectando = false;
                self.desmontar_interno();
                self.log(
                    "aviso",
                    "telegram",
                    "Reconexão parada. Faça login novamente.",
                );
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
                    self.log(
                        "info",
                        "montagem",
                        "Primeira montagem: instalando o WinFsp automaticamente...",
                    );
                    match winfsp::instalar() {
                        Ok(()) => {
                            self.winfsp_ok = true;
                            self.log("ok", "montagem", "WinFsp instalado na primeira montagem.");
                        }
                        Err(e) => {
                            self.log("aviso", "montagem", format!("WinFsp não instalado: {e}"))
                        }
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
                self.log(
                    "info",
                    "montagem",
                    "Instalando o WinFsp... confirme a permissão do Windows.",
                );
                winfsp::instalar()?;
                self.winfsp_ok = winfsp::instalado();
                self.winfsp_ms = agora_ms();
                self.log(
                    "ok",
                    "montagem",
                    "WinFsp instalado: unidade sem limite de 50 MB.",
                );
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
                    let nome = format!(
                        "index-{}.json",
                        chrono::Local::now().format("%Y%m%d-%H%M%S")
                    );
                    let arq = backup.join(nome);
                    let _ =
                        std::fs::copy(IndexStore::caminho_indice(&self.config.pasta_dados), &arq);
                    arq.display().to_string()
                };
                self.log(
                    "ok",
                    "sync",
                    format!("Índice salvo no Telegram (backup local: {destino})."),
                );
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
                                novas.push(ConversaSync {
                                    key: k.to_string(),
                                    on,
                                });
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
                        if auto {
                            "Sincronização automática ligada (15 min)."
                        } else {
                            "Sincronização automática desligada."
                        },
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
                self.log(
                    "info",
                    "sync",
                    "Busca de mudanças: nada novo (modo demonstração).",
                );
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
                self.telegram_ativo().sair();
                self.qr_data_url = None;
                self.qr_iniciado_ms = 0;
                self.reconectando = false;
                self.config.sessao_salva = false;
                if let Some(c) = self
                    .config
                    .contas
                    .iter_mut()
                    .find(|c| c.id == self.config.conta_ativa)
                {
                    c.sessao_salva = false;
                }
                self.config.salvar();
                self.log(
                    "aviso",
                    "telegram",
                    "Sessão encerrada. Os arquivos continuam no Telegram.",
                );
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
                if !url_http_valida(url) {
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
            "botSincronizarComandos" => {
                self.bot_sincronizar(a0.and_then(|v| v.as_str()).unwrap_or(""))
            }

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
                let remote = o
                    .get("remote")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let caminho = o
                    .get("caminho")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let destino = o
                    .get("destino")
                    .and_then(|v| v.as_str())
                    .unwrap_or("/Google Drive")
                    .to_string();
                if caminho.trim().is_empty() {
                    return Err("Escolha uma pasta/arquivo do Google Drive.".into());
                }
                let resultado = {
                    let mut store = self.store.lock().unwrap();
                    drive::copiar_para_telegram(
                        &self.config,
                        &mut store,
                        &remote,
                        &caminho,
                        &destino,
                    )?
                };
                let copiados = resultado
                    .get("copiados")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0);
                self.log(
                    "ok",
                    "drive",
                    format!("Google Drive → Telegram: {copiados} arquivo(s) em {destino}."),
                );
                self.atividade.push(Atividade {
                    tipo: "Drive".into(),
                    nome: format!("{copiados} arquivo(s) do Drive"),
                    feito: copiados,
                    total: copiados,
                    expira_ms: agora_ms() + 20_000,
                });
                Ok(resultado)
            }
            "driveTransferir" => {
                let o = a0.cloned().unwrap_or_else(|| json!({}));
                let origem_remote = o.get("origemRemote").and_then(|v| v.as_str()).unwrap_or("");
                let origem_caminho = o
                    .get("origemCaminho")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let destino_remote = o
                    .get("destinoRemote")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let destino_caminho = o
                    .get("destinoCaminho")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let mover = o.get("mover").and_then(|v| v.as_bool()).unwrap_or(false);
                let resultado = drive::transferir_entre_remotes(
                    &self.config,
                    origem_remote,
                    origem_caminho,
                    destino_remote,
                    destino_caminho,
                    mover,
                )?;
                let transferidos = resultado
                    .get("transferidos")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0);
                let bytes = resultado.get("bytes").and_then(|v| v.as_u64()).unwrap_or(0);
                let acao = if mover { "Movidos" } else { "Copiados" };
                let destino = resultado
                    .get("destino")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                self.log(
                    "ok",
                    "drive",
                    format!(
                        "{acao}: {transferidos} arquivo(s), {} em {destino}.",
                        crate::domain::tamanho_humano(bytes)
                    ),
                );
                self.atividade.push(Atividade {
                    tipo: "Drive".into(),
                    nome: format!("{transferidos} arquivo(s) entre drives"),
                    feito: transferidos,
                    total: transferidos,
                    expira_ms: agora_ms() + 20_000,
                });
                Ok(resultado)
            }
            "driveConfigurar" => {
                drive::configurar(&self.config)?;
                self.log(
                    "info",
                    "drive",
                    "Assistente `rclone config` aberto em uma janela.",
                );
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
                self.log(
                    "ok",
                    "drive",
                    format!(
                        "Google Drive configurado: {}:{}",
                        self.config.drive_remote, self.config.drive_pasta
                    ),
                );
                Ok(json!(true))
            }

            // ---------- arquivos ----------
            "arquivosListar" => self.arquivos_listar(a0),
            "desfazerEstado" => Ok(self.desfazer_estado()),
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
                if normalizar_caminho_virtual(caminho) != normalizar_caminho_virtual(&resultado) {
                    self.guardar_desfazer(AcaoDesfazer::RestaurarMovimento {
                        atual: resultado.clone(),
                        origem: caminho.to_string(),
                        descricao: format!(
                            "Renomear para {}",
                            resultado.rsplit('/').next().unwrap_or(&resultado)
                        ),
                    });
                }
                self.log("ok", "app", format!("Renomeado: {caminho} → {resultado}"));
                Ok(json!(resultado))
            }
            "arquivoExcluir" => {
                let caminho = a0.and_then(|v| v.as_str()).unwrap_or("");
                let (ok, eh_pasta, pastas) = {
                    let mut store = self.store.lock().unwrap();
                    let normalizado = normalizar_caminho_virtual(caminho);
                    let eh_pasta = store.pastas.iter().any(|p| p.caminho == normalizado)
                        || store
                            .arquivos
                            .iter()
                            .any(|a| a.caminho.starts_with(&format!("{normalizado}/")));
                    let pastas = if eh_pasta {
                        pastas_abaixo(&store, &normalizado)
                    } else {
                        Vec::new()
                    };
                    let ok = if eh_pasta {
                        store.pasta_para_lixeira(caminho)
                    } else {
                        store.mover_para_lixeira(caminho)
                    };
                    store.salvar(&self.config.pasta_dados);
                    (ok, eh_pasta, pastas)
                };
                if ok {
                    self.guardar_desfazer(AcaoDesfazer::RestaurarLixeira {
                        caminho: normalizar_caminho_virtual(caminho),
                        pastas,
                        descricao: format!(
                            "Mover {} para a lixeira",
                            caminho.rsplit('/').next().unwrap_or(caminho)
                        ),
                    });
                    self.log(
                        "aviso",
                        "app",
                        format!(
                            "{} para a lixeira: {caminho}",
                            if eh_pasta {
                                "Pasta movida"
                            } else {
                                "Arquivo movido"
                            }
                        ),
                    );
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
                    self.guardar_desfazer(AcaoDesfazer::RecolocarNaLixeira {
                        caminho: normalizar_caminho_virtual(caminho),
                        descricao: format!(
                            "Restaurar {}",
                            caminho.rsplit('/').next().unwrap_or(caminho)
                        ),
                    });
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
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|v| v.as_str().map(|s| s.to_string()))
                            .collect()
                    })
                    .unwrap_or_default();
                let ok = {
                    let mut store = self.store.lock().unwrap();
                    let ok = store.definir_tags(caminho, tags.clone());
                    store.salvar(&self.config.pasta_dados);
                    ok
                };
                if ok {
                    self.log(
                        "ok",
                        "app",
                        format!("Tags de {caminho}: {}", tags.join(", ")),
                    );
                }
                Ok(json!(ok))
            }
            "transferenciasListar" => Ok(json!(self
                .telegram_ativo_ref()
                .map(|t| t.transferencias())
                .unwrap_or_default())),
            "transferenciaCancelar" => {
                let id = a0.and_then(|v| v.as_str()).unwrap_or("");
                self.telegram_ativo().transferir_cancelar(id);
                self.log(
                    "info",
                    "telegram",
                    "Cancelamento de transferência solicitado.",
                );
                Ok(json!(true))
            }
            "transferenciaLimpar" => {
                let id = a0.and_then(|v| v.as_str()).unwrap_or("");
                self.transferencias_aplicadas.remove(id);
                self.telegram_ativo().transferir_limpar(id);
                Ok(json!(true))
            }
            "contaArquivos" => {
                let o = a0.cloned().unwrap_or_else(|| json!({}));
                let busca = o.get("busca").and_then(|v| v.as_str()).unwrap_or("");
                Ok(self.conta_arquivos_json(busca))
            }
            "contaTransferir" => {
                let o = a0.cloned().unwrap_or_else(|| json!({}));
                let caminho = o.get("caminho").and_then(|v| v.as_str()).unwrap_or("");
                let origem = o.get("origem").and_then(|v| v.as_str()).unwrap_or("");
                let destino = o.get("destino").and_then(|v| v.as_str()).unwrap_or("");
                self.iniciar_transferencia_conta(caminho, origem, destino)
            }
            "contasTransferencias" => Ok(json!(self.transferencias_contas)),
            "contaTransferirCancelar" => {
                let id = a0.and_then(|v| v.as_str()).unwrap_or("");
                self.cancelar_transferencia_conta(id);
                Ok(json!(true))
            }
            "contaTransferirRetomar" => {
                let id = a0.and_then(|v| v.as_str()).unwrap_or("");
                self.retomar_transferencia_conta(id)
            }
            "contaTransferirLimpar" => {
                let id = a0.and_then(|v| v.as_str()).unwrap_or("");
                self.limpar_transferencia_conta(id);
                Ok(json!(true))
            }
            "arquivoEnviar" => {
                let caminho = a0.and_then(|v| v.as_str()).unwrap_or("");
                if !self.conectado() {
                    return Err("Conecte-se ao Telegram para enviar arquivos.".to_string());
                }
                let arq = {
                    let store = self.store.lock().unwrap();
                    store.por_caminho(caminho).cloned()
                };
                let Some(arq) = arq else {
                    return Err("Arquivo não encontrado no índice.".to_string());
                };
                if let Some(t) = self
                    .telegram_ativo_ref()
                    .map(|t| t.transferencias())
                    .unwrap_or_default()
                    .into_iter()
                    .find(|t| {
                        t.caminho_virtual == arq.caminho
                            && t.direcao == "enviar"
                            && t.status == "rodando"
                    })
                {
                    return Ok(json!({ "id": t.id, "jaRodando": true }));
                }
                self.iniciar_envio_arquivo(&arq);
                Ok(json!({ "id": "", "jaRodando": false }))
            }
            "arquivoBaixar" => {
                let caminho = a0.and_then(|v| v.as_str()).unwrap_or("");
                let arq = {
                    let store = self.store.lock().unwrap();
                    store.por_caminho(caminho).cloned()
                };
                let Some(arq) = arq else {
                    return Err("Arquivo não encontrado no índice.".to_string());
                };
                if !self.conectado() || arq.msg_id <= 0 {
                    return Err(
                        "Este arquivo ainda não está no Telegram (envie primeiro) ou você está desconectado."
                            .to_string(),
                    );
                }
                let destino = rfd::FileDialog::new().set_file_name(&arq.nome).save_file();
                let Some(destino) = destino else {
                    return Ok(json!(false));
                };
                let destino_txt = destino.display().to_string();
                self.iniciar_download_arquivo(&arq, &destino_txt)?;
                Ok(json!(destino_txt))
            }
            "arquivoMover" => {
                let o = a0.cloned().unwrap_or_else(|| json!({}));
                let caminho = o
                    .get("caminho")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let destino = o
                    .get("destino")
                    .and_then(|v| v.as_str())
                    .unwrap_or("/")
                    .to_string();
                let sobrescrever = o
                    .get("sobrescrever")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let renomear_auto = o
                    .get("renomearAuto")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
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
                        let alvo_final =
                            if store.existe_item(&alvo) && renomear_auto && !sobrescrever {
                                caminho_join(&destino, &nome_unico(&store, &destino, &nome_alvo))
                            } else {
                                alvo
                            };
                        let n = store.mover_para(
                            &caminho,
                            &alvo_final,
                            &self.config.pasta_dados,
                            sobrescrever,
                        )?;
                        store.salvar(&self.config.pasta_dados);
                        n
                    }
                };
                if !sobrescrever
                    && normalizar_caminho_virtual(&novo) != normalizar_caminho_virtual(&caminho)
                {
                    self.guardar_desfazer(AcaoDesfazer::RestaurarMovimento {
                        atual: novo.clone(),
                        origem: normalizar_caminho_virtual(&caminho),
                        descricao: format!("Mover {}", novo.rsplit('/').next().unwrap_or(&novo)),
                    });
                }
                self.log("ok", "app", format!("Movido: {caminho} → {novo}"));
                Ok(json!(novo))
            }
            "arquivoCopiar" => {
                let caminhos: Vec<String> = match a0 {
                    Some(Value::String(s)) => vec![s.clone()],
                    Some(Value::Array(arr)) => arr
                        .iter()
                        .filter_map(|v| v.as_str().map(|s| s.to_string()))
                        .collect(),
                    Some(Value::Object(o)) => o
                        .get("caminhos")
                        .and_then(|v| v.as_array())
                        .map(|arr| {
                            arr.iter()
                                .filter_map(|v| v.as_str().map(|s| s.to_string()))
                                .collect()
                        })
                        .unwrap_or_default(),
                    _ => Vec::new(),
                };
                self.clipboard = caminhos.clone();
                self.log(
                    "info",
                    "app",
                    format!(
                        "{} item(ns) copiado(s) para a área de transferência do EliDisk.",
                        caminhos.len()
                    ),
                );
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
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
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
                        if let Ok(lista) = store.copiar_como(
                            c,
                            &alvo_final,
                            &self.config.pasta_dados,
                            sobrescrever && existe,
                        ) {
                            criados += lista.len();
                        }
                    }
                    store.salvar(&self.config.pasta_dados);
                }
                self.log(
                    "ok",
                    "app",
                    format!("{criados} item(ns) colados em {destino}."),
                );
                Ok(json!({ "criados": criados }))
            }
            "arquivoCopiarDireto" => {
                let o = a0.cloned().unwrap_or_else(|| json!({}));
                let caminho = o
                    .get("caminho")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let destino = o
                    .get("destino")
                    .and_then(|v| v.as_str())
                    .unwrap_or("/")
                    .to_string();
                let sobrescrever = o
                    .get("sobrescrever")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let renomear_auto = o
                    .get("renomearAuto")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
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
                    let r = store.copiar_como(
                        &caminho,
                        &alvo_final,
                        &self.config.pasta_dados,
                        sobrescrever && existe,
                    )?;
                    store.salvar(&self.config.pasta_dados);
                    r
                };
                self.log("ok", "app", format!("Copiado: {caminho} → {destino}"));
                Ok(json!(criados))
            }
            "pastaCriar" => {
                let caminho = a0.and_then(|v| v.as_str()).unwrap_or("");
                let (ok, novas) = {
                    let mut store = self.store.lock().unwrap();
                    let novas = pastas_ausentes(&store, caminho);
                    let ok = store.criar_pasta(caminho);
                    store.salvar(&self.config.pasta_dados);
                    (ok, novas)
                };
                if ok {
                    if !novas.is_empty() {
                        self.guardar_desfazer(AcaoDesfazer::RemoverPastasVazias {
                            caminhos: novas,
                            descricao: format!(
                                "Criar pasta {}",
                                caminho.rsplit('/').next().unwrap_or(caminho)
                            ),
                        });
                    }
                    self.log("ok", "app", format!("Pasta criada: {caminho}"));
                    Ok(json!(ok))
                } else {
                    Err("Já existe algo com esse nome. Escolha outro nome.".into())
                }
            }
            "pastaExcluir" => {
                let caminho = a0.and_then(|v| v.as_str()).unwrap_or("");
                let (ok, pastas) = {
                    let mut store = self.store.lock().unwrap();
                    let pastas = pastas_abaixo(&store, caminho);
                    let ok = store.pasta_para_lixeira(caminho);
                    store.salvar(&self.config.pasta_dados);
                    (ok, pastas)
                };
                if ok {
                    self.guardar_desfazer(AcaoDesfazer::RestaurarLixeira {
                        caminho: normalizar_caminho_virtual(caminho),
                        pastas,
                        descricao: format!(
                            "Mover pasta {} para a lixeira",
                            caminho.rsplit('/').next().unwrap_or(caminho)
                        ),
                    });
                    self.log(
                        "aviso",
                        "app",
                        format!("Pasta movida para a lixeira: {caminho}"),
                    );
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
                if normalizar_caminho_virtual(caminho) != normalizar_caminho_virtual(&r) {
                    self.guardar_desfazer(AcaoDesfazer::RestaurarMovimento {
                        atual: r.clone(),
                        origem: normalizar_caminho_virtual(caminho),
                        descricao: format!("Renomear para {}", r.rsplit('/').next().unwrap_or(&r)),
                    });
                }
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
                self.log(
                    "ok",
                    "app",
                    format!("Lixeira esvaziada: {n} arquivo(s) removido(s)."),
                );
                Ok(json!(n))
            }
            "importarArquivo" => {
                let o = a0.cloned().unwrap_or_else(|| json!({}));
                let local = o
                    .get("caminhoLocal")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let destino = o
                    .get("destino")
                    .and_then(|v| v.as_str())
                    .unwrap_or("/")
                    .to_string();
                let sobrescrever = o
                    .get("sobrescrever")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let renomear_auto = o
                    .get("renomearAuto")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let destino_final = if destino.ends_with('/') {
                    format!(
                        "{}{}",
                        destino,
                        Path::new(&local)
                            .file_name()
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_default()
                    )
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
                            caminho_join(
                                &caminho_pai(&destino_final),
                                &nome_unico(
                                    &store,
                                    &caminho_pai(&destino_final),
                                    &ultimo_segmento(&destino_final),
                                ),
                            )
                        } else {
                            destino_final
                        }
                    } else {
                        destino_final
                    };
                    let mut arq = store.importar_local(
                        Path::new(&local),
                        &destino_final,
                        &self.config.pasta_dados,
                    )?;
                    if let Some(x) = store.arquivos.iter_mut().find(|x| x.id == arq.id) {
                        x.origem = "local".into();
                        arq = x.clone();
                    }
                    store.salvar(&self.config.pasta_dados);
                    arq
                };
                self.log(
                    "ok",
                    "app",
                    format!(
                        "Importado: {} ({}).",
                        arq.caminho,
                        crate::domain::tamanho_humano(arq.tamanho)
                    ),
                );
                self.iniciar_envio_arquivo(&arq);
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
                let arquivos: Vec<std::path::PathBuf> =
                    if reusar && !self.ultimo_import_lote.is_empty() {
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
                let mut importados_objs: Vec<Arquivo> = Vec::new();
                {
                    let mut store = self.store.lock().unwrap();
                    // Trava: verifica TODOS os alvos antes de importar qualquer um.
                    let alvos: Vec<String> = arquivos
                        .iter()
                        .map(|local| {
                            let nome = local
                                .file_name()
                                .map(|n| n.to_string_lossy().to_string())
                                .unwrap_or_default();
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
                        let alvo_final = if (store.existe_item(alvo) || planejados.contains(alvo))
                            && renomear_auto
                            && !sobrescrever
                        {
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
                        if let Ok(mut a) =
                            store.importar_local(local, &alvo_final, &self.config.pasta_dados)
                        {
                            if let Some(x) = store.arquivos.iter_mut().find(|x| x.id == a.id) {
                                x.origem = "local".into();
                                a = x.clone();
                            }
                            importados.push(a.caminho.clone());
                            importados_objs.push(a);
                        }
                    }
                    store.salvar(&self.config.pasta_dados);
                }
                self.ultimo_import_lote.clear();
                self.log(
                    "ok",
                    "app",
                    format!(
                        "{} arquivo(s) importado(s) para {destino}.",
                        importados.len()
                    ),
                );
                for a in &importados_objs {
                    self.iniciar_envio_arquivo(a);
                }
                Ok(json!(importados))
            }
            "importarBytes" => {
                // O limite também é imposto no backend para não depender da UI.
                let o = a0.cloned().unwrap_or_else(|| json!({}));
                let nome_bruto = o.get("nome").and_then(|v| v.as_str()).unwrap_or("arquivo");
                let nome = Path::new(nome_bruto)
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .filter(|n| !n.is_empty())
                    .unwrap_or_else(|| "arquivo".to_string());
                let destino = o
                    .get("destino")
                    .and_then(|v| v.as_str())
                    .unwrap_or("/")
                    .to_string();
                let sobrescrever = o
                    .get("sobrescrever")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let renomear_auto = o
                    .get("renomearAuto")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let b64 = o.get("base64").and_then(|v| v.as_str()).unwrap_or("");
                if b64.len() > MAX_IMPORTAR_BASE64_BYTES {
                    return Err("O arquivo solto excede o limite de 25 MiB.".into());
                }
                let bytes = base64::engine::general_purpose::STANDARD
                    .decode(b64)
                    .map_err(|e| format!("Conteúdo inválido do arquivo solto: {e}"))?;
                if bytes.len() > MAX_IMPORTAR_BYTES {
                    return Err("O arquivo solto excede o limite de 25 MiB.".into());
                }
                let _ = std::fs::create_dir_all(&self.config.pasta_dados);
                let tmp = Path::new(&self.config.pasta_dados)
                    .join(format!("tmp-drop-{}", crate::domain::novo_id("drop")));
                if let Err(e) = std::fs::write(&tmp, &bytes) {
                    let _ = std::fs::remove_file(&tmp);
                    return Err(format!("Falha ao gravar o arquivo solto: {e}"));
                }
                drop(bytes);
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
                self.log(
                    "ok",
                    "app",
                    format!(
                        "Importado (solto): {} ({}).",
                        arq.caminho,
                        crate::domain::tamanho_humano(arq.tamanho)
                    ),
                );
                self.iniciar_envio_arquivo(&arq);
                Ok(json!(arquivo_json(&arq)))
            }
            "arquivoMediaUrl" => {
                let caminho = a0.and_then(|v| v.as_str()).unwrap_or("");
                let dav = self
                    .dav
                    .as_ref()
                    .ok_or_else(|| "Servidor local de arquivos indisponível.".to_string())?;
                let (url, grant) = dav.url_midia(caminho)?;
                Ok(json!({ "url": url, "grant": grant }))
            }
            "arquivoMediaRevogar" => {
                let grant = a0.and_then(|v| v.as_str()).unwrap_or("");
                if let Some(dav) = self.dav.as_ref() {
                    dav.revogar_midia(grant);
                }
                Ok(json!(true))
            }
            "arquivoAbrir" => {
                let caminho = a0.and_then(|v| v.as_str()).unwrap_or("");
                let blob = {
                    let store = self.store.lock().unwrap();
                    store
                        .por_caminho(caminho)
                        .map(|a| store.caminho_blob(&self.config.pasta_dados, a))
                };
                if let Some(b) = blob {
                    abrir_caminho(&b.display().to_string());
                }
                Ok(json!(true))
            }
            "arquivoPrevia" => {
                let caminho = a0.and_then(|v| v.as_str()).unwrap_or("");
                let (nome, blob, tamanho) = {
                    let store = self.store.lock().unwrap();
                    let Some(arq) = store.por_caminho(caminho) else {
                        return Err("Arquivo não encontrado no índice.".into());
                    };
                    (
                        arq.nome.clone(),
                        store.caminho_blob(&self.config.pasta_dados, arq),
                        arq.tamanho,
                    )
                };
                let ext = Path::new(&nome)
                    .extension()
                    .and_then(|x| x.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                let mime = match ext.as_str() {
                    "png" => Some("image/png"),
                    "jpg" | "jpeg" => Some("image/jpeg"),
                    "gif" => Some("image/gif"),
                    "webp" => Some("image/webp"),
                    "bmp" => Some("image/bmp"),
                    _ => None,
                };
                let texto = matches!(
                    ext.as_str(),
                    "txt"
                        | "md"
                        | "csv"
                        | "json"
                        | "log"
                        | "xml"
                        | "yaml"
                        | "yml"
                        | "toml"
                        | "ini"
                        | "rs"
                        | "js"
                        | "css"
                        | "py"
                        | "html"
                );
                let limite = if mime.is_some() {
                    16 * 1024 * 1024usize
                } else {
                    1024 * 1024usize
                };
                if mime.is_none() && !texto {
                    return Ok(
                        json!({ "tipo": "indisponivel", "mensagem": "A prévia não está disponível para este formato." }),
                    );
                }
                if tamanho > limite as u64 {
                    return Ok(
                        json!({ "tipo": "indisponivel", "mensagem": "O arquivo é grande demais para uma prévia rápida." }),
                    );
                }
                let arquivo = std::fs::File::open(&blob)
                    .map_err(|e| format!("Não foi possível abrir a prévia: {e}"))?;
                let mut bytes = Vec::with_capacity(tamanho.min(limite as u64) as usize);
                arquivo
                    .take(limite as u64 + 1)
                    .read_to_end(&mut bytes)
                    .map_err(|e| e.to_string())?;
                if bytes.len() > limite {
                    return Ok(
                        json!({ "tipo": "indisponivel", "mensagem": "O arquivo é grande demais para uma prévia rápida." }),
                    );
                }
                if let Some(mime) = mime {
                    Ok(
                        json!({ "tipo": "imagem", "mime": mime, "dados": base64::engine::general_purpose::STANDARD.encode(bytes) }),
                    )
                } else {
                    Ok(
                        json!({ "tipo": "texto", "dados": String::from_utf8_lossy(&bytes).to_string() }),
                    )
                }
            }
            "arquivoExportar" => {
                let caminho = a0.and_then(|v| v.as_str()).unwrap_or("");
                let nome = caminho.rsplit('/').next().unwrap_or("arquivo").to_string();
                let destino = rfd::FileDialog::new().set_file_name(&nome).save_file();
                if let Some(destino) = destino {
                    let arq = {
                        let store = self.store.lock().unwrap();
                        store.por_caminho(caminho).cloned()
                    };
                    if let Some(arq) = arq {
                        let destino_txt = destino.display().to_string();
                        // Com mensagem no Telegram, o download real em chunks
                        // (com retomada via .part) assume; senão copia o cache.
                        if self.conectado() && arq.msg_id > 0 {
                            self.iniciar_download_arquivo(&arq, &destino_txt)?;
                            return Ok(json!(destino_txt));
                        }
                        let blob = IndexStore::caminho_blob_por_nome(&self.config.pasta_dados, &arq.blob, &arq.id);
                        if blob.is_file() {
                            std::fs::copy(&blob, &destino).map_err(|e| e.to_string())?;
                            self.log(
                                "ok",
                                "app",
                                format!("Exportado: {caminho} → {}", destino.display()),
                            );
                            return Ok(json!(destino_txt));
                        }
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
                if !self
                    .config
                    .categorias
                    .iter()
                    .any(|c| c.eq_ignore_ascii_case(&nome))
                {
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
                let nivel = o
                    .get("nivel")
                    .and_then(|v| v.as_str())
                    .unwrap_or(&self.config.log_nivel);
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
                        "conectada": self.telegram.get(&c.id).map(|t| t.estado().conectado()).unwrap_or(false),
                        "real": self.telegram.get(&c.id).map(|t| t.real()).unwrap_or(false),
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
        let nome = o
            .get("nome")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let telefone =
            normalizar_telefone(o.get("telefone").and_then(|v| v.as_str()).unwrap_or(""))
                .ok_or_else(|| {
                    "Telefone inválido. Use DDD + número, ex.: +55 11 99999-9999.".to_string()
                })?;
        if nome.is_empty() {
            return Err("Dê um nome para identificar a conta.".into());
        }
        let api_id = o
            .get("apiId")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let api_hash = o
            .get("apiHash")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let conta = ContaTelegram::nova(nome.clone(), telefone.clone(), api_id, api_hash);
        if self.config.contas.is_empty() {
            self.config.conta_ativa = conta.id.clone();
        }
        self.config.contas.push(conta.clone());
        self.config.salvar();
        self.log(
            "ok",
            "telegram",
            format!("Conta adicionada: {nome} ({telefone})."),
        );
        Ok(json!({ "id": conta.id, "nome": conta.nome, "telefone": conta.telefone }))
    }

    /// Cria/atualiza o adapter da conta especificada: Grammers real quando api_id/api_hash
    /// existem; senão, o mock de demonstração.
    fn atualizar_servico_conta(&mut self, conta_id: &str) {
        if let Some(conta) = self.config.contas.iter().find(|c| c.id == conta_id) {
            let service: Box<dyn TelegramService> =
                if !conta.api_id.trim().is_empty() && !conta.api_hash.trim().is_empty() {
                    match conta.api_id.trim().parse::<i32>() {
                        Ok(id_num) => {
                            let dir = Path::new(&self.config.pasta_dados).join("sessions");
                            let _ = std::fs::create_dir_all(&dir);
                            let sanit: String = conta
                                .id
                                .chars()
                                .map(|ch| {
                                    if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
                                        ch
                                    } else {
                                        '_'
                                    }
                                })
                                .collect();
                            Box::new(TelegramGrammers::novo(
                                id_num,
                                conta.api_hash.clone(),
                                dir.join(format!("{sanit}.session")),
                            ))
                        }
                        Err(_) => Box::new(TelegramMock::default()),
                    }
                } else {
                    Box::new(TelegramMock::default())
                };
            self.telegram.insert(conta_id.to_string(), service);
        }
    }

    /// Garante que a conta ativa tenha um serviço (cria mock se não existir).
    fn garantir_servico_ativo(&mut self) {
        let conta_ativa_id = self.config.conta_ativa.clone();
        if !self.telegram.contains_key(&conta_ativa_id) {
            self.atualizar_servico_conta(&conta_ativa_id);
        }
    }

    /// Conecta a conta se ela tiver sessão salva e ainda não estiver conectada.
    /// Usado pela cópia entre contas, que precisa das duas conectadas.
    fn garantir_conta_conectada(&mut self, id: &str) -> bool {
        if self
            .telegram
            .get(id)
            .map(|t| t.estado().conectado())
            .unwrap_or(false)
        {
            return true;
        }
        let Some(conta) = self.config.contas.iter().find(|c| c.id == id).cloned() else {
            return false;
        };
        if !conta.sessao_salva {
            return false;
        }
        if let Some(servico) = self.telegram.get_mut(id) {
            servico.restaurar_sessao(&conta.telefone);
            return servico.estado().conectado();
        }
        false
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
        // Mantém a conta anterior conectada (a sessão dela continua válida) para
        // permitir, por exemplo, copiar arquivos entre contas. O logout real só
        // acontece no botão "Sair da conta".
        self.desmontar_interno();
        self.atualizar_conta_ativa();
        self.qr_data_url = None;
        self.qr_iniciado_ms = 0;
        // Troca para a nova conta
        self.config.conta_ativa = id.to_string();
        self.config.telefone = conta.telefone.clone();
        self.config.sessao_salva = conta.sessao_salva;
        // Garante que a nova conta tenha serviço
        self.garantir_servico_ativo();
        if conta.sessao_salva {
            self.telegram_ativo().restaurar_sessao(&conta.telefone);
            if self.conectado() {
                self.log(
                    "ok",
                    "telegram",
                    format!("Conta ativa: {} — sessão restaurada.", conta.nome),
                );
                self.ao_entrar();
            } else {
                self.log(
                    "aviso",
                    "telegram",
                    format!(
                        "Conta ativa: {}. Sessão não retomada — faça login.",
                        conta.nome
                    ),
                );
            }
        } else {
            self.log(
                "info",
                "telegram",
                format!("Conta ativa: {}. Faça login para conectar.", conta.nome),
            );
        }
        self.config.salvar();
        Ok(json!(true))
    }

    fn conta_remover(&mut self, id: &str) -> Result<Value, String> {
        let era_ativa = self.config.conta_ativa == id;
        // Se era a ativa, sai da sessão antes de remover
        if era_ativa {
            self.desmontar_interno();
            self.telegram_ativo().sair();
        }
        self.config.contas.retain(|c| c.id != id);
        // Remove o serviço dessa conta
        self.telegram.remove(id);
        if era_ativa {
            self.config.sessao_salva = false;
            self.config.telefone.clear();
            self.config.conta_ativa = self
                .config
                .contas
                .first()
                .map(|c| c.id.clone())
                .unwrap_or_default();
            self.garantir_servico_ativo();
        }
        self.config.salvar();
        self.log(
            "aviso",
            "telegram",
            "Conta removida do EliDisk. A sessão no Telegram não foi afetada.",
        );
        Ok(json!(true))
    }

    fn conta_renomear(&mut self, a0: Option<&Value>) -> Result<Value, String> {
        let o = a0.cloned().unwrap_or_else(|| json!({}));
        let id = o.get("id").and_then(|v| v.as_str()).unwrap_or("");
        let nome = o
            .get("nome")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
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
        let api_id = o
            .get("apiId")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let api_hash = o
            .get("apiHash")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        if let Some(c) = self.config.contas.iter_mut().find(|c| c.id == id) {
            c.api_id = api_id.clone();
            c.api_hash = api_hash.clone();
            if c.id == self.config.conta_ativa {
                self.config.api_id = api_id;
                self.config.api_hash = api_hash;
            }
            self.config.salvar();
            self.log(
                "ok",
                "telegram",
                "Credenciais MTProto salvas (api_id/api_hash).",
            );
            if self.config.conta_ativa == id {
                self.atualizar_servico_conta(id);
                self.log(
                    "info",
                    "telegram",
                    "Adapter MTProto real ativo para esta conta — faça login para conectar.",
                );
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
        let id = o
            .get("id")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let nome = o
            .get("nome")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let token = o
            .get("token")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let comandos: Vec<String> = o
            .get("comandos")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(|s| s.trim().to_string()))
                    .filter(|s| !s.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        let ativo = o.get("ativo").and_then(|v| v.as_bool()).unwrap_or(true);
        let chat = o
            .get("chatPadrao")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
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
        self.log(
            "aviso",
            "bots",
            "Bot removido do EliDisk (o bot no Telegram continua existindo).",
        );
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
                self.log(
                    "ok",
                    "bots",
                    format!(
                        "Bot validado: @{}.",
                        info.get("username")
                            .and_then(|v| v.as_str())
                            .unwrap_or("bot")
                    ),
                );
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
        self.log(
            "ok",
            "bots",
            format!("{n} comando(s) registrados no Telegram."),
        );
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
        let tipo = o
            .get("tipo")
            .and_then(|v| v.as_str())
            .unwrap_or("conversa")
            .to_string();
        let origem = o
            .get("origem")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let destino = o
            .get("destino")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let mensagens = o.get("mensagens").and_then(|v| v.as_bool()).unwrap_or(true);
        let midias = o.get("midias").and_then(|v| v.as_bool()).unwrap_or(true);
        if origem.is_empty() || destino.is_empty() {
            return Err("Informe a origem e o destino da clonagem.".into());
        }
        let job = CloneJob::novo(&tipo, &origem, &destino, mensagens, midias);
        self.log(
            "info",
            "clone",
            format!("Clonagem iniciada ({tipo}): {origem} → {destino}."),
        );
        self.clone = Some(job.clone());
        Ok(job.json())
    }

    // ---------- arquivos ----------

    fn arquivos_listar(&mut self, a0: Option<&Value>) -> Result<Value, String> {
        let o = a0.cloned().unwrap_or_else(|| json!({}));
        let pasta =
            normalizar_caminho_virtual(o.get("pasta").and_then(|v| v.as_str()).unwrap_or("/"));
        let busca = o
            .get("busca")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let categoria = o
            .get("categoria")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let favoritos = o
            .get("favoritos")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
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
                let qtd = store
                    .arquivos
                    .iter()
                    .filter(|a| !a.lixeira && a.caminho.starts_with(&format!("{p}/")))
                    .count();
                let favorita = store
                    .pastas
                    .iter()
                    .find(|x| x.caminho == p)
                    .map(|x| x.favorita)
                    .unwrap_or(false);
                if favoritos && !favorita {
                    continue;
                }
                pastas.push(
                    json!({ "caminho": p, "nome": nome, "arquivos": qtd, "favorita": favorita }),
                );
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
            "desfazer": self.desfazer_estado(),
            "lixeira": lixeira,
        }))
    }

    // ---------- about ----------

    fn about_json(&self) -> Value {
        let exe = std::env::current_exe()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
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
            .telegram_ativo_ref()
            .map(|t| t.conversas())
            .unwrap_or_default()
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
            let state = Arc::new(WebDavState::novo(
                self.store.clone(),
                self.config.pasta_dados.clone(),
                self.config.token_webdav.clone(),
            ));
            match WebDavServer::iniciar(state) {
                Ok(server) => {
                    self.log(
                        "info",
                        "montagem",
                        format!("Servidor WebDAV local na porta {}.", server.porta),
                    );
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
                self.log(
                    "ok",
                    "montagem",
                    format!(
                        "Unidade {}: montada ({})",
                        self.montador.letra,
                        modo.texto()
                    ),
                );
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
        "msgId": a.msg_id,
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
    if !url_http_valida(url) {
        return;
    }
    #[cfg(windows)]
    let mut cmd = Command::new("explorer.exe");
    #[cfg(not(windows))]
    let mut cmd = Command::new("xdg-open");
    cmd.arg(url);
    #[cfg(windows)]
    comando_oculto(&mut cmd);
    let _ = cmd.spawn();
}

fn url_http_valida(url: &str) -> bool {
    let Some((esquema, restante)) = url.split_once("://") else {
        return false;
    };
    let autoridade = restante.split(['/', '?', '#']).next().unwrap_or("");
    matches!(esquema.to_ascii_lowercase().as_str(), "http" | "https")
        && !autoridade.is_empty()
        && url.len() <= 8_192
        && !url.chars().any(|c| c.is_control() || c.is_whitespace())
}

fn copiar_para_area(texto: &str) -> Result<(), String> {
    use std::io::Write;
    use std::process::Stdio;
    let mut cmd = Command::new("clip");
    cmd.stdin(Stdio::piped());
    comando_oculto(&mut cmd);
    let mut filho = cmd
        .spawn()
        .map_err(|e| format!("Não foi possível copiar: {e}"))?;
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
        cmd.arg("delete")
            .arg(chave)
            .arg("/v")
            .arg("EliDisk")
            .arg("/f");
    }
    comando_oculto(&mut cmd);
    let _ = cmd.output();
}
