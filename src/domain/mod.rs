use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use rand::RngCore as _;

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

/// Token aleatório para autenticar o servidor WebDAV local.
pub fn novo_token_webdav() -> String {
    let mut bytes = [0_u8; 32];
    rand::rng().fill_bytes(&mut bytes);
    format!(
        "tok-{}",
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
    )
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

/// Normaliza caminho virtual em uma única passagem e limita `..` à raiz.
pub fn normalizar_caminho_virtual(p: &str) -> String {
    const LIMITE_CAMINHO_VIRTUAL: usize = 32 * 1024;
    if p.len() > LIMITE_CAMINHO_VIRTUAL || p.chars().any(|caractere| caractere.is_control()) {
        return "\0".to_string();
    }
    let mut normalizado = String::with_capacity(p.len().min(LIMITE_CAMINHO_VIRTUAL) + 1);
    normalizado.push('/');
    for parte in p.split(|c| c == '/' || c == '\\') {
        match parte {
            "" | "." => continue,
            ".." => {
                if let Some(separador) = normalizado.rfind('/') {
                    normalizado.truncate(separador.max(1));
                }
            }
            _ => {
                if normalizado.len() > 1 {
                    normalizado.push('/');
                }
                normalizado.push_str(parte);
            }
        }
    }
    normalizado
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
