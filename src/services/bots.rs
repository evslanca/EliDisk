//! Bots do Telegram: CRUD local + chamadas à Bot API oficial.
//!
//! Documentação usada: https://core.telegram.org/bots/api
//! (getMe, sendMessage, getUpdates, setMyCommands).
//! Usa o curl.exe nativo do Windows para não carregar um cliente TLS extra.

use std::process::Command;

use serde_json::{json, Value};

use crate::domain::models::BotConfig;

fn curl(args: &[&str]) -> Result<Value, String> {
    let mut cmd = Command::new("curl");
    cmd.args(["--silent", "--show-error", "--max-time", "25"]);
    cmd.args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let saida = cmd.output().map_err(|e| format!("curl não encontrado: {e}"))?;
    let texto = String::from_utf8_lossy(&saida.stdout).to_string();
    let erro = String::from_utf8_lossy(&saida.stderr).to_string();
    if texto.trim().is_empty() {
        return Err(if erro.trim().is_empty() {
            format!("A Bot API não respondeu (código {:?}).", saida.status.code())
        } else {
            erro.trim().to_string()
        });
    }
    let v: Value = serde_json::from_str(&texto)
        .map_err(|e| format!("Resposta inválida da Bot API: {e}"))?;
    if v.get("ok").and_then(Value::as_bool) == Some(false) {
        let desc = v
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or("erro desconhecido");
        return Err(format!("Bot API: {desc}"));
    }
    Ok(v)
}

fn url(bot: &BotConfig, metodo: &str) -> String {
    format!("https://api.telegram.org/bot{}/{}", bot.token.trim(), metodo)
}

/// Valida o token e devolve os dados do bot (getMe).
pub fn info(bot: &BotConfig) -> Result<Value, String> {
    let u = url(bot, "getMe");
    let v = curl(&[&u])?;
    Ok(v.get("result").cloned().unwrap_or(Value::Null))
}

/// Envia uma mensagem de teste.
pub fn enviar(bot: &BotConfig, chat: &str, texto: &str) -> Result<Value, String> {
    if chat.trim().is_empty() {
        return Err("Informe o chat de destino (ex.: @meucanal ou 123456789).".into());
    }
    let u = url(bot, "sendMessage");
    let corpo = json!({ "chat_id": chat.trim(), "text": texto }).to_string();
    let v = curl(&["-X", "POST", "-H", "Content-Type: application/json", "-d", &corpo, &u])?;
    Ok(v.get("result").cloned().unwrap_or(Value::Null))
}

/// Registra os comandos do bot no Telegram (setMyCommands).
pub fn sincronizar_comandos(bot: &BotConfig) -> Result<usize, String> {
    let comandos: Vec<Value> = bot
        .comandos
        .iter()
        .filter(|c| !c.trim().is_empty())
        .take(100)
        .map(|c| {
            let limpo = c.trim().trim_start_matches('/');
            let (cmd, desc) = limpo.split_once(' ').unwrap_or((limpo, "Comando do EliDisk"));
            json!({
                "command": cmd.to_lowercase().chars().filter(|x| x.is_ascii_alphanumeric() || *x == '_').collect::<String>(),
                "description": desc
            })
        })
        .collect();
    let u = url(bot, "setMyCommands");
    let corpo = json!({ "commands": comandos }).to_string();
    curl(&["-X", "POST", "-H", "Content-Type: application/json", "-d", &corpo, &u])?;
    Ok(comandos.len())
}

/// Lê atualizações recentes (getUpdates) — útil para testar o bot.
pub fn atualizacoes(bot: &BotConfig) -> Result<Value, String> {
    let u = url(bot, "getUpdates?timeout=0&limit=20");
    let v = curl(&[&u])?;
    Ok(v.get("result").cloned().unwrap_or_else(|| json!([])))
}

/// Token mascarado para exibir na UI sem vazar o segredo.
pub fn token_mascarado(token: &str) -> String {
    let t = token.trim();
    if t.len() <= 10 {
        return "••••".to_string();
    }
    format!("{}…{}", &t[..6], &t[t.len() - 4..])
}
