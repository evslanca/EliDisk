//! Registro inteligente: itens estruturados, filtros, persistência e rotação.
//!
//! O original só tinha um array de strings. Aqui cada linha tem nível e área,
//! o arquivo `registro.log` gira em 1 MB e a UI consegue filtrar por erro.

use std::io::Write;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::domain::models::LogItem;

pub struct Registro {
    pub itens: Vec<LogItem>,
    arquivo: PathBuf,
}

impl Registro {
    pub fn novo(pasta_dados: &str) -> Self {
        let _ = std::fs::create_dir_all(pasta_dados);
        Self {
            itens: Vec::new(),
            arquivo: Path::new(pasta_dados).join("registro.log"),
        }
    }

    fn rotacionar(&self) {
        if let Ok(m) = std::fs::metadata(&self.arquivo) {
            if m.len() > 1024 * 1024 {
                let _ = std::fs::rename(&self.arquivo, self.arquivo.with_extension("log.1"));
            }
        }
    }

    pub fn add(&mut self, nivel: &str, area: &str, msg: impl Into<String>) {
        let item = LogItem::novo(nivel, area, msg);
        let linha = format!(
            "[{}] [{}] [{}] {}",
            chrono::Local::now().format("%d/%m/%Y %H:%M:%S"),
            item.nivel.to_uppercase(),
            item.area,
            item.mensagem
        );
        self.rotacionar();
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&self.arquivo) {
            let _ = writeln!(f, "{linha}");
        }
        self.itens.push(item);
        if self.itens.len() > 3000 {
            let excesso = self.itens.len() - 3000;
            self.itens.drain(0..excesso);
        }
    }

    pub fn info(&mut self, area: &str, msg: impl Into<String>) {
        self.add("info", area, msg);
    }
    pub fn ok(&mut self, area: &str, msg: impl Into<String>) {
        self.add("ok", area, msg);
    }
    pub fn aviso(&mut self, area: &str, msg: impl Into<String>) {
        self.add("aviso", area, msg);
    }
    pub fn erro(&mut self, area: &str, msg: impl Into<String>) {
        self.add("erro", area, msg);
    }

    /// Linhas no formato antigo (para a tela Registro e compatibilidade).
    pub fn linhas(&self, nivel_minimo: &str) -> Vec<String> {
        let peso = |n: &str| match n {
            "erro" => 4,
            "aviso" => 3,
            "ok" => 2,
            _ => 1,
        };
        let min = peso(nivel_minimo);
        self.itens
            .iter()
            .filter(|i| peso(&i.nivel) >= min)
            .map(|i| {
                format!(
                    "[{}] {}",
                    chrono::DateTime::from_timestamp_millis(i.quando_ms as i64)
                        .map(|d| d.with_timezone(&chrono::Local).format("%H:%M:%S").to_string())
                        .unwrap_or_default(),
                    i.mensagem
                )
            })
            .collect()
    }

    pub fn linhas_ultimas(&self, limite: usize, nivel_minimo: &str) -> Vec<String> {
        let mut v = self.linhas(nivel_minimo);
        if v.len() > limite {
            v.drain(0..v.len() - limite);
        }
        v
    }

    pub fn filtrar(&self, nivel: &str, area: &str, busca: &str) -> Vec<&LogItem> {
        let busca = busca.trim().to_lowercase();
        let peso = |n: &str| match n {
            "erro" => 4,
            "aviso" => 3,
            "ok" => 2,
            _ => 1,
        };
        let min = peso(nivel);
        self.itens
            .iter()
            .filter(|i| peso(&i.nivel) >= min)
            .filter(|i| area.is_empty() || area == "todas" || i.area == area)
            .filter(|i| busca.is_empty() || i.mensagem.to_lowercase().contains(&busca))
            .collect()
    }

    pub fn json(&self, nivel: &str, area: &str, busca: &str) -> Value {
        let itens: Vec<Value> = self
            .filtrar(nivel, area, busca)
            .into_iter()
            .rev()
            .take(500)
            .map(|i| {
                json!({
                    "quando": i.quando_ms,
                    "hora": chrono::DateTime::from_timestamp_millis(i.quando_ms as i64)
                        .map(|d| d.with_timezone(&chrono::Local).format("%d/%m %H:%M:%S").to_string())
                        .unwrap_or_default(),
                    "nivel": i.nivel,
                    "area": i.area,
                    "mensagem": i.mensagem,
                })
            })
            .collect();
        json!({
            "itens": itens,
            "total": self.itens.len(),
            "arquivo": self.arquivo.display().to_string(),
            "contagem": {
                "erro": self.itens.iter().filter(|i| i.nivel == "erro").count(),
                "aviso": self.itens.iter().filter(|i| i.nivel == "aviso").count(),
                "ok": self.itens.iter().filter(|i| i.nivel == "ok").count(),
                "info": self.itens.iter().filter(|i| i.nivel == "info").count(),
            }
        })
    }

    pub fn limpar(&mut self) {
        self.itens.clear();
        let _ = std::fs::write(&self.arquivo, "");
    }

    pub fn exportar(&self, pasta_dados: &str) -> Result<String, String> {
        let destino = Path::new(pasta_dados).join(format!(
            "registro-{}.log",
            chrono::Local::now().format("%Y%m%d-%H%M%S")
        ));
        std::fs::copy(&self.arquivo, &destino).map_err(|e| e.to_string())?;
        Ok(destino.display().to_string())
    }
}
