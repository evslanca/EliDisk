use serde::{Deserialize, Serialize};

use super::{agora_ms, novo_id};

/// Arquivo virtual (metadado + blob em disco na pasta de storage).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Arquivo {
    pub id: String,
    pub nome: String,
    /// Caminho virtual completo, ex.: "/Documentos/relatorio.pdf".
    pub caminho: String,
    pub tamanho: u64,
    /// Carimbo de criação (ms Unix).
    pub criado_ms: u64,
    pub atualizado_ms: u64,
    /// "imagem" | "video" | "audio" | "documento" | "arquivo"
    pub tipo: String,
    pub favorito: bool,
    pub lixeira: bool,
    pub tags: Vec<String>,
    /// Nome do arquivo-blob dentro de storage (ex.: "<id>.bin").
    pub blob: String,
    /// Hash simples do conteúdo (FNV-1a hex) para detectar mudanças.
    pub hash_simples: String,
    /// Origem do arquivo: "telegram" | "drive" | "local" | "clone".
    #[serde(default = "origem_padrao")]
    pub origem: String,
    /// Conversa/canal de origem (para clonagem e sincronização).
    #[serde(default)]
    pub conversa: String,
    /// ID da mensagem no Telegram (0 = ainda não enviado/desconhecido).
    /// Usado pelo download real em chunks (item 2).
    #[serde(default)]
    pub msg_id: i32,
}

fn origem_padrao() -> String {
    "telegram".to_string()
}

impl Arquivo {
    pub fn novo(caminho: String, nome: String, tamanho: u64, tipo: String, hash_simples: String) -> Self {
        let id = novo_id("arq");
        let agora = agora_ms();
        Self {
            blob: format!("{id}.bin"),
            id,
            nome,
            caminho,
            tamanho,
            criado_ms: agora,
            atualizado_ms: agora,
            tipo,
            favorito: false,
            lixeira: false,
            tags: Vec::new(),
            hash_simples,
            origem: "telegram".to_string(),
            conversa: String::new(),
            msg_id: 0,
        }
    }
}

/// Pasta virtual (o caminho é a chave).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Pasta {
    pub caminho: String,
    pub criada_ms: u64,
    pub favorita: bool,
}

impl Pasta {
    pub fn nova(caminho: String) -> Self {
        Self { caminho, criada_ms: agora_ms(), favorita: false }
    }
}

/// Pasta local sincronizada com um destino virtual (backup/sync — recurso EliDisk).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PastaSync {
    pub id: String,
    pub nome: String,
    /// Caminho local no Windows, ex.: C:\Users\...\Documentos.
    pub caminho_local: String,
    /// Destino virtual no disco, ex.: /Backup/Documentos.
    pub destino_virtual: String,
    pub habilitada: bool,
    pub ultima_sync_ms: u64,
    pub arquivos_sync: u64,
}

impl PastaSync {
    pub fn nova(nome: String, caminho_local: String, destino_virtual: String) -> Self {
        Self {
            id: novo_id("pst"),
            nome,
            caminho_local,
            destino_virtual,
            habilitada: true,
            ultima_sync_ms: 0,
            arquivos_sync: 0,
        }
    }
}

/// Conta de Telegram cadastrada (multi-conta).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContaTelegram {
    pub id: String,
    pub nome: String,
    pub telefone: String,
    #[serde(default)]
    pub api_id: String,
    #[serde(default)]
    pub api_hash: String,
    pub criada_ms: u64,
    #[serde(default)]
    pub sessao_salva: bool,
    #[serde(default)]
    pub ultimo_uso_ms: u64,
}

impl ContaTelegram {
    pub fn nova(nome: String, telefone: String, api_id: String, api_hash: String) -> Self {
        Self {
            id: novo_id("conta"),
            nome,
            telefone,
            api_id,
            api_hash,
            criada_ms: agora_ms(),
            sessao_salva: false,
            ultimo_uso_ms: 0,
        }
    }
}

/// Bot do Telegram gerenciado pelo EliDisk.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BotConfig {
    pub id: String,
    pub nome: String,
    #[serde(default)]
    pub username: String,
    /// Token do BotFather. Nunca é devolvido inteiro para a UI.
    #[serde(default)]
    pub token: String,
    #[serde(default)]
    pub comandos: Vec<String>,
    #[serde(default)]
    pub ativo: bool,
    pub criado_ms: u64,
    #[serde(default)]
    pub ultimo_teste_ms: u64,
    #[serde(default)]
    pub ultimo_ok: bool,
    #[serde(default)]
    pub ultimo_erro: String,
    /// Chat padrão para testes/envios.
    #[serde(default)]
    pub chat_padrao: String,
}

impl BotConfig {
    pub fn novo(nome: String, token: String) -> Self {
        Self {
            id: novo_id("bot"),
            nome,
            username: String::new(),
            token,
            comandos: Vec::new(),
            ativo: true,
            criado_ms: agora_ms(),
            ultimo_teste_ms: 0,
            ultimo_ok: false,
            ultimo_erro: String::new(),
            chat_padrao: String::new(),
        }
    }
}

/// Item estruturado do registro (log inteligente).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LogItem {
    pub quando_ms: u64,
    pub nivel: String, // info | ok | aviso | erro | sync | rede
    pub area: String,  // app | telegram | montagem | sync | bots | drive | mcp | clone
    pub mensagem: String,
}

impl LogItem {
    pub fn novo(nivel: &str, area: &str, mensagem: impl Into<String>) -> Self {
        Self {
            quando_ms: agora_ms(),
            nivel: nivel.to_string(),
            area: area.to_string(),
            mensagem: mensagem.into(),
        }
    }
}

pub fn tipo_por_nome(nome: &str) -> String {
    let ext = nome.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "jpg" | "jpeg" | "png" | "gif" | "webp" | "bmp" | "svg" => "imagem",
        "mp4" | "mkv" | "avi" | "mov" | "webm" => "video",
        "mp3" | "wav" | "flac" | "ogg" => "audio",
        "pdf" | "doc" | "docx" | "txt" | "md" | "xls" | "xlsx" | "csv" | "ppt" | "pptx" => "documento",
        _ => "arquivo",
    }
    .to_string()
}
