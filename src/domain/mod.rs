use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

pub mod config;
pub mod models;

pub use config::Config;

/// Milissegundos desde a época Unix (relógio do sistema).
pub fn agora_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

static CONTADOR: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// ID único simples (sem dependências externas).
pub fn novo_id(prefixo: &str) -> String {
    let n = CONTADOR.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    format!("{}-{}-{}", prefixo, agora_ms(), n)
}

/// Formata bytes em formato humano (B, KB, MB, GB, TB).
pub fn tamanho_humano(bytes: u64) -> String {
    const UNIDADES: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut valor = bytes as f64;
    let mut i = 0;
    while valor >= 1024.0 && i < UNIDADES.len() - 1 {
        valor /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{} {}", bytes, UNIDADES[i])
    } else {
        format!("{:.1} {}", valor, UNIDADES[i])
    }
}

/// Ícone textual por extensão (sem emojis, estilo profissional).
pub fn icone_por_extensao(nome: &str) -> &'static str {
    let ext = nome.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "jpg" | "jpeg" | "png" | "gif" | "webp" | "bmp" | "svg" => "IMG",
        "mp4" | "mkv" | "avi" | "mov" | "webm" => "VID",
        "mp3" | "wav" | "flac" | "ogg" => "AUD",
        "zip" | "rar" | "7z" | "tar" | "gz" => "ARC",
        "pdf" => "PDF",
        "doc" | "docx" | "txt" | "md" => "DOC",
        "xls" | "xlsx" | "csv" => "SHE",
        "ppt" | "pptx" => "SLD",
        "exe" | "msi" => "EXE",
        "rs" | "js" | "ts" | "py" | "json" | "html" | "css" => "COD",
        _ => "FILE",
    }
}

#[allow(dead_code)]
pub fn eh_imagem(nome: &str) -> bool {
    icone_por_extensao(nome) == "IMG"
}

/// Normaliza um caminho virtual: garante `/` inicial, sem barras finais duplicadas.
pub fn normalizar_caminho_virtual(p: &str) -> String {
    let mut s = p.replace('\\', "/");
    while s.contains("//") {
        s = s.replace("//", "/");
    }
    if !s.starts_with('/') {
        s = format!("/{s}");
    }
    if s.len() > 1 {
        s = s.trim_end_matches('/').to_string();
    }
    s
}

/// Pasta pai de um caminho virtual ("/a/b.txt" -> "/a"; "/a.txt" -> "/").
pub fn caminho_pai(p: &str) -> String {
    let p = normalizar_caminho_virtual(p);
    match p.rfind('/') {
        Some(0) | None => "/".to_string(),
        Some(i) => p[..i].to_string(),
    }
}

/// A pasta aceita escrita de verdade? (cria, grava um marcador e apaga)
fn pasta_gravavel(p: &PathBuf) -> bool {
    if std::fs::create_dir_all(p).is_err() {
        return false;
    }
    let teste = p.join(".teste-escrita");
    let ok = std::fs::write(&teste, b"ok").is_ok();
    let _ = std::fs::remove_file(&teste);
    ok
}

/// Pasta de dados padrão.
///
/// Ordem (igual ao original, com reforço):
/// 1. Modo portátil: `PORTABLE_EXECUTABLE_DIR`, `portable.txt` ao lado do exe
///    ou pasta `EliDisk-dados` já existente -> `<pasta do exe>\EliDisk-dados`.
/// 2. `%LOCALAPPDATA%\EliDisk` — se gravável.
/// 3. `<pasta do exe>\EliDisk-dados` — reforço para máquinas onde o perfil do
///    usuário nega escrita ao executável (ex.: proteção de ransomware do
///    Windows bloqueando escrita fora da pasta do app). Nesse caso o app
///    passa a guardar tudo ao lado do executável, como um portátil.
pub fn pasta_dados_padrao() -> PathBuf {
    if let Ok(dir) = std::env::var("PORTABLE_EXECUTABLE_DIR") {
        if !dir.is_empty() {
            let p = PathBuf::from(dir).join("EliDisk-dados");
            if pasta_gravavel(&p) {
                return p;
            }
        }
    }
    let pasta_exe = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|d| d.to_path_buf()));
    if let Some(dir) = &pasta_exe {
        if dir.join("portable.txt").is_file() || dir.join("EliDisk-dados").is_dir() {
            let p = dir.join("EliDisk-dados");
            if pasta_gravavel(&p) {
                return p;
            }
        }
    }
    if let Ok(base) = std::env::var("LOCALAPPDATA") {
        if !base.is_empty() {
            let p = PathBuf::from(base).join("EliDisk");
            if pasta_gravavel(&p) {
                return p;
            }
        }
    }
    if let Some(dir) = &pasta_exe {
        let p = dir.join("EliDisk-dados");
        if pasta_gravavel(&p) {
            return p;
        }
    }
    if let Ok(base) = std::env::var("LOCALAPPDATA") {
        if !base.is_empty() {
            return PathBuf::from(base).join("EliDisk");
        }
    }
    PathBuf::from("EliDiskData")
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LogLinha {
    pub quando_ms: u64,
    pub nivel: String, // info | ok | erro | sync
    pub mensagem: String,
}

impl LogLinha {
    pub fn novo(nivel: &str, mensagem: impl Into<String>) -> Self {
        Self { quando_ms: agora_ms(), nivel: nivel.to_string(), mensagem: mensagem.into() }
    }
}
