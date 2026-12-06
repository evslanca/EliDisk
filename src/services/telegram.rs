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

use std::io::{Read, Seek, SeekFrom, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

use super::transferencia::{
    atualizar, caminho_parcial, limitar_historico, pode_iniciar, PedidoTransferencia,
    ProgressoTransferencia,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum EstadoLogin {
    Desconectado,
    AguardandoCodigo,
    AguardandoSenha,
    AguardandoQr,
    Conectado,
}

impl EstadoLogin {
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

#[allow(dead_code)] // DTO da fronteira MTProto; o fluxo de canais ainda não é exposto pela UI.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MensagemCanal {
    pub id: i32,
    pub data_ms: u64,
    pub arquivo_nome: Option<String>,
    pub arquivo_tamanho: Option<u64>,
    pub arquivo_mime: Option<String>,
    pub msg_id: i32,
    pub hash_simples: Option<String>,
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

    // ---------- transferências reais em chunks (item 2) ----------
    /// Inicia um envio/recebimento em segundo plano. O progresso é lido por
    /// [`Self::transferencias`] enquanto o adapter trabalha.
    fn transferir_iniciar(&mut self, pedido: PedidoTransferencia) -> Result<(), String> {
        let _ = pedido;
        Err("Transferências reais exigem uma conta conectada via MTProto.".to_string())
    }
    /// Pede o cancelamento. O arquivo parcial/diário é mantido para retomar.
    fn transferir_cancelar(&mut self, id: &str) {
        let _ = id;
    }
    /// Remove da lista um job terminado (não mexe em arquivos parciais).
    fn transferir_limpar(&mut self, id: &str) {
        let _ = id;
    }
    fn transferencias(&self) -> Vec<ProgressoTransferencia> {
        Vec::new()
    }

    // ---------- pastas = canais privados (item 3) ----------
    /// Cria um canal privado para a pasta (retorna ID do canal).
    #[allow(dead_code)] // Capacidade preservada para o fluxo de pastas por canal.
    fn criar_canal(&mut self, titulo: &str) -> Result<String, String> {
        let _ = titulo;
        Err("Canais reais exigem MTProto.".to_string())
    }
    /// Lista diálogos que podem servir de pasta/canal.
    #[allow(dead_code)]
    fn listar_canais(&self) -> Vec<Conversa> {
        self.conversas()
    }
    /// Obtém mensagens de um canal (para sincronizar arquivos).
    #[allow(dead_code)]
    fn mensagens_canal(&self, canal_id: &str, limite: usize) -> Result<Vec<MensagemCanal>, String> {
        let _ = (canal_id, limite);
        Err("Canais reais exigem MTProto.".to_string())
    }
    /// Envia arquivo para um canal específico (diferente de "salvas").
    #[allow(dead_code)]
    fn enviar_para_canal(
        &mut self,
        canal_id: &str,
        pedido: PedidoTransferencia,
    ) -> Result<(), String> {
        let _ = (canal_id, pedido);
        Err("Canais reais exigem MTProto.".to_string())
    }
}

/// Implementação de demonstração/local.
#[derive(Debug, Clone)]
pub struct TelegramMock {
    estado: EstadoLogin,
    telefone: String,
    qr_token: String,
    transferencias: Arc<Mutex<Vec<ProgressoTransferencia>>>,
    cancelamentos: Arc<Mutex<std::collections::HashMap<String, Arc<AtomicBool>>>>,
}

impl Default for TelegramMock {
    fn default() -> Self {
        Self {
            estado: EstadoLogin::Desconectado,
            telefone: String::new(),
            qr_token: String::new(),
            transferencias: Arc::new(Mutex::new(Vec::new())),
            cancelamentos: Arc::new(Mutex::new(std::collections::HashMap::new())),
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
            return Err(
                "Informe o telefone no formato internacional, ex.: +5511999999999".to_string(),
            );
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
            Conversa {
                id: "salvas".into(),
                titulo: "Mensagens salvas".into(),
                tipo: "salvas".into(),
                mensagens: 0,
            },
            Conversa {
                id: "fotos".into(),
                titulo: "Fotos".into(),
                tipo: "grupo".into(),
                mensagens: 0,
            },
            Conversa {
                id: "videos".into(),
                titulo: "Vídeos".into(),
                tipo: "grupo".into(),
                mensagens: 0,
            },
            Conversa {
                id: "documentos".into(),
                titulo: "Documentos".into(),
                tipo: "grupo".into(),
                mensagens: 0,
            },
            Conversa {
                id: "musicas".into(),
                titulo: "Músicas".into(),
                tipo: "grupo".into(),
                mensagens: 0,
            },
            Conversa {
                id: "elidisk".into(),
                titulo: "EliDisk".into(),
                tipo: "canal".into(),
                mensagens: 0,
            },
            Conversa {
                id: "backup".into(),
                titulo: "Backup do celular".into(),
                tipo: "canal".into(),
                mensagens: 0,
            },
            Conversa {
                id: "equipe".into(),
                titulo: "Equipe".into(),
                tipo: "grupo".into(),
                mensagens: 0,
            },
        ]
    }

    fn transferir_iniciar(&mut self, pedido: PedidoTransferencia) -> Result<(), String> {
        if !self.estado.conectado() {
            return Err("Conecte-se ao Telegram primeiro para transferir arquivos.".to_string());
        }
        if !pode_iniciar(&self.transferencias, &pedido.direcao) {
            return Err(format!(
                "Limite de {} simultâneas atingido. Aguarde uma terminar.",
                if pedido.direcao == "enviar" {
                    "uploads"
                } else {
                    "downloads"
                }
            ));
        }
        // Evita duplicar o mesmo job em andamento.
        if let Ok(lista) = self.transferencias.lock() {
            if lista
                .iter()
                .any(|p| p.id == pedido.id && p.status == "rodando")
            {
                return Ok(());
            }
        }
        let flag = Arc::new(AtomicBool::new(false));
        if let Ok(mut mapa) = self.cancelamentos.lock() {
            mapa.insert(pedido.id.clone(), flag.clone());
        }
        if let Ok(mut lista) = self.transferencias.lock() {
            lista.retain(|p| p.id != pedido.id);
            lista.push(ProgressoTransferencia::novo(&pedido));
        }
        let lista = self.transferencias.clone();
        let cancelamentos_thread = self.cancelamentos.clone();
        let pedido_thread = pedido.clone();
        std::thread::spawn(move || {
            let resultado = if pedido_thread.direcao == "enviar" {
                simular_envio(&pedido_thread, &lista, &flag)
            } else {
                simular_recebimento(&pedido_thread, &lista, &flag)
            };
            if let Ok(mut mapa) = cancelamentos_thread.lock() {
                mapa.remove(&pedido_thread.id);
            }
            match resultado {
                Ok(msg_id) => atualizar(&lista, &pedido_thread.id, |p| {
                    p.status = "concluida".into();
                    p.feito = p.total;
                    p.msg_id = msg_id;
                    p.retomavel = false;
                    p.mensagem = "Concluído.".into();
                }),
                Err(e) if e == "CANCELADO" => atualizar(&lista, &pedido_thread.id, |p| {
                    p.status = "cancelada".into();
                    p.retomavel = true;
                    p.mensagem = "Cancelado — pode retomar depois.".into();
                }),
                Err(e) => atualizar(&lista, &pedido_thread.id, |p| {
                    p.status = "erro".into();
                    p.retomavel = true;
                    p.mensagem = e;
                }),
            }
            limitar_historico(&lista);
        });
        Ok(())
    }

    fn transferir_cancelar(&mut self, id: &str) {
        if let Ok(mapa) = self.cancelamentos.lock() {
            if let Some(flag) = mapa.get(id) {
                flag.store(true, Ordering::SeqCst);
            }
        }
    }

    fn transferir_limpar(&mut self, id: &str) {
        if let Ok(mut lista) = self.transferencias.lock() {
            lista.retain(|p| !(p.id == id && p.status != "rodando"));
        }
        if let Ok(mut mapa) = self.cancelamentos.lock() {
            mapa.remove(id);
        }
    }

    fn transferencias(&self) -> Vec<ProgressoTransferencia> {
        self.transferencias
            .lock()
            .map(|l| l.clone())
            .unwrap_or_default()
    }

    // ---------- pastas = canais privados (item 3) - mock ----------
    fn criar_canal(&mut self, _titulo: &str) -> Result<String, String> {
        if !self.estado.conectado() {
            return Err("Conecte-se ao Telegram primeiro.".to_string());
        }
        let id = format!("canal_{}", crate::domain::novo_id("mock"));
        // Adiciona à lista de conversas para aparecer no listar_canais
        // (no mock real, isso seria persistido; aqui só volta na próxima chamada)
        Ok(id)
    }

    fn listar_canais(&self) -> Vec<Conversa> {
        self.conversas()
    }

    fn mensagens_canal(
        &self,
        _canal_id: &str,
        limite: usize,
    ) -> Result<Vec<MensagemCanal>, String> {
        if !self.estado.conectado() {
            return Err("Conecte-se ao Telegram primeiro.".to_string());
        }
        // Mock: retorna mensagens simuladas para o canal
        let mut msgs = Vec::new();
        for i in 0..limite.min(5) {
            msgs.push(MensagemCanal {
                id: i as i32 + 1,
                data_ms: crate::domain::agora_ms() - (i as u64 * 3600_000),
                arquivo_nome: Some(format!("arquivo_{}.bin", i + 1)),
                arquivo_tamanho: Some(1024 * 1024),
                arquivo_mime: Some("application/octet-stream".into()),
                msg_id: 1000 + i as i32,
                hash_simples: Some(format!("hash{}", i + 1)),
            });
        }
        Ok(msgs)
    }

    fn enviar_para_canal(
        &mut self,
        canal_id: &str,
        pedido: PedidoTransferencia,
    ) -> Result<(), String> {
        if !self.estado.conectado() {
            return Err("Conecte-se ao Telegram primeiro.".to_string());
        }
        // Reusa a lógica de envio normal, mas para um canal específico
        let mut pedido_canal = pedido;
        pedido_canal.conversa = canal_id.to_string();
        self.transferir_iniciar(pedido_canal)
    }
}

/// Simula o envio local→Telegram lendo o blob em chunks (mesmo motor de
/// progresso/cancelamento do adapter real, sem rede).
fn simular_envio(
    p: &PedidoTransferencia,
    lista: &Arc<Mutex<Vec<ProgressoTransferencia>>>,
    flag: &Arc<AtomicBool>,
) -> Result<i32, String> {
    let mut f = std::fs::File::open(&p.caminho_local)
        .map_err(|e| format!("Falha ao abrir o arquivo para envio: {e}"))?;
    let mut buf = vec![0u8; 128 * 1024];
    let mut feito = 0u64;
    loop {
        if flag.load(Ordering::SeqCst) {
            return Err("CANCELADO".into());
        }
        let n = f
            .read(&mut buf)
            .map_err(|e| format!("Falha ao ler o arquivo: {e}"))?;
        if n == 0 {
            break;
        }
        feito += n as u64;
        atualizar(lista, &p.id, |x| x.feito = feito.min(x.total.max(feito)));
        std::thread::sleep(std::time::Duration::from_millis(6));
    }
    let msg_id = ((crate::domain::agora_ms() % 900_000_000) as i32) + 1;
    Ok(msg_id)
}

/// Simula o recebimento Telegram→local copiando o blob em chunks para
/// `<destino>.part` e renomeando no final (retomada real do `.part`).
fn simular_recebimento(
    p: &PedidoTransferencia,
    lista: &Arc<Mutex<Vec<ProgressoTransferencia>>>,
    flag: &Arc<AtomicBool>,
) -> Result<i32, String> {
    let origem = if !p.cache_local.is_empty() {
        p.cache_local.clone()
    } else {
        p.caminho_local.clone()
    };
    let parcial = caminho_parcial(&p.caminho_local);
    if let Some(pai) = parcial.parent() {
        let _ = std::fs::create_dir_all(pai);
    }
    let mut inicio = std::fs::metadata(&parcial).map(|m| m.len()).unwrap_or(0);
    if p.total > 0 && inicio > p.total {
        let _ = std::fs::remove_file(&parcial);
        inicio = 0;
    }
    let mut entrada = std::fs::File::open(&origem)
        .map_err(|e| format!("Falha ao abrir a origem no cache: {e}"))?;
    if inicio > 0 {
        entrada
            .seek(SeekFrom::Start(inicio))
            .map_err(|e| format!("Falha ao retomar o download: {e}"))?;
    }
    let mut saida = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&parcial)
        .map_err(|e| format!("Falha ao abrir o arquivo parcial: {e}"))?;
    let mut buf = vec![0u8; 128 * 1024];
    let mut feito = inicio;
    atualizar(lista, &p.id, |x| x.feito = feito);
    loop {
        if flag.load(Ordering::SeqCst) {
            return Err("CANCELADO".into());
        }
        let n = entrada
            .read(&mut buf)
            .map_err(|e| format!("Falha ao ler o cache local: {e}"))?;
        if n == 0 {
            break;
        }
        saida
            .write_all(&buf[..n])
            .map_err(|e| format!("Falha ao gravar o download: {e}"))?;
        feito += n as u64;
        atualizar(lista, &p.id, |x| x.feito = feito);
        std::thread::sleep(std::time::Duration::from_millis(6));
    }
    saida.flush().ok();
    drop(saida);
    std::fs::rename(&parcial, &p.caminho_local)
        .map_err(|e| format!("Falha ao concluir o download: {e}"))?;
    let msg_id = ((crate::domain::agora_ms() % 900_000_000) as i32) + 1;
    Ok(msg_id)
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
