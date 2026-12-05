//! WinFsp: detecção robusta, instalação e diagnóstico.
//!
//! O original só olhava dois caminhos de DLL. Aqui verificamos DLLs, registro,
//! serviço e o MSI empacotado — e explicamos exatamente o que falta.

use std::path::PathBuf;
use std::process::Command;

use serde_json::{json, Value};

use super::mount::comando_oculto;

/// Caminhos onde o WinFsp instala a DLL (x64 e ARM64).
pub fn candidatos_dll() -> Vec<PathBuf> {
    let mut v = vec![
        PathBuf::from(r"C:\Program Files (x86)\WinFsp\bin\winfsp-x64.dll"),
        PathBuf::from(r"C:\Program Files\WinFsp\bin\winfsp-x64.dll"),
        PathBuf::from(r"C:\Program Files (x86)\WinFsp\bin\winfsp-a64.dll"),
        PathBuf::from(r"C:\Program Files\WinFsp\bin\winfsp-a64.dll"),
    ];
    if let Ok(sys) = std::env::var("SystemRoot") {
        v.push(PathBuf::from(&sys).join("System32/winfsp-x64.dll"));
        v.push(PathBuf::from(&sys).join("System32/winfsp-a64.dll"));
    }
    v
}

/// WinFsp instalado? DLL presente, serviço instalado ou registro encontrado.
pub fn instalado() -> bool {
    if candidatos_dll().iter().any(|p| p.is_file()) {
        return true;
    }
    servico_instalado() || registro_instalado()
}

fn servico_instalado() -> bool {
    let mut cmd = Command::new("sc");
    cmd.args(["query", "WinFsp.Launcher"]);
    comando_oculto(&mut cmd);
    cmd.output().map(|o| o.status.success()).unwrap_or(false)
}

fn registro_instalado() -> bool {
    for chave in [r"HKLM\SOFTWARE\WOW6432Node\WinFsp", r"HKLM\SOFTWARE\WinFsp"] {
        let mut cmd = Command::new("reg");
        cmd.args(["query", chave, "/v", "InstallDir"]);
        comando_oculto(&mut cmd);
        if let Ok(o) = cmd.output() {
            if o.status.success() {
                return true;
            }
        }
    }
    false
}

fn versao_instalada() -> Option<String> {
    for chave in [r"HKLM\SOFTWARE\WOW6432Node\WinFsp", r"HKLM\SOFTWARE\WinFsp"] {
        let mut cmd = Command::new("reg");
        cmd.args(["query", chave, "/v", "Version"]);
        comando_oculto(&mut cmd);
        if let Ok(o) = cmd.output() {
            if o.status.success() {
                let txt = String::from_utf8_lossy(&o.stdout).to_string();
                if let Some(pos) = txt.find("REG_SZ") {
                    let v = txt[pos + 6..].lines().next().unwrap_or("").trim().to_string();
                    if !v.is_empty() {
                        return Some(v);
                    }
                }
            }
        }
    }
    None
}

/// Localiza o MSI do WinFsp empacotado junto ao executável.
pub fn localizar_msi() -> Option<PathBuf> {
    let mut candidatos: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidatos.push(dir.join("resources/vendor/winfsp.msi"));
            candidatos.push(dir.join("vendor/winfsp.msi"));
            candidatos.push(dir.join("winfsp.msi"));
            candidatos.push(dir.join("resources/winfsp.msi"));
        }
    }
    if let Ok(dados) = std::env::var("LOCALAPPDATA") {
        candidatos.push(PathBuf::from(dados).join("EliDisk/winfsp.msi"));
    }
    // Desenvolvimento: `dist\resources\vendor` e `resources\vendor` do projeto.
    if let Ok(dir) = std::env::current_dir() {
        candidatos.push(dir.join("dist/resources/vendor/winfsp.msi"));
        candidatos.push(dir.join("resources/vendor/winfsp.msi"));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidatos.push(dir.join("../../dist/resources/vendor/winfsp.msi"));
            candidatos.push(dir.join("../../resources/vendor/winfsp.msi"));
        }
    }
    candidatos.into_iter().find(|p| p.is_file())
}

/// Instala o WinFsp com o MSI empacotado. Retorna erro detalhado.
pub fn instalar() -> Result<(), String> {
    if instalado() {
        return Ok(());
    }
    let msi = localizar_msi().ok_or_else(|| {
        "winfsp.msi não encontrado. Coloque o instalador em resources\\vendor ao lado do EliDisk.exe (o pacote oficial já inclui).".to_string()
    })?;
    let msiexec = std::env::var("SystemRoot")
        .map(|s| PathBuf::from(s).join("System32/msiexec.exe"))
        .unwrap_or_else(|_| PathBuf::from(r"C:\Windows\System32\msiexec.exe"));
    let msi_txt = msi.to_string_lossy().to_string();
    let mut cmd = Command::new(&msiexec);
    cmd.args(["/i", &msi_txt, "/passive", "/norestart"]);
    let status = cmd
        .status()
        .map_err(|e| format!("Não foi possível executar o instalador do WinFsp: {e}"))?;
    // O MSI pode retornar 3010 (reiniciar) mesmo tendo instalado.
    if instalado() {
        return Ok(());
    }
    Err(format!(
        "O WinFsp não foi instalado (código {:?}). Clique em Sim no aviso do Windows. \
         Se continuar, instale manualmente: {}",
        status.code(),
        msi.display()
    ))
}

/// Diagnóstico completo para a tela Registro / Sobre.
pub fn diagnostico() -> Value {
    let dlls: Vec<Value> = candidatos_dll()
        .iter()
        .map(|p| json!({ "caminho": p.display().to_string(), "existe": p.is_file() }))
        .collect();
    let msi = localizar_msi();
    json!({
        "instalado": instalado(),
        "versao": versao_instalada(),
        "servico": servico_instalado(),
        "registro": registro_instalado(),
        "dlls": dlls,
        "msi": msi.as_ref().map(|p| p.display().to_string()),
        "msiExiste": msi.is_some(),
        "dica": if instalado() {
            "WinFsp OK: a unidade monta em modo completo (sem limite de 50 MB)."
        } else if msi.is_some() {
            "WinFsp ausente, mas o instalador está junto do app. Use Opções → Instalar WinFsp ou clique em Montar unidade."
        } else {
            "WinFsp ausente e instalador não encontrado. Baixe em https://winfsp.dev e instale, ou recopie resources\\vendor\\winfsp.msi."
        }
    })
}
