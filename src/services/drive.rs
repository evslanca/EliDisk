//! Integração com Google Drive (e qualquer remote do rclone).
//!
//! O rclone já é o motor da unidade; aqui usamos os mesmos binários para:
//! listar remotes, navegar no Drive e copiar pastas/arquivos do Drive para o
//! índice do EliDisk (que representa o canal do Telegram).
//!
//! Documentação: https://rclone.org/drive/ e https://rclone.org/commands/

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{json, Value};

use crate::domain::{agora_ms, normalizar_caminho_virtual, Config};
use crate::infra::store::IndexStore;

fn rclone(config: &Config) -> Result<PathBuf, String> {
    super::mount::localizar_rclone(&config.rclone_path)
        .ok_or_else(|| "rclone.exe não encontrado. Coloque em resources\\vendor ou instale o rclone.".to_string())
}

fn rodar(config: &Config, args: &[&str]) -> Result<String, String> {
    let bin = rclone(config)?;
    let mut cmd = Command::new(bin);
    cmd.args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let saida = cmd.output().map_err(|e| format!("Falha ao executar o rclone: {e}"))?;
    if !saida.status.success() {
        let erro = String::from_utf8_lossy(&saida.stderr).trim().to_string();
        return Err(if erro.is_empty() {
            format!("rclone falhou (código {:?})", saida.status.code())
        } else {
            erro
        });
    }
    Ok(String::from_utf8_lossy(&saida.stdout).to_string())
}

/// Remotes configurados no rclone (ex.: ["gdrive:", "onedrive:"]).
pub fn remotos(config: &Config) -> Result<Vec<String>, String> {
    let txt = rodar(config, &["listremotes"])?;
    Ok(txt
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect())
}

/// Status do conector para a tela Google Drive.
pub fn status(config: &Config) -> Value {
    let bin = super::mount::localizar_rclone(&config.rclone_path);
    let remotes = remotos(config).unwrap_or_default();
    let versao = bin
        .as_ref()
        .and_then(|b| Command::new(b).arg("version").output().ok())
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .next()
                .unwrap_or("")
                .trim()
                .to_string()
        })
        .unwrap_or_default();
    json!({
        "rclone": bin.as_ref().map(|p| p.display().to_string()),
        "rcloneOk": bin.is_some(),
        "versao": versao,
        "remotes": remotes,
        "remote": config.drive_remote,
        "pasta": config.drive_pasta,
        "configurado": !config.drive_remote.trim().is_empty() && remotes.iter().any(|r| r.trim_end_matches(':') == config.drive_remote.trim_end_matches(':')),
        "dica": "Configure uma vez com `rclone config` (tipo drive). O EliDisk usa o mesmo remote para copiar do Google Drive para o Telegram."
    })
}

/// Lista uma pasta do remote. Cada item: nome, caminho, tamanho, pasta.
pub fn listar(config: &Config, remote: &str, caminho: &str) -> Result<Vec<Value>, String> {
    let rem = if remote.trim().is_empty() { config.drive_remote.trim() } else { remote.trim() };
    if rem.is_empty() {
        return Err("Escolha um remote do Google Drive (ex.: gdrive).".into());
    }
    let origem = format!("{}:{}", rem.trim_end_matches(':'), caminho.trim_start_matches('/'));
    let txt = rodar(
        config,
        &["lsf", &origem, "--format", "pst", "--separator", "|", "--max-depth", "1"],
    )?;
    let mut itens = Vec::new();
    for linha in txt.lines() {
        let linha = linha.trim_end_matches('\r');
        if linha.is_empty() {
            continue;
        }
        let mut partes = linha.splitn(3, '|');
        let nome = partes.next().unwrap_or("").to_string();
        let tamanho: u64 = partes.next().unwrap_or("0").trim().parse().unwrap_or(0);
        let modificado = partes.next().unwrap_or("").trim().to_string();
        let pasta = nome.ends_with('/');
        let nome_limpo = nome.trim_end_matches('/').to_string();
        if nome_limpo.is_empty() {
            continue;
        }
        let caminho_item = format!(
            "{}/{}",
            caminho.trim_matches('/'),
            nome_limpo
        )
        .trim_start_matches('/')
        .to_string();
        itens.push(json!({
            "nome": nome_limpo,
            "caminho": caminho_item,
            "tamanho": tamanho,
            "pasta": pasta,
            "modificado": modificado,
        }));
    }
    itens.sort_by(|a, b| {
        b["pasta"].as_bool().cmp(&a["pasta"].as_bool())
            .then(a["nome"].as_str().cmp(&b["nome"].as_str()))
    });
    Ok(itens)
}

fn arquivos_recursivos(raiz: &Path, atual: &Path, saida: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(atual) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            arquivos_recursivos(raiz, &p, saida);
        } else if p.is_file() {
            let _ = raiz;
            saida.push(p);
        }
    }
}

/// Copia do Drive para o índice local (staging → storage), com progresso.
pub fn copiar_para_telegram(
    config: &Config,
    store: &mut IndexStore,
    remote: &str,
    caminho: &str,
    destino_virtual: &str,
) -> Result<Value, String> {
    let rem = if remote.trim().is_empty() { config.drive_remote.trim() } else { remote.trim() };
    if rem.is_empty() {
        return Err("Escolha um remote do Google Drive.".into());
    }
    let origem = format!("{}:{}", rem.trim_end_matches(':'), caminho.trim_start_matches('/'));
    let staging = Path::new(&config.pasta_dados)
        .join("drive-cache")
        .join(format!("copia-{}", agora_ms()));
    let _ = std::fs::create_dir_all(&staging);
    let staging_txt = staging.to_string_lossy().to_string();
    let res = rodar(
        config,
        &["copy", &origem, &staging_txt, "--create-empty-src-dirs", "--transfers", "4", "--checkers", "8"],
    );
    if let Err(e) = res {
        let _ = std::fs::remove_dir_all(&staging);
        return Err(e);
    }
    let mut arquivos = Vec::new();
    arquivos_recursivos(&staging, &staging, &mut arquivos);
    let base = normalizar_caminho_virtual(destino_virtual);
    let mut copiados = 0u64;
    let mut bytes = 0u64;
    let mut erros = Vec::new();
    for arq in &arquivos {
        let rel = arq.strip_prefix(&staging).unwrap_or(arq);
        let rel_txt = rel.to_string_lossy().replace('\\', "/");
        let alvo = if base == "/" { format!("/{rel_txt}") } else { format!("{base}/{rel_txt}") };
        match store.importar_local(arq, &alvo, &config.pasta_dados) {
            Ok(a) => {
                copiados += 1;
                bytes += a.tamanho;
                if let Some(x) = store.arquivos.iter_mut().find(|x| x.caminho == a.caminho) {
                    x.origem = "drive".into();
                    x.conversa = rem.to_string();
                }
            }
            Err(e) => erros.push(format!("{}: {e}", rel.display())),
        }
    }
    let _ = std::fs::remove_dir_all(&staging);
    store.salvar(&config.pasta_dados);
    Ok(json!({
        "copiados": copiados,
        "bytes": bytes,
        "destino": base,
        "erros": erros,
    }))
}

/// Transfere arquivos/pastas entre dois remotes do rclone (ex.: `gdrive:` →
/// `onedrive:`), sem passar pelo índice do Telegram. Copia por padrão; com
/// `mover = true` usa `rclone move`. O rclone decide sozinho se a cópia é
/// server-side (mesmo provedor) ou em streaming pelo PC.
pub fn transferir_entre_remotes(
    config: &Config,
    origem_remote: &str,
    origem_caminho: &str,
    destino_remote: &str,
    destino_caminho: &str,
    mover: bool,
) -> Result<Value, String> {
    let or = origem_remote.trim().trim_end_matches(':');
    let dr = destino_remote.trim().trim_end_matches(':');
    if or.is_empty() || dr.is_empty() {
        return Err("Escolha o remote de origem e o de destino.".into());
    }
    let origem_rel = origem_caminho.trim().trim_matches('/');
    let destino_rel = destino_caminho.trim().trim_matches('/');
    if or == dr && origem_rel == destino_rel {
        return Err("Origem e destino são iguais. Escolha pastas diferentes.".into());
    }
    let origem = format!("{or}:{origem_rel}");
    let destino = format!("{dr}:{destino_rel}");
    let acao = if mover { "move" } else { "copy" };

    let bin = rclone(config)?;
    let mut cmd = Command::new(bin);
    cmd.args([
        acao,
        &origem,
        &destino,
        "--use-json-log",
        "--stats",
        "1s",
        "-v",
    ]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let saida = cmd
        .output()
        .map_err(|e| format!("Falha ao executar o rclone: {e}"))?;
    if !saida.status.success() {
        let erro = String::from_utf8_lossy(&saida.stderr).trim().to_string();
        return Err(if erro.is_empty() {
            format!("rclone falhou (código {:?})", saida.status.code())
        } else {
            erro
        });
    }

    // O rclone emite o progresso como JSON no stderr; a última linha com
    // "stats" traz os totais finais da operação.
    let mut bytes = 0u64;
    let mut transferidos = 0u64;
    let mut erros = 0u64;
    let texto = String::from_utf8_lossy(&saida.stderr);
    let texto_stdout = String::from_utf8_lossy(&saida.stdout);
    for linha in texto.lines().chain(texto_stdout.lines()) {
        let Ok(v) = serde_json::from_str::<Value>(linha.trim()) else { continue };
        let Some(st) = v.get("stats") else { continue };
        if let Some(b) = st.get("bytes").and_then(|x| x.as_u64()) {
            bytes = b;
        }
        if let Some(t) = st.get("transfers").and_then(|x| x.as_u64()) {
            transferidos = t;
        }
        if let Some(e) = st.get("errors").and_then(|x| x.as_u64()) {
            erros = e;
        }
    }

    Ok(json!({
        "mover": mover,
        "origem": origem,
        "destino": destino,
        "bytes": bytes,
        "transferidos": transferidos,
        "erros": erros,
    }))
}

/// Abre o assistente `rclone config` em uma janela de terminal.
pub fn configurar(config: &Config) -> Result<(), String> {
    let bin = rclone(config)?;
    let exe = bin.to_string_lossy().to_string();
    let mut cmd = Command::new("cmd");
    cmd.args(["/C", "start", "EliDisk - Google Drive (rclone)", "cmd", "/K", &format!("\"{exe}\" config")]);
    cmd.spawn().map_err(|e| format!("Não foi possível abrir o rclone config: {e}"))?;
    Ok(())
}
