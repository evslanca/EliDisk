//! Montagem da letra de unidade no Windows.
//!
//! Modo principal (igual ao original): `rclone mount :webdav:` sobre o
//! servidor WebDAV local, com WinFsp (cache, sem limite de 50 MB).
//! Fallback: `net use` no WebDAV nativo do Windows.

use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::Duration;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

const CRIAR_SEM_JANELA: u32 = 0x0800_0000;

pub fn comando_oculto(cmd: &mut Command) {
    #[cfg(windows)]
    cmd.creation_flags(CRIAR_SEM_JANELA);
    let _ = cmd;
}

/// WinFsp instalado? (detecção robusta em `services::winfsp`)
pub fn winfsp_instalado() -> bool {
    super::winfsp::instalado()
}

/// Localiza o rclone.exe: caminho configurado, ao lado do executável
/// (`resources\vendor\rclone.exe`), pasta de dados ou PATH.
pub fn localizar_rclone(configurado: &str) -> Option<PathBuf> {
    let mut candidatos: Vec<PathBuf> = Vec::new();
    if !configurado.trim().is_empty() {
        candidatos.push(PathBuf::from(configurado.trim()));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidatos.push(dir.join("resources/vendor/rclone.exe"));
            candidatos.push(dir.join("vendor/rclone.exe"));
            candidatos.push(dir.join("rclone.exe"));
            candidatos.push(dir.join("resources/rclone.exe"));
        }
    }
    if let Ok(dados) = std::env::var("LOCALAPPDATA") {
        candidatos.push(PathBuf::from(dados).join("EliDisk/rclone.exe"));
    }
    // Desenvolvimento: `dist\resources\vendor` e `resources\vendor` do projeto.
    if let Ok(dir) = std::env::current_dir() {
        candidatos.push(dir.join("dist/resources/vendor/rclone.exe"));
        candidatos.push(dir.join("resources/vendor/rclone.exe"));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidatos.push(dir.join("../../dist/resources/vendor/rclone.exe"));
            candidatos.push(dir.join("../../resources/vendor/rclone.exe"));
        }
    }
    if let Some(p) = candidatos.iter().find(|p| p.is_file()) {
        return Some(p.clone());
    }
    // PATH (rclone instalado pelo usuário)
    let mut cmd = Command::new("where");
    cmd.arg("rclone.exe");
    comando_oculto(&mut cmd);
    if let Ok(o) = cmd.output() {
        if o.status.success() {
            let txt = String::from_utf8_lossy(&o.stdout);
            if let Some(linha) = txt.lines().next() {
                let p = PathBuf::from(linha.trim());
                if p.is_file() {
                    return Some(p);
                }
            }
        }
    }
    candidatos.into_iter().find(|p| p.is_file())
}

pub fn rclone_disponivel(configurado: &str) -> bool {
    localizar_rclone(configurado).is_some()
}

pub fn letra_em_uso(letra: &str) -> bool {
    let l = letra.trim().trim_end_matches(':').to_ascii_uppercase();
    l.len() == 1 && Path::new(&format!("{l}:\\")).exists()
}

/// Letras de unidade livres (C-Z; A/B são disquete).
#[allow(dead_code)]
pub fn letras_livres() -> Vec<char> {
    ('C'..='Z').filter(|c| !Path::new(&format!("{c}:\\")).exists()).collect()
}

#[allow(dead_code)]
pub fn letra_livre(letra: &str) -> bool {
    let l = letra.trim().trim_end_matches(':').to_ascii_uppercase();
    matches!(l.len(), 1) && !letra_em_uso(&l) && ('C'..='Z').contains(&l.chars().next().unwrap_or('@'))
}

fn esperar_unidade(letra: &str, tentativas: u32) -> bool {
    for _ in 0..tentativas {
        if letra_em_uso(letra) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    false
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModoMontagem {
    Rclone,
    Nativo,
    Nenhum,
}

impl ModoMontagem {
    pub fn texto(&self) -> &'static str {
        match self {
            ModoMontagem::Rclone => "rclone + WinFsp (completo)",
            ModoMontagem::Nativo => "WebDAV nativo do Windows (limite de 50 MB/arquivo)",
            ModoMontagem::Nenhum => "não montado",
        }
    }
    pub fn chave(&self) -> &'static str {
        match self {
            ModoMontagem::Rclone => "rclone",
            ModoMontagem::Nativo => "nativo",
            ModoMontagem::Nenhum => "",
        }
    }
}

pub struct Montador {
    pub modo: ModoMontagem,
    pub letra: String,
    pub ultimo_erro: String,
    processo: Option<Child>,
}

impl Default for Montador {
    fn default() -> Self {
        Self { modo: ModoMontagem::Nenhum, letra: String::new(), ultimo_erro: String::new(), processo: None }
    }
}

impl Montador {
    pub fn montado(&self) -> bool {
        self.modo != ModoMontagem::Nenhum
    }

    /// Monta `<letra>:` apontando para o WebDAV local (porta/token dados).
    pub fn montar(
        &mut self,
        letra: &str,
        porta: u16,
        token: &str,
        rotulo: &str,
        cache_gb: u64,
        rclone_configurado: &str,
        pasta_dados: &str,
    ) -> Result<ModoMontagem, String> {
        let letra = letra.trim().trim_end_matches(':').to_ascii_uppercase();
        if letra.len() != 1 || !('C'..='Z').contains(&letra.chars().next().unwrap_or('@')) {
            return Err("Letra de unidade inválida (use uma letra de C a Z)".into());
        }
        if letra_em_uso(&letra) {
            return Err(format!("A letra {letra}: já está em uso. Escolha outra."));
        }
        let unidade = format!("{letra}:");

        // Modo principal: rclone + WinFsp
        if winfsp_instalado() {
            if let Some(rclone) = localizar_rclone(rclone_configurado) {
                let cache_dir = Path::new(pasta_dados).join("cache");
                let _ = std::fs::create_dir_all(&cache_dir);
                let conf_vazia = Path::new(pasta_dados).join("rclone-vazio.conf");
                if !conf_vazia.exists() {
                    let _ = std::fs::write(&conf_vazia, "");
                }
                let mut cmd = Command::new(&rclone);
                cmd.args([
                    "mount",
                    ":webdav:",
                    &unidade,
                    &format!("--webdav-url=http://127.0.0.1:{porta}/"),
                    &format!("--webdav-bearer-token={token}"),
                    "--webdav-vendor=other",
                    "--vfs-cache-mode=full",
                    &format!("--vfs-cache-max-size={}G", cache_gb.max(1)),
                    "--vfs-cache-max-age=168h",
                    "--vfs-write-back=3s",
                    "--vfs-read-chunk-size=16M",
                    "--vfs-read-chunk-size-limit=256M",
                    "--buffer-size=1M",
                    "--dir-cache-time=10s",
                    "--poll-interval=0",
                    "--timeout=2h",
                    "--contimeout=30s",
                    "--low-level-retries=20",
                    "--transfers=2",
                    &format!("--cache-dir={}", cache_dir.display()),
                    &format!("--config={}", conf_vazia.display()),
                    &format!("--volname={rotulo}"),
                    "-o",
                    &format!("FileSystemName={rotulo}"),
                    "--log-level=NOTICE",
                    "--no-checksum",
                ]);
                comando_oculto(&mut cmd);
                cmd.stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null());
                match cmd.spawn() {
                    Ok(filho) => {
                        self.processo = Some(filho);
                        if esperar_unidade(&letra, 60) {
                            self.modo = ModoMontagem::Rclone;
                            self.letra = letra;
                            self.ultimo_erro.clear();
                            return Ok(ModoMontagem::Rclone);
                        }
                        let _ = self.processo.take().map(|mut p| {
                            let _ = p.kill();
                            let _ = p.wait();
                        });
                        self.ultimo_erro =
                            "O rclone iniciou, mas a unidade não apareceu em 30s. Veja o Registro.".into();
                        return Err(self.ultimo_erro.clone());
                    }
                    Err(e) => {
                        self.ultimo_erro = format!("Falha ao iniciar o rclone: {e}");
                        return Err(self.ultimo_erro.clone());
                    }
                }
            }
        }

        // Fallback: WebDAV nativo via API Win32 (WNetAddConnection2W) com a
        // credencial elidisk:<token>. Nada de spawnar net.exe: como processo
        // filho ele falhava localmente (erro 1244) sem nem tentar autenticar
        // no servidor, dependendo de console/sessão do processo pai.
        let mut sc = Command::new("sc");
        sc.args(["start", "WebClient"]);
        comando_oculto(&mut sc);
        let _ = sc.output();

        let url = format!("http://127.0.0.1:{porta}/");
        match montar_nativo(&letra, &url, token) {
            Ok(()) => {
                self.modo = ModoMontagem::Nativo;
                self.letra = letra;
                self.ultimo_erro.clear();
                return Ok(ModoMontagem::Nativo);
            }
            Err(codigo) => {
                self.ultimo_erro = format!(
                    "Não foi possível montar (WinFsp: {}, rclone: {}). Erro de sistema {}.\nInstale o WinFsp para o modo completo.",
                    winfsp_instalado(),
                    rclone_disponivel(rclone_configurado),
                    codigo
                );
                return Err(self.ultimo_erro.clone());
            }
        }
    }

    pub fn desmontar(&mut self) {
        if let Some(mut filho) = self.processo.take() {
            let _ = filho.kill();
            let _ = filho.wait();
        }
        if self.modo == ModoMontagem::Nativo && !self.letra.is_empty() {
            let _ = desmontar_nativo(&self.letra);
        }
        self.modo = ModoMontagem::Nenhum;
        self.letra.clear();
    }
}

// ---------- WebDAV nativo via Win32 (mpr.dll) ----------

#[cfg(windows)]
#[repr(C)]
struct NetResourceW {
    escopo: u32,
    tipo: u32,
    tipo_exibicao: u32,
    uso: u32,
    local: *const u16,
    remoto: *const u16,
    comentario: *const u16,
    provedor: *const u16,
}

#[cfg(windows)]
#[link(name = "mpr")]
extern "system" {
    fn WNetAddConnection2W(recurso: *const NetResourceW, senha: *const u16, usuario: *const u16, flags: u32) -> u32;
    fn WNetCancelConnection2W(nome: *const u16, flags: u32, forcar: i32) -> u32;
}

#[cfg(windows)]
fn wide(texto: &str) -> Vec<u16> {
    texto.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Monta `<letra>:` via redirector WebDAV do Windows. Retorna o código de
/// erro Win32 em caso de falha (0 = sucesso não retorna).
#[cfg(windows)]
fn montar_nativo(letra: &str, url: &str, token: &str) -> Result<(), u32> {
    let local_txt = format!("{letra}:");
    let local = wide(&local_txt);
    let remoto = wide(url);
    let senha = wide(token);
    let usuario = wide("elidisk");
    let recurso = NetResourceW {
        escopo: 1,        // RESOURCE_CONNECTEDGLOBAL
        tipo: 1,          // RESOURCETYPE_DISK
        tipo_exibicao: 0, // RESOURCEDISPLAYTYPE_GENERIC
        uso: 0,
        local: local.as_ptr(),
        remoto: remoto.as_ptr(),
        comentario: std::ptr::null(),
        provedor: std::ptr::null(),
    };
    let codigo = unsafe { WNetAddConnection2W(&recurso, senha.as_ptr(), usuario.as_ptr(), 0) };
    if codigo == 0 {
        Ok(())
    } else {
        Err(codigo)
    }
}

#[cfg(windows)]
fn desmontar_nativo(letra: &str) -> Result<(), u32> {
    let local = wide(&format!("{letra}:"));
    // CONNECT_UPDATE_PROFILE=0 (não persiste), forçar desligamento.
    let codigo = unsafe { WNetCancelConnection2W(local.as_ptr(), 0, 1) };
    if codigo == 0 {
        Ok(())
    } else {
        Err(codigo)
    }
}

#[cfg(not(windows))]
fn montar_nativo(_letra: &str, _url: &str, _token: &str) -> Result<(), u32> {
    Err(1)
}

#[cfg(not(windows))]
fn desmontar_nativo(_letra: &str) -> Result<(), u32> {
    Ok(())
}

impl Drop for Montador {
    fn drop(&mut self) {
        self.desmontar();
    }
}
