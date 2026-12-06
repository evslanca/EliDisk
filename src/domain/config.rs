use serde::{Deserialize, Serialize};
use std::path::PathBuf;

use super::models::{BotConfig, ContaTelegram, PastaSync};
use super::{novo_token_webdav, pasta_dados_padrao};

/// Configurações persistidas do EliDisk (config.json na pasta de dados).
///
/// `#[serde(default)]` no container garante compatibilidade com configs
/// antigos: campos novos assumem o padrão em vez de invalidar o arquivo.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Pasta de dados (índice + storage + config).
    pub pasta_dados: String,
    /// Credenciais MTProto do usuário (para o adapter Grammers real).
    pub api_id: String,
    pub api_hash: String,
    pub telefone: String,
    /// Letra de unidade escolhida (ex.: "X").
    pub letra: String,
    /// Rótulo da unidade montada.
    pub rotulo: String,
    /// Tamanho do cache do rclone, em GB.
    pub cache_gb: u64,
    /// Caminho do rclone.exe (vazio = detectar automaticamente).
    pub rclone_path: String,
    /// Tema escuro ligado?
    pub tema_escuro: bool,
    /// Subir miniaturas automaticamente (como no original).
    pub miniaturas_auto: bool,
    /// Reconectar/montar automaticamente ao abrir.
    pub montar_auto: bool,
    /// Intervalo de sincronização automática (minutos; 0 = manual).
    pub sync_auto_min: u64,
    /// Pastas de backup/sync configuradas.
    pub pastas_sync: Vec<PastaSync>,
    /// Token Bearer do servidor WebDAV local.
    pub token_webdav: String,
    /// Conversas marcadas para sincronizar (paridade com o original).
    #[serde(default)]
    pub conversas_sync: Vec<ConversaSync>,
    /// Sincronizar sozinho a cada 15 minutos.
    #[serde(default)]
    pub sync_auto: bool,
    /// Iniciar com o Windows.
    #[serde(default)]
    pub auto_start: bool,
    /// Já perguntou/instalou o WinFsp na primeira montagem.
    #[serde(default)]
    pub winfsp_perguntado: bool,
    /// Contas de Telegram cadastradas (multi-conta).
    #[serde(default)]
    pub contas: Vec<ContaTelegram>,
    /// ID da conta ativa.
    #[serde(default)]
    pub conta_ativa: String,
    /// Bots do Telegram gerenciados pelo app.
    #[serde(default)]
    pub bots: Vec<BotConfig>,
    /// Categorias/marcações globais criadas pelo usuário.
    #[serde(default)]
    pub categorias: Vec<String>,
    /// Remote do rclone usado para o Google Drive (ex.: "gdrive").
    #[serde(default)]
    pub drive_remote: String,
    /// Pasta padrão dentro do Drive.
    #[serde(default)]
    pub drive_pasta: String,
    /// Servidor MCP embutido habilitado (informativo; roda com --mcp).
    #[serde(default)]
    pub mcp_ativo: bool,
    /// Nível mínimo do registro: info | aviso | erro.
    #[serde(default = "nivel_log_padrao")]
    pub log_nivel: String,
    /// Login salvo (reconexão automática na abertura).
    #[serde(default)]
    pub sessao_salva: bool,
    /// Dica da bandeja já exibida.
    #[serde(default)]
    pub tray_dica: bool,
}

fn nivel_log_padrao() -> String {
    "info".to_string()
}

/// Estado de uma conversa marcada para sincronizar.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConversaSync {
    pub key: String,
    pub on: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            pasta_dados: pasta_dados_padrao().to_string_lossy().to_string(),
            api_id: String::new(),
            api_hash: String::new(),
            telefone: String::new(),
            letra: "X".to_string(),
            rotulo: "EliDisk".to_string(),
            cache_gb: 10,
            rclone_path: String::new(),
            tema_escuro: true,
            miniaturas_auto: true,
            montar_auto: true,
            sync_auto_min: 15,
            pastas_sync: Vec::new(),
            token_webdav: novo_token_webdav(),
            conversas_sync: Vec::new(),
            sync_auto: false,
            auto_start: false,
            winfsp_perguntado: false,
            contas: Vec::new(),
            conta_ativa: String::new(),
            bots: Vec::new(),
            categorias: vec![
                "Favoritos".into(),
                "Trabalho".into(),
                "Pessoal".into(),
                "Mídia".into(),
                "Documentos".into(),
                "Arquivos".into(),
            ],
            drive_remote: String::new(),
            drive_pasta: String::new(),
            mcp_ativo: true,
            log_nivel: nivel_log_padrao(),
            sessao_salva: false,
            tray_dica: false,
        }
    }
}

impl Config {
    pub fn caminho_config(pasta_dados: &str) -> PathBuf {
        PathBuf::from(pasta_dados).join("config.json")
    }

    pub fn carregar(pasta_dados: &str) -> Self {
        let caminho = Self::caminho_config(pasta_dados);
        let Ok(txt) = std::fs::read_to_string(&caminho) else {
            let config = Self::default();
            config.salvar();
            return config;
        };
        let Ok(mut valor) = serde_json::from_str::<serde_json::Value>(&txt) else {
            return Self::default();
        };
        let token_sem_cifra = valor.get("token_webdav").is_some();
        // Segredos ficam cifrados com DPAPI no disco (como o safeStorage).
        crate::infra::segredo::revelar_campos(&mut valor);
        let token_legado = valor
            .get("token_webdav")
            .and_then(serde_json::Value::as_str)
            .map(token_webdav_previsivel)
            .unwrap_or(true);
        let Ok(mut config) = serde_json::from_value::<Self>(valor) else {
            return Self::default();
        };
        if token_legado {
            config.token_webdav = novo_token_webdav();
        }
        if token_legado || token_sem_cifra {
            config.salvar();
        }
        config
    }

    pub fn salvar(&self) {
        let caminho = Self::caminho_config(&self.pasta_dados);
        if let Some(pai) = caminho.parent() {
            let _ = std::fs::create_dir_all(pai);
        }
        let Ok(mut valor) = serde_json::to_value(self) else {
            return;
        };
        crate::infra::segredo::cifrar_campos(&mut valor);
        if let Ok(txt) = serde_json::to_string_pretty(&valor) {
            let _ = std::fs::write(&caminho, txt);
        }
    }
}

fn token_webdav_previsivel(token: &str) -> bool {
    let Some(restante) = token.strip_prefix("tok-") else {
        return token.trim().is_empty();
    };
    let Some((timestamp, contador)) = restante.split_once('-') else {
        return false;
    };
    !timestamp.is_empty()
        && timestamp.bytes().all(|b| b.is_ascii_digit())
        && !contador.is_empty()
        && contador.bytes().all(|b| b.is_ascii_digit())
}
