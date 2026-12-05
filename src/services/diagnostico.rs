//! Diagnóstico do ambiente: WinFsp, rclone, WebView2, rede, disco e pastas.
//! Alimenta a tela Sobre e o botão "Diagnóstico" do Registro.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{json, Value};

use super::mount::{comando_oculto, localizar_rclone};

#[cfg(windows)]
fn espaco_livre(caminho: &Path) -> Option<(u64, u64)> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    extern "system" {
        fn GetDiskFreeSpaceExW(
            lpDirectoryName: *const u16,
            lpFreeBytesAvailableToCaller: *mut u64,
            lpTotalNumberOfBytes: *mut u64,
            lpTotalNumberOfFreeBytes: *mut u64,
        ) -> i32;
    }
    let wide: Vec<u16> = caminho.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    let mut livre = 0u64;
    let mut total = 0u64;
    let mut livre_total = 0u64;
    let ok = unsafe {
        GetDiskFreeSpaceExW(wide.as_ptr(), &mut livre, &mut total, &mut livre_total)
    };
    if ok != 0 {
        Some((livre, total))
    } else {
        None
    }
}

#[cfg(not(windows))]
fn espaco_livre(_caminho: &Path) -> Option<(u64, u64)> {
    None
}

fn webview2_versao() -> Option<String> {
    let bases = [
        r"C:\Program Files (x86)\Microsoft\EdgeWebView\Application",
        r"C:\Program Files\Microsoft\EdgeWebView\Application",
    ];
    for base in bases {
        if let Ok(rd) = std::fs::read_dir(base) {
            let mut versoes: Vec<String> = rd
                .flatten()
                .filter(|e| e.path().is_dir())
                .map(|e| e.file_name().to_string_lossy().to_string())
                .filter(|n| n.chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false))
                .collect();
            versoes.sort();
            if let Some(v) = versoes.pop() {
                return Some(v);
            }
        }
    }
    None
}

fn tamanho_pasta(p: &Path) -> u64 {
    let mut total = 0;
    if let Ok(rd) = std::fs::read_dir(p) {
        for e in rd.flatten() {
            let caminho = e.path();
            if caminho.is_dir() {
                total += tamanho_pasta(&caminho);
            } else if let Ok(m) = e.metadata() {
                total += m.len();
            }
        }
    }
    total
}

fn rede_ok() -> (bool, String) {
    let mut cmd = Command::new("curl");
    cmd.args([
        "--silent",
        "--output",
        "NUL",
        "--write-out",
        "%{http_code}",
        "--max-time",
        "6",
        "https://api.telegram.org",
    ]);
    comando_oculto(&mut cmd);
    match cmd.output() {
        Ok(o) => {
            let codigo = String::from_utf8_lossy(&o.stdout).trim().to_string();
            let ok = codigo == "200" || codigo == "302" || codigo == "404";
            (ok, format!("HTTP {codigo} em api.telegram.org"))
        }
        Err(e) => (false, format!("curl indisponível: {e}")),
    }
}

pub fn executar(pasta_dados: &str) -> Value {
    let wf = super::winfsp::diagnostico();
    let rclone = localizar_rclone("");
    let rclone_versao = rclone
        .as_ref()
        .and_then(|b| Command::new(b).arg("version").output().ok())
        .map(|o| String::from_utf8_lossy(&o.stdout).lines().next().unwrap_or("").trim().to_string())
        .unwrap_or_default();
    let webview = webview2_versao();
    let (rede, rede_detalhe) = rede_ok();
    let dados = Path::new(pasta_dados);
    // O diagnóstico também é chamado por `--diagnostico`, antes de qualquer
    // gravação do app: garante a pasta para o teste de escrita ser fiel.
    let _ = std::fs::create_dir_all(dados);
    let gravavel = {
        let teste = dados.join(".teste-escrita");
        let ok = std::fs::write(&teste, b"ok").is_ok();
        let _ = std::fs::remove_file(&teste);
        ok
    };
    let (livre, total) = espaco_livre(dados).unwrap_or((0, 0));
    let tamanho = tamanho_pasta(&dados);

    let checks = vec![
        json!({
            "nome": "WinFsp",
            "ok": wf["instalado"].as_bool().unwrap_or(false),
            "detalhe": wf["versao"].as_str().map(|v| format!("versão {v}")).unwrap_or_else(|| "não detectado".into()),
            "dica": wf["dica"],
        }),
        json!({
            "nome": "rclone",
            "ok": rclone.is_some(),
            "detalhe": if rclone.is_some() { rclone_versao.clone() } else { "não encontrado".into() },
            "dica": "Coloque rclone.exe em resources\\vendor ou instale pelo site rclone.org.",
        }),
        json!({
            "nome": "WebView2",
            "ok": webview.is_some(),
            "detalhe": webview.clone().unwrap_or_else(|| "não detectado".into()),
            "dica": "O WebView2 vem no Windows 10/11. Se faltar, instale o Evergreen Runtime da Microsoft.",
        }),
        json!({
            "nome": "Internet / Telegram",
            "ok": rede,
            "detalhe": rede_detalhe,
            "dica": "Sem rede o app continua abrindo; o login e a sincronização ficam em espera.",
        }),
        json!({
            "nome": "Pasta de dados",
            "ok": gravavel,
            "detalhe": format!("{} — {} gravável", pasta_dados, if gravavel { "e" } else { "NÃO" }),
            "dica": "Se não for gravável, mova o EliDisk para uma pasta do usuário ou use o modo portátil.",
        }),
        json!({
            "nome": "Espaço em disco",
            "ok": livre > 500 * 1024 * 1024,
            "detalhe": format!("{} livres de {}", crate::domain::tamanho_humano(livre), crate::domain::tamanho_humano(total)),
            "dica": "Reserve pelo menos 1 GB para cache, prévias e índice.",
        }),
    ];
    let erros = checks.iter().filter(|c| c["ok"].as_bool() != Some(true)).count();
    json!({
        "checks": checks,
        "erros": erros,
        "winfsp": wf,
        "rclone": rclone.map(|p| p.display().to_string()),
        "rcloneVersao": rclone_versao,
        "webview2": webview,
        "rede": rede,
        "pastaDados": pasta_dados,
        "tamanhoDados": tamanho,
        "livre": livre,
        "total": total,
        "versaoApp": env!("CARGO_PKG_VERSION"),
        "sistema": std::env::consts::OS,
        "arquitetura": std::env::consts::ARCH,
        "registro": PathBuf::from(pasta_dados).join("registro.log").display().to_string(),
    })
}
