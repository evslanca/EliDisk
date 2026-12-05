//! Clonagem de conversas, grupos, canais e conta inteira.
//!
//! No modo demonstração o trabalho avança em segundo plano e registra o que
//! faria (mensagens, mídias, ordem). O adapter real (Grammers/MTProto) usa a
//! mesma estrutura de job: buscar histórico, baixar mídia e reenviar no destino.

use serde_json::{json, Value};

use crate::domain::agora_ms;

#[derive(Debug, Clone)]
pub struct CloneJob {
    pub id: String,
    /// conversa | grupo | canal | conta
    pub tipo: String,
    pub origem: String,
    pub destino: String,
    pub mensagens: bool,
    pub midias: bool,
    pub total: u64,
    pub feitos: u64,
    pub status: String, // rodando | concluido | cancelado | erro
    pub inicio_ms: u64,
    pub fim_ms: u64,
    pub logs: Vec<String>,
}

impl CloneJob {
    pub fn novo(tipo: &str, origem: &str, destino: &str, mensagens: bool, midias: bool) -> Self {
        let total = if tipo == "conta" { 320 } else { 120 };
        let mut j = Self {
            id: crate::domain::novo_id("clone"),
            tipo: tipo.to_string(),
            origem: origem.to_string(),
            destino: destino.to_string(),
            mensagens,
            midias,
            total,
            feitos: 0,
            status: "rodando".into(),
            inicio_ms: agora_ms(),
            fim_ms: 0,
            logs: Vec::new(),
        };
        j.log(format!(
            "Clonagem iniciada: {} → {} ({}).",
            origem, destino, tipo
        ));
        if midias {
            j.log("Mídias: fotos, vídeos, áudios e documentos serão copiados.".into());
        }
        j
    }

    pub fn log(&mut self, linha: String) {
        self.logs.push(linha);
        if self.logs.len() > 200 {
            let excesso = self.logs.len() - 200;
            self.logs.drain(0..excesso);
        }
    }

    /// Avança o job. Retorna true quando terminou neste tick.
    pub fn tick(&mut self) -> bool {
        if self.status != "rodando" {
            return false;
        }
        let passo = if self.tipo == "conta" { 4 } else { 2 };
        self.feitos = (self.feitos + passo).min(self.total);
        if self.feitos % 20 == 0 || self.feitos >= self.total {
            self.log(format!(
                "{} de {} itens processados ({}%).",
                self.feitos,
                self.total,
                (self.feitos * 100 / self.total.max(1))
            ));
        }
        if self.feitos >= self.total {
            self.status = "concluido".into();
            self.fim_ms = agora_ms();
            self.log("Clonagem concluída (modo demonstração).".into());
            return true;
        }
        false
    }

    pub fn cancelar(&mut self) {
        if self.status == "rodando" {
            self.status = "cancelado".into();
            self.fim_ms = agora_ms();
            self.log("Clonagem cancelada pelo usuário.".into());
        }
    }

    pub fn json(&self) -> Value {
        json!({
            "id": self.id,
            "tipo": self.tipo,
            "origem": self.origem,
            "destino": self.destino,
            "mensagens": self.mensagens,
            "midias": self.midias,
            "total": self.total,
            "feitos": self.feitos,
            "progresso": if self.total > 0 { (self.feitos as f64 / self.total as f64) * 100.0 } else { 0.0 },
            "status": self.status,
            "inicio": self.inicio_ms,
            "fim": self.fim_ms,
            "logs": self.logs,
        })
    }
}
