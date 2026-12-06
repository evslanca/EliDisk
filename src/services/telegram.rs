//! Serviço de Telegram (trait + implementação).
//!
//! O app original usa a lib GramJS (`telegram` npm, MTProto). No EliDisk a
//! fronteira é esta trait: a UI/engine dependem só dela.
//! - `TelegramMock`: modo demonstração/local — login simulado e arquivos
//!   guardados na pasta de dados. Permite usar o app inteiro sem credenciais.
//! - `TelegramGrammers` (adapter real): ver `docs/TELEGRAM-REAL.md` — a plugar
//!   a crate `grammers` com api_id/api_hash do usuário (my.telegram.org),
//!   mantendo exatamente esta trait (login por código, 2FA, QR via
//!   `qrlogin`, envio/recebimento de mídia nas conversas).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum EstadoLogin {
    Desconectado,
    AguardandoCodigo,
    AguardandoSenha,
    AguardandoQr,
    Conectado,
}

impl EstadoLogin {
    pub fn como_texto(&self) -> &'static str {
        match self {
            EstadoLogin::Desconectado => "Desconectado",
            EstadoLogin::AguardandoCodigo => "Aguardando código",
            EstadoLogin::AguardandoSenha => "Aguardando senha (2FA)",
            EstadoLogin::AguardandoQr => "Aguardando QR",
            EstadoLogin::Conectado => "Conectado",
        }
    }
    pub fn conectado(&self) -> bool {
        *self == EstadoLogin::Conectado
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Conversa {
    pub id: String,
    pub titulo: String,
    pub tipo: String, // "salvas" | "grupo" | "canal" | "usuario"
    pub mensagens: u64,
}

pub trait TelegramService {
    /// `true` quando é o adapter MTProto real (Grammers); `false` no mock.
    fn real(&self) -> bool {
        false
    }
    fn estado(&self) -> &EstadoLogin;
    fn telefone(&self) -> &str;
    /// Inicia login por código (mock: aceita qualquer telefone válido).
    fn iniciar_codigo(&mut self, telefone: &str) -> Result<(), String>;
    /// Restaura uma sessão salva (reconexão automática ao abrir o app).
    fn restaurar_sessao(&mut self, telefone: &str);
    /// Confirma código recebido. Mock: código "00000" força etapa de senha 2FA;
    /// qualquer outro código de 5 dígitos conecta.
    fn confirmar_codigo(&mut self, codigo: &str) -> Result<(), String>;
    /// Confirma senha 2FA (mock: qualquer senha não-vazia conecta).
    fn confirmar_senha(&mut self, senha: &str) -> Result<(), String>;
    /// Inicia login por QR (mock: gera token demonstrativo).
    fn iniciar_qr(&mut self) -> Result<String, String>;
    /// Confirma o QR Code (mock: simula a leitura pelo celular).
    fn confirmar_qr(&mut self) -> Result<(), String>;
    fn cancelar_qr(&mut self);
    fn sair(&mut self);
    fn conversas(&self) -> Vec<Conversa>;
    fn usuario_texto(&self) -> String;
}

/// Implementação de demonstração/local.
#[derive(Debug, Clone)]
pub struct TelegramMock {
    estado: EstadoLogin,
    telefone: String,
    qr_token: String,
}

impl Default for TelegramMock {
    fn default() -> Self {
        Self {
            estado: EstadoLogin::Desconectado,
            telefone: String::new(),
            qr_token: String::new(),
        }
    }
}

impl TelegramService for TelegramMock {
    fn estado(&self) -> &EstadoLogin {
        &self.estado
    }
    fn telefone(&self) -> &str {
        &self.telefone
    }

    fn iniciar_codigo(&mut self, telefone: &str) -> Result<(), String> {
        let t = telefone.trim();
        if t.len() < 8 || !t.starts_with('+') {
            return Err("Informe o telefone no formato internacional, ex.: +5511999999999".to_string());
        }
        self.telefone = t.to_string();
        self.estado = EstadoLogin::AguardandoCodigo;
        Ok(())
    }

    fn restaurar_sessao(&mut self, telefone: &str) {
        self.telefone = telefone.to_string();
        self.estado = EstadoLogin::Conectado;
    }

    fn confirmar_codigo(&mut self, codigo: &str) -> Result<(), String> {
        if self.estado != EstadoLogin::AguardandoCodigo {
            return Err("Nenhum login por código em andamento".to_string());
        }
        let c = codigo.trim();
        if c == "00000" {
            self.estado = EstadoLogin::AguardandoSenha;
            return Ok(());
        }
        if c.len() < 4 || !c.chars().all(|x| x.is_ascii_digit()) {
            return Err("Código inválido (mock: use 12345; 00000 simula 2FA)".to_string());
        }
        self.estado = EstadoLogin::Conectado;
        Ok(())
    }

    fn confirmar_senha(&mut self, senha: &str) -> Result<(), String> {
        if self.estado != EstadoLogin::AguardandoSenha {
            return Err("Nenhuma verificação de senha em andamento".to_string());
        }
        if senha.trim().is_empty() {
            return Err("Digite a senha 2FA".to_string());
        }
        self.estado = EstadoLogin::Conectado;
        Ok(())
    }

    fn iniciar_qr(&mut self) -> Result<String, String> {
        self.qr_token = format!("elidisk-qr-{}", crate::domain::agora_ms());
        self.estado = EstadoLogin::AguardandoQr;
        Ok(self.qr_token.clone())
    }

    fn confirmar_qr(&mut self) -> Result<(), String> {
        if self.estado != EstadoLogin::AguardandoQr {
            return Err("Nenhum QR Code em andamento".to_string());
        }
        self.estado = EstadoLogin::Conectado;
        Ok(())
    }

    fn cancelar_qr(&mut self) {
        if self.estado == EstadoLogin::AguardandoQr {
            self.estado = EstadoLogin::Desconectado;
            self.qr_token.clear();
        }
    }

    fn sair(&mut self) {
        self.estado = EstadoLogin::Desconectado;
        self.qr_token.clear();
    }

    fn conversas(&self) -> Vec<Conversa> {
        vec![
            Conversa { id: "salvas".into(), titulo: "Mensagens salvas".into(), tipo: "salvas".into(), mensagens: 0 },
            Conversa { id: "fotos".into(), titulo: "Fotos".into(), tipo: "grupo".into(), mensagens: 0 },
            Conversa { id: "videos".into(), titulo: "Vídeos".into(), tipo: "grupo".into(), mensagens: 0 },
            Conversa { id: "documentos".into(), titulo: "Documentos".into(), tipo: "grupo".into(), mensagens: 0 },
            Conversa { id: "musicas".into(), titulo: "Músicas".into(), tipo: "grupo".into(), mensagens: 0 },
            Conversa { id: "elidisk".into(), titulo: "EliDisk".into(), tipo: "canal".into(), mensagens: 0 },
            Conversa { id: "backup".into(), titulo: "Backup do celular".into(), tipo: "canal".into(), mensagens: 0 },
            Conversa { id: "equipe".into(), titulo: "Equipe".into(), tipo: "grupo".into(), mensagens: 0 },
        ]
    }

    fn usuario_texto(&self) -> String {
        if self.telefone.is_empty() {
            "Modo demonstração".to_string()
        } else {
            format!("{} (mock)", self.telefone)
        }
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn fluxo_mock_codigos() {
        let mut t = TelegramMock::default();
        t.iniciar_codigo("+5511999999999").unwrap();
        assert_eq!(*t.estado(), EstadoLogin::AguardandoCodigo);
        t.confirmar_codigo("00000").unwrap();
        assert_eq!(*t.estado(), EstadoLogin::AguardandoSenha);
        t.confirmar_senha("segredo").unwrap();
        assert!(t.estado().conectado());
    }
}
