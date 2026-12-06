//! Transferências reais em chunks (item 2 da lista de melhorias).
//!
//! Este módulo é a ponte entre a UI/backend e os adapters de Telegram:
//! - `PedidoTransferencia`: o que enviar/baixar (arquivo local, destino,
//!   conversa, tamanho, msg_id).
//! - `ProgressoTransferencia`: estado observável (feito/total, velocidade,
//!   status, mensagem) consumido pelo `estado_json` e pela barra de status.
//! - Diário de envio: grava as partes já aceitas pelo Telegram para retomar
//!   um upload interrompido, em vez de reenviar o arquivo inteiro.
//!
//! O download retomável usa um arquivo `<destino>.part`: ao cancelar ou
//! falhar, o `.part` fica no disco e o próximo pedido continua do ponto em
//! que parou (alinhado ao tamanho de chunk do Telegram).

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

use crate::domain::agora_ms;

/// Tamanho de parte usado pelo Telegram (`upload.saveFilePart`/`getFile`).
pub const TAMANHO_CHUNK: usize = 512 * 1024;
/// Acima disso o Telegram exige `saveBigFilePart`/`InputFileBig`.
pub const LIMITE_ARQUIVO_GRANDE: u64 = 10 * 1024 * 1024;
/// Máximo de uploads simultâneos.
pub const MAX_UPLOADS: usize = 2;
/// Máximo de downloads simultâneos.
pub const MAX_DOWNLOADS: usize = 2;
/// Retém os últimos jobs concluídos em cada adapter Telegram.
pub const MAX_HISTORICO: usize = 100;
/// Limpeza de parciais/diários órfãos (> 7 dias sem progresso).
pub const ORFAO_MAX_IDADE_MS: u64 = 7 * 24 * 60 * 60 * 1000;

/// Pedido de transferência entregue ao adapter.
#[derive(Debug, Clone)]
pub struct PedidoTransferencia {
    /// Identificador do job (único por pedido).
    pub id: String,
    /// "enviar" (local → Telegram) ou "receber" (Telegram → local).
    pub direcao: String,
    /// Nome exibido na UI.
    pub nome: String,
    /// Caminho virtual no disco EliDisk (para casar o resultado ao índice).
    pub caminho_virtual: String,
    /// Envio: caminho do blob local de origem. Recebimento: destino final.
    pub caminho_local: String,
    /// Recebimento no mock: blob local que simula o conteúdo do Telegram.
    pub cache_local: String,
    /// Conversa/canal de destino ("salvas" = Mensagens salvas).
    pub conversa: String,
    pub total: u64,
    /// ID da mensagem no Telegram (0 = ainda não enviado).
    pub msg_id: i32,
    /// Pasta de dados do app (diários e caches).
    pub pasta_dados: String,
    /// Chave estável para o diário de envio (hash do blob + tamanho).
    pub chave: String,
}

/// Estado observável de uma transferência.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProgressoTransferencia {
    pub id: String,
    pub direcao: String,
    pub nome: String,
    pub caminho_virtual: String,
    pub caminho_local: String,
    pub conversa: String,
    pub total: u64,
    pub feito: u64,
    /// "rodando" | "concluida" | "cancelada" | "erro"
    pub status: String,
    pub mensagem: String,
    pub velocidade_bps: u64,
    pub iniciado_ms: u64,
    pub atualizado_ms: u64,
    pub msg_id: i32,
    /// Vale a pena tentar de novo e continuar de onde parou?
    pub retomavel: bool,
}

impl ProgressoTransferencia {
    pub fn novo(p: &PedidoTransferencia) -> Self {
        let agora = agora_ms();
        Self {
            id: p.id.clone(),
            direcao: p.direcao.clone(),
            nome: p.nome.clone(),
            caminho_virtual: p.caminho_virtual.clone(),
            caminho_local: p.caminho_local.clone(),
            conversa: p.conversa.clone(),
            total: p.total,
            feito: 0,
            status: "rodando".into(),
            mensagem: String::new(),
            velocidade_bps: 0,
            iniciado_ms: agora,
            atualizado_ms: agora,
            msg_id: 0,
            retomavel: true,
        }
    }

    #[cfg(test)]
    pub fn porcentagem(&self) -> f64 {
        if self.total == 0 {
            if self.status == "concluida" {
                100.0
            } else {
                0.0
            }
        } else {
            ((self.feito as f64 / self.total as f64) * 100.0).clamp(0.0, 100.0)
        }
    }
}

/// Atualiza um progresso dentro da lista compartilhada.
pub fn atualizar(
    lista: &Arc<Mutex<Vec<ProgressoTransferencia>>>,
    id: &str,
    f: impl FnOnce(&mut ProgressoTransferencia),
) {
    if let Ok(mut guard) = lista.lock() {
        if let Some(p) = guard.iter_mut().find(|p| p.id == id) {
            let anterior_ms = p.atualizado_ms;
            let anterior_feito = p.feito;
            f(p);
            let agora = agora_ms();
            if agora > p.iniciado_ms {
                // Velocidade suavizada: média desde o início serve de base,
                // mas a janela recente (>= 300 ms) evita saltos na UI.
                let media = (p.feito.saturating_mul(1000)) / (agora - p.iniciado_ms).max(1);
                let janela = agora.saturating_sub(anterior_ms);
                if janela >= 300 && p.feito >= anterior_feito {
                    let recente = ((p.feito - anterior_feito).saturating_mul(1000)) / janela;
                    p.velocidade_bps = if recente > 0 { recente } else { media };
                } else if p.velocidade_bps == 0 {
                    p.velocidade_bps = media;
                }
            }
            p.atualizado_ms = agora;
        }
    }
}

/// Status que indicam trabalho em andamento.
pub fn rodando(p: &ProgressoTransferencia) -> bool {
    p.status == "rodando"
}

/// Diário de upload: partes já aceitas pelo Telegram para um mesmo arquivo.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct DiarioEnvio {
    pub file_id: i64,
    pub total_parts: i32,
    pub tamanho: u64,
    pub partes: Vec<i32>,
}

pub fn pasta_transferencias(pasta_dados: &str) -> PathBuf {
    PathBuf::from(pasta_dados).join("transferencias")
}

pub fn caminho_diario(pasta_dados: &str, chave: &str) -> PathBuf {
    let segura: String = chave
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    pasta_transferencias(pasta_dados).join(format!("envio-{segura}.json"))
}

impl DiarioEnvio {
    pub fn carregar(caminho: &std::path::Path) -> Option<Self> {
        let txt = std::fs::read_to_string(caminho).ok()?;
        serde_json::from_str(&txt).ok()
    }

    pub fn salvar(&self, caminho: &std::path::Path) {
        if let Some(pai) = caminho.parent() {
            let _ = std::fs::create_dir_all(pai);
        }
        if let Ok(txt) = serde_json::to_string(self) {
            let tmp = caminho.with_extension("tmp");
            if std::fs::write(&tmp, txt).is_ok() {
                let _ = std::fs::rename(&tmp, caminho);
            }
        }
    }

    pub fn remover(caminho: &std::path::Path) {
        let _ = std::fs::remove_file(caminho);
    }
}

/// ID de arquivo pseudoaleatório exigido por `upload.saveFilePart`.
pub fn id_arquivo_aleatorio() -> i64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let misturado =
        nanos ^ (std::process::id() as u64).rotate_left(17) ^ (agora_ms().rotate_left(31));
    let v = (misturado & 0x7fff_ffff_ffff_ffff) as i64;
    if v == 0 {
        1
    } else {
        v
    }
}

/// Caminho do arquivo parcial de download.
pub fn caminho_parcial(destino: &str) -> PathBuf {
    PathBuf::from(format!("{destino}.part"))
}

/// Conta quantos jobs estão rodando por direção.
pub fn contar_rodando(lista: &Arc<Mutex<Vec<ProgressoTransferencia>>>, direcao: &str) -> usize {
    lista
        .lock()
        .map(|l| {
            l.iter()
                .filter(|p| p.status == "rodando" && p.direcao == direcao)
                .count()
        })
        .unwrap_or(0)
}

/// Verifica se pode iniciar nova transferência (respeita teto de concorrência).
pub fn pode_iniciar(lista: &Arc<Mutex<Vec<ProgressoTransferencia>>>, direcao: &str) -> bool {
    let rodando = contar_rodando(lista, direcao);
    let limite = if direcao == "enviar" {
        MAX_UPLOADS
    } else {
        MAX_DOWNLOADS
    };
    rodando < limite
}

/// Descarta o histórico concluído mais antigo sem remover jobs em andamento.
pub fn limitar_historico(lista: &Arc<Mutex<Vec<ProgressoTransferencia>>>) {
    let Ok(mut itens) = lista.lock() else {
        return;
    };
    let concluídas = itens.iter().filter(|p| !rodando(p)).count();
    let remover = concluídas.saturating_sub(MAX_HISTORICO);
    if remover == 0 {
        return;
    }

    let mut vistas = 0;
    itens.retain(|p| {
        if rodando(p) {
            true
        } else {
            vistas += 1;
            vistas > remover
        }
    });
}

/// Varre a pasta de transferências e remove `.part` e diários parados há > 7 dias.
pub fn limpar_orfaos(pasta_dados: &str) {
    let pasta = pasta_transferencias(pasta_dados);
    if !pasta.is_dir() {
        return;
    }
    let agora = agora_ms();
    if let Ok(entries) = std::fs::read_dir(&pasta) {
        for e in entries.flatten() {
            let path = e.path();
            if let Some(ext) = path.extension().and_then(|s| s.to_str()) {
                if ext == "part" || ext == "json" {
                    if let Ok(meta) = e.metadata() {
                        if let Ok(modif) = meta.modified() {
                            let modif_ms = modif
                                .duration_since(std::time::UNIX_EPOCH)
                                .unwrap_or_default()
                                .as_millis() as u64;
                            if let Some(idade) = agora.checked_sub(modif_ms) {
                                if idade > ORFAO_MAX_IDADE_MS {
                                    let _ = std::fs::remove_file(&path);
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    fn pedido() -> PedidoTransferencia {
        PedidoTransferencia {
            id: "t1".into(),
            direcao: "enviar".into(),
            nome: "a.bin".into(),
            caminho_virtual: "/a.bin".into(),
            caminho_local: "a.bin".into(),
            cache_local: String::new(),
            conversa: "salvas".into(),
            total: 1024,
            msg_id: 0,
            pasta_dados: ".".into(),
            chave: "abc".into(),
        }
    }

    #[test]
    fn progresso_calculado() {
        let p = ProgressoTransferencia::novo(&pedido());
        assert_eq!(p.status, "rodando");
        assert_eq!(p.porcentagem(), 0.0);
    }

    #[test]
    fn diario_roundtrip() {
        let dir = std::env::current_dir()
            .unwrap()
            .join("target")
            .join(crate::domain::novo_id("eld-teste"));
        std::fs::create_dir_all(&dir).unwrap();
        let caminho = dir.join("diario.json");
        let d = DiarioEnvio {
            file_id: 7,
            total_parts: 2,
            tamanho: 1024,
            partes: vec![0],
        };
        d.salvar(&caminho);
        let lido = DiarioEnvio::carregar(&caminho).unwrap();
        assert_eq!(lido.file_id, 7);
        assert_eq!(lido.partes, vec![0]);
        DiarioEnvio::remover(&caminho);
    }
}
