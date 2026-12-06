//! Servidor WebDAV local (127.0.0.1, porta efêmera, token Bearer).
//! Expõe o índice + storage como filesystem para o rclone montar a letra
//! (ou para o WebDAV nativo do Windows via `net use`).
//! Métodos: OPTIONS, PROPFIND, PROPPATCH, GET, HEAD, PUT, DELETE, MKCOL,
//! MOVE, COPY, LOCK, UNLOCK — com suporte a Range (206) como no original.

use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{sync_channel, TrySendError};
use std::sync::{Arc, Mutex};

use crate::domain::{agora_ms, caminho_pai, normalizar_caminho_virtual, novo_token_webdav};
use crate::infra::IndexStore;

const WORKERS_WEBDAV: usize = 8;
const FILA_WEBDAV: usize = 64;
const LIMITE_CABECALHO: usize = 64 * 1024;
const LIMITE_CORPO_CONTROLE: usize = 4 * 1024 * 1024;
const LIMITE_PUT_BYTES: u64 = 128 * 1024 * 1024 * 1024;
const MAX_MEDIA_GRANTS: usize = 32;
const MEDIA_GRANT_TTL_MS: u64 = 60 * 60 * 1000;
const CAMINHO_MEDIA: &str = "/__elidisk_media/";

struct MediaGrant {
    caminho: String,
    expira_ms: u64,
}

pub struct WebDavState {
    pub store: Arc<Mutex<IndexStore>>,
    pub pasta_dados: String,
    pub token: String,
    media_grants: Mutex<HashMap<String, MediaGrant>>,
}

impl WebDavState {
    pub fn novo(store: Arc<Mutex<IndexStore>>, pasta_dados: String, token: String) -> Self {
        Self {
            store,
            pasta_dados,
            token,
            media_grants: Mutex::new(HashMap::new()),
        }
    }

    fn resolver_midia(&self, token: &str, renovar: bool) -> Option<String> {
        let agora = agora_ms();
        let caminho = {
            let mut grants = self.media_grants.lock().ok()?;
            let expira_ms = grants.get(token)?.expira_ms;
            if expira_ms <= agora {
                grants.remove(token);
                return None;
            }
            let grant = grants.get_mut(token)?;
            if renovar {
                grant.expira_ms = agora.saturating_add(MEDIA_GRANT_TTL_MS);
            }
            grant.caminho.clone()
        };

        let store = self.store.lock().ok()?;
        store
            .por_caminho(&caminho)
            .is_some_and(|arquivo| !arquivo.lixeira)
            .then_some(caminho)
    }
}

pub struct WebDavServer {
    pub porta: u16,
    parar: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
    state: Arc<WebDavState>,
}

impl WebDavServer {
    pub fn iniciar(state: Arc<WebDavState>) -> Result<Self, String> {
        let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
        let porta = listener.local_addr().map_err(|e| e.to_string())?.port();
        let parar = Arc::new(AtomicBool::new(false));
        let parar_loop = parar.clone();
        let state_loop = state.clone();
        let handle = std::thread::spawn(move || {
            let (tx, rx) = sync_channel(FILA_WEBDAV);
            let rx = Arc::new(Mutex::new(rx));
            let workers: Vec<_> = (0..WORKERS_WEBDAV)
                .map(|_| {
                    let rx = rx.clone();
                    let parar = parar_loop.clone();
                    std::thread::spawn(move || loop {
                        let tarefa = rx.lock().expect("fila WebDAV envenenada").recv();
                        let Ok((stream, state)) = tarefa else { break };
                        if parar.load(Ordering::Acquire) {
                            continue;
                        }
                        atender(stream, state, &parar);
                    })
                })
                .collect();

            for conexao in listener.incoming() {
                if parar_loop.load(Ordering::Acquire) {
                    break;
                }
                if let Ok(stream) = conexao {
                    let _ = stream.set_write_timeout(Some(std::time::Duration::from_secs(10)));
                    match tx.try_send((stream, state_loop.clone())) {
                        Ok(()) => {}
                        Err(TrySendError::Full((mut stream, _))) => {
                            responder(
                                &mut stream,
                                503,
                                "Service Unavailable",
                                &[],
                                b"Servidor ocupado",
                            );
                        }
                        Err(TrySendError::Disconnected(_)) => break,
                    }
                }
            }
            drop(tx);
            for worker in workers {
                let _ = worker.join();
            }
        });
        Ok(Self {
            porta,
            parar,
            handle: Some(handle),
            state,
        })
    }

    pub fn url_midia(&self, caminho: &str) -> Result<(String, String), String> {
        let caminho = normalizar_caminho_virtual(caminho);
        {
            let store = self.state.store.lock().map_err(|e| e.to_string())?;
            if !store
                .por_caminho(&caminho)
                .is_some_and(|arquivo| !arquivo.lixeira)
            {
                return Err("Arquivo de mídia não encontrado.".into());
            }
        }

        let agora = agora_ms();
        let mut grants = self.state.media_grants.lock().map_err(|e| e.to_string())?;
        grants.retain(|_, grant| grant.expira_ms > agora);
        if grants.len() >= MAX_MEDIA_GRANTS {
            if let Some(mais_antigo) = grants
                .iter()
                .min_by_key(|(_, grant)| grant.expira_ms)
                .map(|(token, _)| token.clone())
            {
                grants.remove(&mais_antigo);
            }
        }

        let token = novo_token_webdav();
        grants.insert(
            token.clone(),
            MediaGrant {
                caminho,
                expira_ms: agora.saturating_add(MEDIA_GRANT_TTL_MS),
            },
        );
        Ok((
            format!("http://127.0.0.1:{}{CAMINHO_MEDIA}{token}", self.porta),
            token,
        ))
    }

    pub fn revogar_midia(&self, token: &str) {
        if let Ok(mut grants) = self.state.media_grants.lock() {
            grants.remove(token);
        }
    }

    pub fn parar(&mut self) {
        self.parar.store(true, Ordering::Release);
        let _ = TcpStream::connect(("127.0.0.1", self.porta)); // acorda o accept()
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

impl Drop for WebDavServer {
    fn drop(&mut self) {
        self.parar();
    }
}

fn atender(mut stream: TcpStream, state: Arc<WebDavState>, parar: &AtomicBool) {
    let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(10)));
    let _ = stream.set_write_timeout(Some(std::time::Duration::from_secs(10)));
    let mut cabecalho = Vec::new();
    let mut buf = [0u8; 8192];
    // Lê até o fim dos headers (\r\n\r\n)
    let fim_cabecalho = loop {
        if parar.load(Ordering::Acquire) {
            return;
        }
        match stream.read(&mut buf) {
            Ok(0) | Err(_) => return,
            Ok(n) => {
                cabecalho.extend_from_slice(&buf[..n]);
                if let Some(i) = cabecalho.windows(4).position(|w| w == b"\r\n\r\n") {
                    break i + 4;
                }
                if cabecalho.len() > LIMITE_CABECALHO {
                    responder(
                        &mut stream,
                        431,
                        "Request Header Fields Too Large",
                        &[],
                        b"",
                    );
                    return;
                }
            }
        }
    };
    let texto = String::from_utf8_lossy(&cabecalho[..fim_cabecalho]).to_string();
    let mut linhas = texto.lines();
    let linha_req = match linhas.next() {
        Some(l) => l.to_string(),
        None => return,
    };
    let partes: Vec<&str> = linha_req.split_whitespace().collect();
    if partes.len() < 2 {
        responder(&mut stream, 400, "Bad Request", &[], b"");
        return;
    }
    let metodo = partes[0].to_ascii_uppercase();
    let caminho_bruto = partes[1].split('?').next().unwrap_or("/");
    let caminho = normalizar_caminho_virtual(&decodificar_percent(caminho_bruto));

    let mut headers: HashMap<String, String> = HashMap::new();
    for linha in linhas {
        if linha.is_empty() {
            break;
        }
        if let Some(i) = linha.find(':') {
            headers.insert(
                linha[..i].trim().to_ascii_lowercase(),
                linha[i + 1..].trim().to_string(),
            );
        }
    }

    // URLs de mídia são capabilities aleatórias, somente leitura e limitadas
    // a um arquivo. CORS fica restrito a essas URLs, nunca ao WebDAV geral.
    if let Some(token) = caminho.strip_prefix(CAMINHO_MEDIA) {
        if token.is_empty() || token.contains('/') {
            responder(&mut stream, 404, "Not Found", &[], b"");
            return;
        }
        if !matches!(metodo.as_str(), "GET" | "HEAD" | "OPTIONS") {
            responder(
                &mut stream,
                405,
                "Method Not Allowed",
                &[("Allow", "GET, HEAD, OPTIONS")],
                b"",
            );
            return;
        }
        let Some(caminho_midia) = state.resolver_midia(token, metodo != "OPTIONS") else {
            responder(&mut stream, 404, "Not Found", &[], b"");
            return;
        };

        if metodo == "OPTIONS" {
            let origem_ok = headers.get("origin").map(String::as_str) == Some("null");
            let metodo_pedido = headers
                .get("access-control-request-method")
                .map(String::as_str)
                .unwrap_or("");
            let cabecalhos_ok = headers
                .get("access-control-request-headers")
                .map(|valor| {
                    valor
                        .split(',')
                        .all(|cabecalho| cabecalho.trim().eq_ignore_ascii_case("range"))
                })
                .unwrap_or(true);
            if !origem_ok || !matches!(metodo_pedido, "GET" | "HEAD") || !cabecalhos_ok {
                responder(&mut stream, 403, "Forbidden", &[], b"");
                return;
            }
            let mut cors_headers = vec![
                ("Access-Control-Allow-Origin", "null"),
                ("Access-Control-Allow-Methods", "GET, HEAD"),
                ("Access-Control-Allow-Headers", "Range"),
                ("Access-Control-Max-Age", "600"),
                ("Vary", "Origin"),
            ];
            if headers
                .get("access-control-request-private-network")
                .is_some_and(|valor| valor.eq_ignore_ascii_case("true"))
            {
                cors_headers.push(("Access-Control-Allow-Private-Network", "true"));
            }
            responder(&mut stream, 204, "No Content", &cors_headers, b"");
            return;
        }

        if !matches!(metodo.as_str(), "GET" | "HEAD") {
            responder(
                &mut stream,
                405,
                "Method Not Allowed",
                &[("Allow", "GET, HEAD, OPTIONS")],
                b"",
            );
            return;
        }
        let cors_origin =
            (headers.get("origin").map(String::as_str) == Some("null")).then_some("null");
        baixar(
            &mut stream,
            &state,
            &caminho_midia,
            metodo == "HEAD",
            &headers,
            cors_origin,
        );
        return;
    }

    // Autenticação: Bearer (rclone), Basic ou Digest elidisk:<token>
    // (o redirector WebDAV do Windows bloqueia Basic puro por HTTP via
    // BasicAuthLevel=1, mas aceita Digest — é o que o `net use` usa).
    if !state.token.is_empty() {
        let auth = headers.get("authorization").cloned().unwrap_or_default();
        let digest_ok = autorizado_digest(&auth, &metodo, &state.token);
        if !autorizado(&auth, &state.token) && !digest_ok {
            // Sem desafio Bearer: o rclone envia Bearer de forma proativa e
            // nunca depende do 401; já o redirector do Windows pode se
            // confundir com Bearer à frente. Digest primeiro.
            let desafio = format!(
                "Digest realm=\"EliDisk\", qop=\"auth\", nonce=\"{}\", algorithm=MD5",
                nonce_gerar(&state.token)
            );
            responder(
                &mut stream,
                401,
                "Unauthorized",
                &[
                    ("WWW-Authenticate", &desafio),
                    ("WWW-Authenticate", "Basic realm=\"EliDisk\""),
                    ("WWW-Authenticate", "Bearer"),
                ],
                b"",
            );
            return;
        }
    }

    if headers.contains_key("transfer-encoding") {
        responder(
            &mut stream,
            501,
            "Not Implemented",
            &[],
            "Transfer-Encoding não suportado".as_bytes(),
        );
        return;
    }
    let corpo_len = match headers.get("content-length") {
        Some(v) => match v.parse::<u64>() {
            Ok(n) => n,
            Err(_) => {
                responder(
                    &mut stream,
                    400,
                    "Bad Request",
                    &[],
                    "Content-Length inválido".as_bytes(),
                );
                return;
            }
        },
        None => 0,
    };
    let corpo_inicio = &cabecalho[fim_cabecalho..];
    if metodo == "PUT" {
        if corpo_len > LIMITE_PUT_BYTES {
            responder(&mut stream, 413, "Content Too Large", &[], b"");
            return;
        }
        enviar_stream(
            &mut stream,
            &state,
            &caminho,
            corpo_inicio,
            corpo_len,
            parar,
        );
        return;
    }
    let Ok(corpo_len) = usize::try_from(corpo_len) else {
        responder(&mut stream, 413, "Content Too Large", &[], b"");
        return;
    };
    if corpo_len > LIMITE_CORPO_CONTROLE {
        responder(&mut stream, 413, "Content Too Large", &[], b"");
        return;
    }
    let mut corpo = corpo_inicio
        .iter()
        .take(corpo_len)
        .copied()
        .collect::<Vec<_>>();
    while corpo.len() < corpo_len {
        if parar.load(Ordering::Acquire) {
            return;
        }
        let mut b = [0u8; 8192];
        let restante = (corpo_len - corpo.len()).min(b.len());
        match stream.read(&mut b[..restante]) {
            Ok(0) | Err(_) => {
                responder(&mut stream, 400, "Bad Request", &[], b"Corpo incompleto");
                return;
            }
            Ok(n) => corpo.extend_from_slice(&b[..n]),
        }
    }

    match metodo.as_str() {
        "OPTIONS" => {
            responder(&mut stream, 200, "OK", &[
                ("DAV", "1, 2"),
                (
                    "Allow",
                    "OPTIONS, PROPFIND, PROPPATCH, GET, HEAD, PUT, DELETE, MKCOL, MOVE, COPY, LOCK, UNLOCK",
                ),
            ], b"");
        }
        "PROPFIND" => propfind(&mut stream, &state, &caminho),
        "PROPPATCH" => proppatch(&mut stream, &state, &caminho, &corpo),
        "GET" | "HEAD" => baixar(
            &mut stream,
            &state,
            &caminho,
            metodo == "HEAD",
            &headers,
            None,
        ),
        "PUT" => unreachable!("PUT é tratado por enviar_stream"),
        "DELETE" => {
            let mut store = state.store.lock().unwrap();
            if store.mover_para_lixeira(&caminho) {
                store.salvar(&state.pasta_dados);
                responder(&mut stream, 204, "No Content", &[], b"");
            } else {
                responder(&mut stream, 404, "Not Found", &[], b"");
            }
        }
        "MKCOL" => {
            let mut store = state.store.lock().unwrap();
            store.criar_pasta(&caminho);
            store.salvar(&state.pasta_dados);
            responder(&mut stream, 201, "Created", &[], b"");
        }
        "MOVE" => mover(&mut stream, &state, &caminho, &headers),
        "COPY" => copiar(&mut stream, &state, &caminho, &headers),
        "LOCK" => lock(&mut stream, &state, &caminho),
        "UNLOCK" => responder(&mut stream, 204, "No Content", &[], b""),
        _ => responder(&mut stream, 405, "Method Not Allowed", &[], b""),
    }
}

fn propfind(stream: &mut TcpStream, state: &WebDavState, caminho: &str) {
    let store = state.store.lock().unwrap();
    let mut itens: Vec<(String, bool, u64, u64)> = Vec::new(); // caminho-url, é-pasta, tamanho, modificado
    let eh_pasta = caminho == "/" || store.existe_pasta(caminho);
    if let Some(arq) = store.por_caminho(caminho) {
        itens.push((arq.caminho.clone(), false, arq.tamanho, arq.atualizado_ms));
    } else if eh_pasta {
        itens.push((caminho.to_string(), true, 0, 0));
        for sub in store.subpastas(caminho) {
            itens.push((sub, true, 0, 0));
        }
        for arq in store.listar_em(caminho) {
            itens.push((arq.caminho.clone(), false, arq.tamanho, arq.atualizado_ms));
        }
    } else {
        responder(stream, 404, "Not Found", &[], b"");
        return;
    }
    let mut xml = String::from(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<D:multistatus xmlns:D=\"DAV:\">",
    );
    for (p, eh_pasta, tamanho, modificado) in &itens {
        let href = if *eh_pasta && !p.ends_with('/') {
            format!("{p}/")
        } else {
            p.clone()
        };
        xml.push_str("<D:response><D:href>");
        xml.push_str(&escapar_xml(&href));
        xml.push_str("</D:href><D:propstat><D:prop>");
        if *eh_pasta {
            xml.push_str("<D:resourcetype><D:collection/></D:resourcetype>");
        } else {
            xml.push_str("<D:resourcetype/>");
            xml.push_str(&format!(
                "<D:getcontentlength>{tamanho}</D:getcontentlength>"
            ));
            xml.push_str("<D:supportedlock><D:lockentry><D:lockscope><D:exclusive/></D:lockscope><D:locktype><D:write/></D:locktype></D:lockentry></D:supportedlock>");
        }
        if *modificado > 0 {
            xml.push_str(&format!(
                "<D:getlastmodified>{}</D:getlastmodified>",
                data_http(*modificado)
            ));
        }
        xml.push_str("<D:displayname>");
        xml.push_str(&escapar_xml(p.rsplit('/').next().unwrap_or("EliDisk")));
        xml.push_str("</D:displayname></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response>");
        let _ = caminho_pai(p);
    }
    xml.push_str("</D:multistatus>");
    responder(
        stream,
        207,
        "Multi-Status",
        &[("Content-Type", "application/xml; charset=utf-8")],
        xml.as_bytes(),
    );
}

fn baixar(
    stream: &mut TcpStream,
    state: &WebDavState,
    caminho: &str,
    cabecalho_apenas: bool,
    headers: &HashMap<String, String>,
    cors_origin: Option<&str>,
) {
    enum Alvo {
        Arquivo(std::path::PathBuf, String, u64),
        Pasta(Vec<(String, bool)>),
    }
    let alvo = {
        let store = state.store.lock().unwrap();
        if let Some(a) = store.por_caminho(caminho) {
            Alvo::Arquivo(
                store.caminho_blob(&state.pasta_dados, a),
                a.nome.clone(),
                a.atualizado_ms,
            )
        } else if caminho == "/" || store.existe_pasta(caminho) {
            let mut itens: Vec<(String, bool)> = Vec::new();
            for sub in store.subpastas(caminho) {
                itens.push((sub, true));
            }
            for arq in store.listar_em(caminho) {
                itens.push((arq.caminho.clone(), false));
            }
            Alvo::Pasta(itens)
        } else {
            responder_com_cors(stream, 404, "Not Found", &[], b"", cors_origin);
            return;
        }
    };

    match alvo {
        Alvo::Pasta(itens) => {
            // GET em pasta: listagem HTML simples (como no original).
            let mut corpo = format!(
                "<!doctype html><meta charset=\"utf-8\"><h3>{}</h3><ul>",
                escapar_html(caminho)
            );
            for (p, eh_pasta) in &itens {
                let nome = p.rsplit('/').next().unwrap_or("");
                corpo.push_str(&format!(
                    "<li><a href=\"{}\">{}{}</a></li>",
                    escapar_html(p),
                    escapar_html(nome),
                    if *eh_pasta { "/" } else { "" }
                ));
            }
            corpo.push_str("</ul>");
            let cors = cors_origin
                .map(|origem| {
                    format!(
                "Access-Control-Allow-Origin: {origem}\r\nAccess-Control-Expose-Headers: Accept-Ranges, Content-Range\r\nCache-Control: no-store\r\nVary: Origin\r\n"
                    )
                })
                .unwrap_or_default();
            let cab = format!("HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n{cors}\r\n", corpo.len());
            let _ = stream.write_all(cab.as_bytes());
            if !cabecalho_apenas {
                let _ = stream.write_all(corpo.as_bytes());
            }
        }
        Alvo::Arquivo(blob, nome, atualizado) => {
            let mut arq = match std::fs::File::open(&blob) {
                Ok(f) => f,
                Err(_) => {
                    responder_com_cors(stream, 404, "Not Found", &[], b"", cors_origin);
                    return;
                }
            };
            let total = arq.metadata().map(|m| m.len()).unwrap_or(0);
            let tipo = tipo_conteudo(&nome);
            // Range: bytes=inicio-fim | bytes=inicio- | bytes=-sufixo
            let intervalo = headers.get("range").map(|v| intervalo_range(v, total));
            let (status, inicio, fim, extra) = match intervalo {
                Some(Err(())) => {
                    responder_com_cors(
                        stream,
                        416,
                        "Range Not Satisfiable",
                        &[("Content-Range", &format!("bytes */{total}"))],
                        b"",
                        cors_origin,
                    );
                    return;
                }
                Some(Ok((s, e))) => (
                    206u16,
                    s,
                    e,
                    format!("Content-Range: bytes {s}-{e}/{total}\r\n"),
                ),
                None => (200u16, 0u64, total.saturating_sub(1), String::new()),
            };
            let qtd = if total == 0 { 0 } else { fim + 1 - inicio };
            let cors = cors_origin
                .map(|origem| {
                    format!(
                        "Access-Control-Allow-Origin: {origem}\r\nAccess-Control-Expose-Headers: Accept-Ranges, Content-Range\r\nCache-Control: no-store\r\nVary: Origin\r\n"
                    )
                })
                .unwrap_or_default();
            let cab = format!(
                "HTTP/1.1 {status} {}\r\nContent-Type: {tipo}\r\nContent-Length: {qtd}\r\nAccept-Ranges: bytes\r\nLast-Modified: {}\r\n{extra}{cors}Connection: close\r\n\r\n",
                if status == 206 { "Partial Content" } else { "OK" },
                data_http(atualizado)
            );
            let _ = stream.write_all(cab.as_bytes());
            if !cabecalho_apenas && qtd > 0 {
                if arq.seek(SeekFrom::Start(inicio)).is_ok() {
                    // Escreve o trecho em blocos, sem carregar o arquivo todo.
                    let mut resto = qtd;
                    let mut buf = [0u8; 64 * 1024];
                    while resto > 0 {
                        let quer = resto.min(buf.len() as u64) as usize;
                        match arq.read(&mut buf[..quer]) {
                            Ok(0) | Err(_) => break,
                            Ok(n) => {
                                if stream.write_all(&buf[..n]).is_err() {
                                    break;
                                }
                                resto -= n as u64;
                            }
                        }
                    }
                }
            }
        }
    }
}

fn responder_com_cors(
    stream: &mut TcpStream,
    codigo: u16,
    frase: &str,
    headers: &[(&str, &str)],
    corpo: &[u8],
    cors_origin: Option<&str>,
) {
    if let Some(origem) = cors_origin {
        let mut cabecalhos = headers.to_vec();
        cabecalhos.push(("Access-Control-Allow-Origin", origem));
        cabecalhos.push((
            "Access-Control-Expose-Headers",
            "Accept-Ranges, Content-Range",
        ));
        cabecalhos.push(("Cache-Control", "no-store"));
        cabecalhos.push(("Vary", "Origin"));
        responder(stream, codigo, frase, &cabecalhos, corpo);
    } else {
        responder(stream, codigo, frase, headers, corpo);
    }
}

/// Interpreta `Range: bytes=a-b`, `bytes=a-` ou `bytes=-n`.
/// Ok((inicio, fim_inclusivo)); Err(()) = insatisfazível (416).
fn intervalo_range(valor: &str, total: u64) -> Result<(u64, u64), ()> {
    if total == 0 {
        return Err(());
    }
    let v = valor.trim();
    let faixa = v.strip_prefix("bytes=").ok_or(())?;
    let faixa = faixa.split(',').next().ok_or(())?.trim();
    let (ini, fim) = faixa.split_once('-').ok_or(())?;
    let (ini, fim) = (ini.trim(), fim.trim());
    if ini.is_empty() {
        // sufixo: últimos N bytes
        let n: u64 = fim.parse().map_err(|_| ())?;
        if n == 0 {
            return Err(());
        }
        return Ok((total.saturating_sub(n), total - 1));
    }
    let inicio: u64 = ini.parse().map_err(|_| ())?;
    if inicio >= total {
        return Err(());
    }
    let fim: u64 = if fim.is_empty() {
        total - 1
    } else {
        fim.parse().map_err(|_| ())?
    };
    if fim < inicio {
        return Err(());
    }
    Ok((inicio, fim.min(total - 1)))
}

fn proppatch(stream: &mut TcpStream, state: &WebDavState, caminho: &str, corpo: &[u8]) {
    let (existe, eh_pasta) = {
        let store = state.store.lock().unwrap();
        (
            caminho == "/" || store.existe_pasta(caminho) || store.por_caminho(caminho).is_some(),
            caminho == "/" || store.existe_pasta(caminho),
        )
    };
    if !existe {
        responder(stream, 404, "Not Found", &[], b"");
        return;
    }
    // Aceita (e ignora) as propriedades do Windows, respondendo OK para cada uma.
    let texto: String = String::from_utf8_lossy(corpo).into_owned();
    let mut nomes: Vec<String> = Vec::new();
    let mut resto: &str = &texto;
    while let Some(i) = resto.find('<') {
        resto = &resto[i + 1..];
        let fim = resto
            .find(|c: char| c == '>' || c.is_whitespace() || c == '/')
            .unwrap_or(resto.len());
        let tag = &resto[..fim];
        let nome = tag.rsplit(':').next().unwrap_or("");
        if !nome.is_empty()
            && !matches!(nome, "propertyupdate" | "set" | "prop" | "remove")
            && !nomes.iter().any(|n| n == nome)
        {
            nomes.push(nome.to_string());
        }
        resto = &resto[fim..];
    }
    let props: String = nomes
        .iter()
        .map(|n| {
            format!(
                "<Z:{} xmlns:Z=\"urn:schemas-microsoft-com:\"/>",
                escapar_xml(n)
            )
        })
        .collect();
    let href = if eh_pasta && !caminho.ends_with('/') {
        format!("{caminho}/")
    } else {
        caminho.to_string()
    };
    let xml = format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?><D:multistatus xmlns:D=\"DAV:\"><D:response><D:href>{}</D:href><D:propstat><D:prop>{props}</D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response></D:multistatus>",
        escapar_xml(&href)
    );
    responder(
        stream,
        207,
        "Multi-Status",
        &[("Content-Type", "application/xml; charset=utf-8")],
        xml.as_bytes(),
    );
}

fn destino_de(headers: &HashMap<String, String>) -> Option<String> {
    let bruto = headers.get("destination")?;
    let depois = bruto
        .rfind('/')
        .map(|i| &bruto[i..])
        .unwrap_or(bruto.as_str());
    Some(normalizar_caminho_virtual(&decodificar_percent(depois)))
}

fn sobrescrever_de(headers: &HashMap<String, String>) -> bool {
    headers
        .get("overwrite")
        .map(|v| !v.eq_ignore_ascii_case("F"))
        .unwrap_or(true)
}

fn copiar(
    stream: &mut TcpStream,
    state: &Arc<WebDavState>,
    origem: &str,
    headers: &HashMap<String, String>,
) {
    let Some(destino) = destino_de(headers) else {
        responder(stream, 400, "Bad Request", &[], b"");
        return;
    };
    if origem == "/" {
        responder(stream, 403, "Forbidden", &[], b"");
        return;
    }
    let sobrescrever = sobrescrever_de(headers);
    let (existe_origem, existe_dest) = {
        let store = state.store.lock().unwrap();
        (
            store.por_caminho(origem).is_some() || store.existe_pasta(origem),
            store.por_caminho(&destino).is_some() || store.existe_pasta(&destino),
        )
    };
    if !existe_origem {
        responder(stream, 404, "Not Found", &[], b"");
        return;
    }
    if existe_dest && !sobrescrever {
        responder(stream, 412, "Precondition Failed", &[], b"");
        return;
    }
    let resultado = {
        let mut store = state.store.lock().unwrap();
        let r = store.copiar_como(origem, &destino, &state.pasta_dados, sobrescrever);
        if r.is_ok() {
            store.salvar(&state.pasta_dados);
        }
        r
    };
    match resultado {
        Ok(_) => responder(
            stream,
            if existe_dest { 204 } else { 201 },
            if existe_dest { "No Content" } else { "Created" },
            &[],
            b"",
        ),
        Err(_) => responder(stream, 500, "Internal Server Error", &[], b""),
    }
}

fn lock(stream: &mut TcpStream, state: &WebDavState, caminho: &str) {
    // O Windows cria um arquivo vazio com LOCK antes do PUT: replica o original.
    {
        let mut store = state.store.lock().unwrap();
        if caminho != "/" && store.por_caminho(caminho).is_none() && !store.existe_pasta(caminho) {
            let pai = caminho_pai(caminho);
            if pai == "/" || store.existe_pasta(&pai) {
                let tmp = std::path::Path::new(&state.pasta_dados)
                    .join(format!("tmp-lock-{}", crate::domain::novo_id("lk")));
                let _ = std::fs::create_dir_all(&state.pasta_dados);
                if std::fs::write(&tmp, b"").is_ok() {
                    let _ = store.importar_local(&tmp, caminho, &state.pasta_dados);
                    store.salvar(&state.pasta_dados);
                }
                let _ = std::fs::remove_file(&tmp);
            }
        }
    }
    let token = format!("opaquelocktoken:{}", crate::domain::novo_id("lock"));
    let xml = format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?><D:prop xmlns:D=\"DAV:\"><D:lockdiscovery><D:activelock><D:locktype><D:write/></D:locktype><D:lockscope><D:exclusive/></D:lockscope><D:depth>0</D:depth><D:timeout>Second-3600</D:timeout><D:locktoken><D:href>{token}</D:href></D:locktoken></D:activelock></D:lockdiscovery></D:prop>"
    );
    responder(
        stream,
        200,
        "OK",
        &[
            ("Content-Type", "application/xml; charset=utf-8"),
            ("Lock-Token", &format!("<{token}>")),
        ],
        xml.as_bytes(),
    );
}

fn enviar_stream(
    stream: &mut TcpStream,
    state: &Arc<WebDavState>,
    caminho: &str,
    inicio: &[u8],
    tamanho: u64,
    parar: &AtomicBool,
) {
    let tmp = std::path::Path::new(&state.pasta_dados)
        .join(format!("tmp-put-{}", crate::domain::novo_id("up")));
    let _ = std::fs::create_dir_all(&state.pasta_dados);
    let resultado_arquivo = (|| -> std::io::Result<()> {
        let mut arquivo = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)?;
        let primeiro = inicio
            .len()
            .min(usize::try_from(tamanho).unwrap_or(usize::MAX));
        arquivo.write_all(&inicio[..primeiro])?;
        let mut restante = tamanho.saturating_sub(primeiro as u64);
        let mut buffer = [0u8; 64 * 1024];
        while restante > 0 {
            if parar.load(Ordering::Acquire) {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::Interrupted,
                    "servidor encerrando",
                ));
            }
            let limite = usize::try_from(restante.min(buffer.len() as u64)).unwrap_or(buffer.len());
            let lidos = stream.read(&mut buffer[..limite])?;
            if lidos == 0 {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::UnexpectedEof,
                    "upload incompleto",
                ));
            }
            arquivo.write_all(&buffer[..lidos])?;
            restante -= lidos as u64;
        }
        arquivo.flush()
    })();
    if let Err(e) = resultado_arquivo {
        let _ = std::fs::remove_file(&tmp);
        if e.kind() != std::io::ErrorKind::Interrupted {
            if e.kind() == std::io::ErrorKind::UnexpectedEof
                || e.kind() == std::io::ErrorKind::TimedOut
            {
                responder(stream, 400, "Bad Request", &[], b"Upload incompleto");
            } else {
                responder(stream, 500, "Internal Server Error", &[], b"");
            }
        }
        return;
    }
    let resultado = {
        let mut store = state.store.lock().unwrap();
        let r = store.importar_local(&tmp, caminho, &state.pasta_dados);
        if r.is_ok() {
            store.salvar(&state.pasta_dados);
        }
        r
    };
    let _ = std::fs::remove_file(&tmp);
    match resultado {
        Ok(_) => responder(stream, 201, "Created", &[], b""),
        Err(_) => responder(stream, 500, "Internal Server Error", &[], b""),
    }
}

fn mover(
    stream: &mut TcpStream,
    state: &Arc<WebDavState>,
    origem: &str,
    headers: &HashMap<String, String>,
) {
    let Some(destino) = destino_de(headers) else {
        responder(stream, 400, "Bad Request", &[], b"");
        return;
    };
    if origem == "/" {
        responder(stream, 403, "Forbidden", &[], b"");
        return;
    }
    let sobrescrever = sobrescrever_de(headers);
    let mut store = state.store.lock().unwrap();
    let existe_dest = store.por_caminho(&destino).is_some() || store.existe_pasta(&destino);
    if existe_dest && !sobrescrever {
        responder(stream, 412, "Precondition Failed", &[], b"");
        return;
    }
    if existe_dest && sobrescrever && destino != origem {
        // MOVE com Overwrite: T substitui o destino (arquivos + pastas).
        let prefixo = format!("{destino}/");
        store
            .arquivos
            .retain(|a| !(a.caminho == destino || a.caminho.starts_with(&prefixo)));
        store
            .pastas
            .retain(|p| !(p.caminho == destino || p.caminho.starts_with(&prefixo)));
    }
    let mut mudou = false;
    for a in &mut store.arquivos {
        if a.caminho == origem {
            a.caminho = destino.clone();
            a.nome = destino.rsplit('/').next().unwrap_or("").to_string();
            mudou = true;
        } else if let Some(resto) = a.caminho.strip_prefix(&format!("{origem}/")) {
            a.caminho = format!("{destino}/{resto}");
            mudou = true;
        }
    }
    for p in &mut store.pastas {
        if p.caminho == origem {
            p.caminho = destino.clone();
            mudou = true;
        } else if let Some(resto) = p.caminho.clone().strip_prefix(&format!("{origem}/")) {
            p.caminho = format!("{destino}/{resto}");
            mudou = true;
        }
    }
    if mudou {
        store.salvar(&state.pasta_dados);
        responder(
            stream,
            if existe_dest { 204 } else { 201 },
            if existe_dest { "No Content" } else { "Created" },
            &[],
            b"",
        );
    } else {
        responder(stream, 404, "Not Found", &[], b"");
    }
}

fn md5hex(texto: &str) -> String {
    format!("{:x}", md5::compute(texto.as_bytes()))
}

/// Nonce Digest sem estado: "<ms>.<md5(token:ms)>" — verificável depois.
fn nonce_gerar(token: &str) -> String {
    let ms = crate::domain::agora_ms();
    format!("{}.{}", ms, md5hex(&format!("{token}:{ms}")))
}

fn nonce_valido(token: &str, nonce: &str) -> bool {
    let Some((ms_txt, hash)) = nonce.split_once('.') else {
        return false;
    };
    let Ok(ms) = ms_txt.parse::<u64>() else {
        return false;
    };
    let agora = crate::domain::agora_ms();
    if agora.saturating_sub(ms) > 600_000 || ms > agora + 60_000 {
        return false;
    }
    hash.eq_ignore_ascii_case(&md5hex(&format!("{token}:{ms}")))
}

fn param_digest<'a>(params: &'a str, chave: &str) -> Option<String> {
    for parte in params.split(',') {
        let parte = parte.trim();
        if let Some((k, v)) = parte.split_once('=') {
            if k.trim().eq_ignore_ascii_case(chave) {
                return Some(v.trim().trim_matches('"').to_string());
            }
        }
    }
    None
}

/// Digest MD5 (qop=auth ou legado sem qop) para usuário `elidisk` / senha=token.
fn autorizado_digest(auth: &str, metodo: &str, token: &str) -> bool {
    let Some(params) = auth.strip_prefix("Digest ") else {
        return false;
    };
    let (Some(user), Some(realm), Some(nonce), Some(uri), Some(response)) = (
        param_digest(params, "username"),
        param_digest(params, "realm"),
        param_digest(params, "nonce"),
        param_digest(params, "uri"),
        param_digest(params, "response"),
    ) else {
        return false;
    };
    if user != "elidisk" || realm != "EliDisk" || !nonce_valido(token, &nonce) {
        return false;
    }
    let ha1 = md5hex(&format!("elidisk:EliDisk:{token}"));
    let ha2 = md5hex(&format!("{metodo}:{uri}"));
    let esperado = match (
        param_digest(params, "qop"),
        param_digest(params, "nc"),
        param_digest(params, "cnonce"),
    ) {
        (Some(qop), Some(nc), Some(cnonce)) => {
            md5hex(&format!("{ha1}:{nonce}:{nc}:{cnonce}:{qop}:{ha2}"))
        }
        _ => md5hex(&format!("{ha1}:{nonce}:{ha2}")),
    };
    response.eq_ignore_ascii_case(&esperado)
}

/// Aceita `Bearer <token>` (rclone) ou `Basic base64("elidisk:<token>")`
/// (WebDAV nativo do Windows, que não entende Bearer).
fn autorizado(auth: &str, token: &str) -> bool {
    use base64::Engine as _;
    if auth == format!("Bearer {token}") {
        return true;
    }
    if let Some(b64) = auth.strip_prefix("Basic ") {
        if let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(b64.trim()) {
            let texto = String::from_utf8_lossy(&bytes);
            if let Some((user, pass)) = texto.split_once(':') {
                return user == "elidisk" && pass == token;
            }
        }
    }
    false
}

fn responder(
    stream: &mut TcpStream,
    codigo: u16,
    frase: &str,
    headers: &[(&str, &str)],
    corpo: &[u8],
) {
    let mut resp = format!(
        "HTTP/1.1 {codigo} {frase}\r\nContent-Length: {}\r\nConnection: close\r\n",
        corpo.len()
    );
    for (k, v) in headers {
        resp.push_str(&format!("{k}: {v}\r\n"));
    }
    resp.push_str("\r\n");
    let _ = stream.write_all(resp.as_bytes());
    if !corpo.is_empty() {
        let _ = stream.write_all(corpo);
    }
    let _ = stream.flush();
}

pub fn decodificar_percent(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
            if let Ok(v) = u8::from_str_radix(hex, 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(if bytes[i] == b'+' { b' ' } else { bytes[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

fn escapar_xml(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn escapar_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn tipo_conteudo(nome: &str) -> &'static str {
    let ext = nome.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "mp4" => "video/mp4",
        "mp3" => "audio/mpeg",
        "pdf" => "application/pdf",
        "txt" | "md" => "text/plain; charset=utf-8",
        "html" => "text/html; charset=utf-8",
        "json" => "application/json",
        "zip" => "application/zip",
        _ => "application/octet-stream",
    }
}

/// Formata ms Unix como data HTTP GMT (algoritmo civil a partir de dias).
pub fn data_http(ms: u64) -> String {
    let secs = (ms / 1000) as i64;
    let dias = secs.div_euclid(86_400);
    let resto = secs.rem_euclid(86_400);
    let (h, m, s) = (resto / 3600, (resto % 3600) / 60, resto % 60);
    let semana =
        ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"][((dias + 4).rem_euclid(7)) as usize];
    let (ano, mes, dia) = civil_de_dias(dias);
    let meses = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    format!(
        "{semana}, {:02} {} {} {:02}:{:02}:{:02} GMT",
        dia,
        meses[(mes - 1) as usize],
        ano,
        h,
        m,
        s
    )
}

fn civil_de_dias(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn data_http_basica() {
        assert_eq!(data_http(0), "Thu, 01 Jan 1970 00:00:00 GMT");
        assert_eq!(decodificar_percent("/a%20b/c+d"), "/a b/c d");
    }

    #[test]
    fn autenticacao_bearer_e_basic() {
        use base64::Engine as _;
        assert!(autorizado("Bearer tok-1", "tok-1"));
        assert!(!autorizado("Bearer outro", "tok-1"));
        assert!(!autorizado("", "tok-1"));
        let b64 = base64::engine::general_purpose::STANDARD.encode("elidisk:tok-1");
        assert!(autorizado(&format!("Basic {b64}"), "tok-1"));
        let b64_err = base64::engine::general_purpose::STANDARD.encode("elidisk:errado");
        assert!(!autorizado(&format!("Basic {b64_err}"), "tok-1"));
        let b64_user = base64::engine::general_purpose::STANDARD.encode("outro:tok-1");
        assert!(!autorizado(&format!("Basic {b64_user}"), "tok-1"));
    }

    #[test]
    fn autenticacao_digest() {
        let token = "tok-42";
        let nonce = nonce_gerar(token);
        assert!(nonce_valido(token, &nonce));
        assert!(!nonce_valido("errado", &nonce));
        assert!(!nonce_valido(token, "lixo"));
        let ha1 = md5hex(&format!("elidisk:EliDisk:{token}"));
        let ha2 = md5hex("PROPFIND:/");
        let resp = md5hex(&format!("{ha1}:{nonce}:00000001:abc123:auth:{ha2}"));
        let cab = format!(
            "Digest username=\"elidisk\", realm=\"EliDisk\", nonce=\"{nonce}\", uri=\"/\", qop=auth, nc=00000001, cnonce=\"abc123\", response=\"{resp}\""
        );
        assert!(autorizado_digest(&cab, "PROPFIND", token));
        assert!(!autorizado_digest(&cab, "GET", token));
        assert!(!autorizado_digest(&cab, "PROPFIND", "outro"));
        // legado sem qop
        let resp2 = md5hex(&format!("{ha1}:{nonce}:{ha2}"));
        let cab2 = format!(
            "Digest username=\"elidisk\", realm=\"EliDisk\", nonce=\"{nonce}\", uri=\"/\", response=\"{resp2}\""
        );
        assert!(autorizado_digest(&cab2, "PROPFIND", token));
    }

    #[test]
    fn intervalos_range() {
        assert_eq!(intervalo_range("bytes=0-99", 1000), Ok((0, 99)));
        assert_eq!(intervalo_range("bytes=500-", 1000), Ok((500, 999)));
        assert_eq!(intervalo_range("bytes=-100", 1000), Ok((900, 999)));
        assert_eq!(intervalo_range("bytes=0-99999", 1000), Ok((0, 999)));
        assert!(intervalo_range("bytes=1000-", 1000).is_err());
        assert!(intervalo_range("bytes=200-100", 1000).is_err());
        assert!(intervalo_range("items=0-1", 1000).is_err());
        assert!(intervalo_range("bytes=0-", 0).is_err());
    }
}
