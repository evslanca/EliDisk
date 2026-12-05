//! Servidor MCP (Model Context Protocol) embutido — transporte stdio.
//!
//! Rode `EliDisk.exe --mcp` e conecte qualquer cliente MCP (OpenCode, Claude
//! Desktop, Cursor...) para controlar o EliDisk por ferramentas: status,
//! arquivos, busca, contas, bots, clonagem, Google Drive, montagem e logs.
//!
//! Protocolo: JSON-RPC 2.0, uma mensagem JSON por linha (MCP stdio).

use std::io::{BufRead, Write};

use serde_json::{json, Value};

use crate::app::Backend;

pub fn rodar() -> Result<(), String> {
    let mut backend = Backend::novo();
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    eprintln!("EliDisk MCP: aguardando mensagens JSON-RPC no stdin...");
    for linha in stdin.lock().lines() {
        let Ok(linha) = linha else { break };
        let linha = linha.trim();
        if linha.is_empty() {
            continue;
        }
        let pedido: Value = match serde_json::from_str(linha) {
            Ok(v) => v,
            Err(e) => {
                let resp = json!({"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":format!("JSON inválido: {e}")}});
                writeln!(stdout, "{resp}").ok();
                stdout.flush().ok();
                continue;
            }
        };
        let id = pedido.get("id").cloned().unwrap_or(Value::Null);
        let metodo = pedido.get("method").and_then(Value::as_str).unwrap_or("");
        let params = pedido.get("params").cloned().unwrap_or_else(|| json!({}));

        // Notificações não têm resposta.
        if metodo.starts_with("notifications/") {
            continue;
        }

        let resposta = match metodo {
            "initialize" => resposta_ok(
                id,
                json!({
                    "protocolVersion": "2024-11-05",
                    "capabilities": {
                        "tools": {},
                        "resources": {},
                        "prompts": {}
                    },
                    "serverInfo": {
                        "name": "elidisk",
                        "version": env!("CARGO_PKG_VERSION"),
                        "title": "EliDisk — Telegram como HD"
                    },
                    "instructions": "Use as ferramentas para consultar e operar o EliDisk. Arquivos, contas, bots, clonagem, Drive e diagnóstico estão disponíveis."
                }),
            ),
            "ping" => resposta_ok(id, json!({})),
            "tools/list" => resposta_ok(id, json!({ "tools": ferramentas() })),
            "tools/call" => {
                let nome = params.get("name").and_then(Value::as_str).unwrap_or("");
                let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
                match chamar(&mut backend, nome, &args) {
                    Ok(v) => resposta_ok(
                        id,
                        json!({
                            "content": [{ "type": "text", "text": serde_json::to_string_pretty(&v).unwrap_or_else(|_| v.to_string()) }],
                            "isError": false
                        }),
                    ),
                    Err(e) => resposta_ok(
                        id,
                        json!({
                            "content": [{ "type": "text", "text": e }],
                            "isError": true
                        }),
                    ),
                }
            }
            "resources/list" => resposta_ok(
                id,
                json!({
                    "resources": [
                        { "uri": "elidisk://estado", "name": "Estado do EliDisk", "mimeType": "application/json" },
                        { "uri": "elidisk://registro", "name": "Registro (últimas linhas)", "mimeType": "application/json" },
                        { "uri": "elidisk://diagnostico", "name": "Diagnóstico do ambiente", "mimeType": "application/json" }
                    ]
                }),
            ),
            "resources/read" => {
                let uri = params.get("uri").and_then(Value::as_str).unwrap_or("");
                let conteudo = match uri {
                    "elidisk://estado" => backend.executar("estado", &[]),
                    "elidisk://registro" => backend.executar("logs", &[json!({"nivel":"info","area":"todas","busca":""})]),
                    "elidisk://diagnostico" => backend.executar("diagnostico", &[]),
                    _ => Err(format!("Recurso desconhecido: {uri}")),
                };
                match conteudo {
                    Ok(v) => resposta_ok(
                        id,
                        json!({
                            "contents": [{
                                "uri": uri,
                                "mimeType": "application/json",
                                "text": serde_json::to_string_pretty(&v).unwrap_or_else(|_| v.to_string())
                            }]
                        }),
                    ),
                    Err(e) => resposta_erro(id, -32602, e),
                }
            }
            "prompts/list" => resposta_ok(id, json!({ "prompts": [] })),
            outro => resposta_erro(id, -32601, format!("Método não suportado: {outro}")),
        };
        if let Ok(txt) = serde_json::to_string(&resposta) {
            writeln!(stdout, "{txt}").ok();
            stdout.flush().ok();
        }
    }
    backend.shutdown();
    Ok(())
}

fn resposta_ok(id: Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn resposta_erro(id: Value, code: i64, message: String) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

fn ferramenta(nome: &str, desc: &str, props: Value, obrigatorios: Value) -> Value {
    json!({
        "name": nome,
        "description": desc,
        "inputSchema": {
            "type": "object",
            "properties": props,
            "required": obrigatorios,
            "additionalProperties": true
        }
    })
}

fn s(desc: &str) -> Value {
    json!({ "type": "string", "description": desc })
}
fn b(desc: &str) -> Value {
    json!({ "type": "boolean", "description": desc })
}
fn arr(desc: &str) -> Value {
    json!({ "type": "array", "items": { "type": "string" }, "description": desc })
}

fn ferramentas() -> Value {
    json!([
        ferramenta("elidisk_status", "Estado completo: login, unidade montada, estatísticas, sincronização, contas e bots.", json!({}), json!([])),
        ferramenta("elidisk_arquivos", "Lista/busca arquivos do índice.", json!({
            "pasta": s("Pasta virtual (padrão /)"),
            "busca": s("Texto livre (nome, tag, conversa)"),
            "categoria": s("Filtrar por tag/categoria"),
            "favoritos": b("Somente favoritos"),
            "lixeira": b("Listar a lixeira")
        }), json!([])),
        ferramenta("elidisk_busca", "Busca inteligente no índice.", json!({ "consulta": s("Termo de busca") }), json!(["consulta"])),
        ferramenta("elidisk_pasta_criar", "Cria uma pasta virtual.", json!({ "caminho": s("Caminho da pasta, ex.: /Projetos/2026") }), json!(["caminho"])),
        ferramenta("elidisk_renomear", "Renomeia arquivo ou pasta.", json!({ "caminho": s("Caminho atual"), "novo_nome": s("Novo nome") }), json!(["caminho", "novo_nome"])),
        ferramenta("elidisk_excluir", "Move arquivo/pasta para a lixeira.", json!({ "caminho": s("Caminho") }), json!(["caminho"])),
        ferramenta("elidisk_restaurar", "Restaura da lixeira.", json!({ "caminho": s("Caminho") }), json!(["caminho"])),
        ferramenta("elidisk_favoritar", "Marca/desmarca favorito.", json!({ "caminho": s("Caminho"), "valor": b("Favorito") }), json!(["caminho", "valor"])),
        ferramenta("elidisk_tags", "Define tags/categorias de um arquivo.", json!({ "caminho": s("Caminho"), "tags": arr("Tags") }), json!(["caminho", "tags"])),
        ferramenta("elidisk_mover", "Move para outra pasta.", json!({ "caminho": s("Caminho"), "destino": s("Pasta de destino") }), json!(["caminho", "destino"])),
        ferramenta("elidisk_copiar", "Copia arquivo/pasta para outra pasta.", json!({ "caminho": s("Caminho"), "destino": s("Pasta de destino") }), json!(["caminho", "destino"])),
        ferramenta("elidisk_importar", "Importa um arquivo local para o índice.", json!({ "caminho_local": s("Arquivo no Windows"), "destino": s("Pasta virtual de destino") }), json!(["caminho_local", "destino"])),
        ferramenta("elidisk_montar", "Monta a unidade em uma letra.", json!({ "letra": s("Letra (ex.: X)") }), json!([])),
        ferramenta("elidisk_desmontar", "Desmonta a unidade.", json!({}), json!([])),
        ferramenta("elidisk_sincronizar", "Inicia a sincronização das conversas marcadas.", json!({}), json!([])),
        ferramenta("elidisk_contas", "Lista contas de Telegram cadastradas.", json!({}), json!([])),
        ferramenta("elidisk_conta_adicionar", "Adiciona uma conta de Telegram.", json!({
            "nome": s("Apelido"), "telefone": s("Telefone +55..."), "api_id": s("api_id (opcional)"), "api_hash": s("api_hash (opcional)")
        }), json!(["nome", "telefone"])),
        ferramenta("elidisk_conta_selecionar", "Troca a conta ativa.", json!({ "id": s("ID da conta") }), json!(["id"])),
        ferramenta("elidisk_bots", "Lista bots cadastrados.", json!({}), json!([])),
        ferramenta("elidisk_bot_salvar", "Cria/edita um bot.", json!({
            "id": s("ID (vazio para criar)"), "nome": s("Nome"), "token": s("Token do BotFather"),
            "comandos": arr("Comandos, ex.: start Inicia o bot"), "ativo": b("Ativo"), "chat_padrao": s("Chat para testes")
        }), json!(["nome", "token"])),
        ferramenta("elidisk_bot_excluir", "Exclui um bot.", json!({ "id": s("ID do bot") }), json!(["id"])),
        ferramenta("elidisk_bot_testar", "Valida o token (getMe) e opcionalmente envia mensagem.", json!({
            "id": s("ID do bot"), "chat": s("Chat para teste (opcional)"), "texto": s("Mensagem (opcional)")
        }), json!(["id"])),
        ferramenta("elidisk_clonar", "Clona conversa/grupo/canal/conta (modo demonstração).", json!({
            "tipo": s("conversa | grupo | canal | conta"), "origem": s("Origem"), "destino": s("Destino"),
            "mensagens": b("Copiar mensagens"), "midias": b("Copiar mídias")
        }), json!(["tipo", "origem", "destino"])),
        ferramenta("elidisk_clone_status", "Status da clonagem atual.", json!({}), json!([])),
        ferramenta("elidisk_drive_status", "Status do Google Drive/rclone.", json!({}), json!([])),
        ferramenta("elidisk_drive_listar", "Lista uma pasta do Google Drive.", json!({ "remote": s("Remote (ex.: gdrive)"), "caminho": s("Caminho no Drive") }), json!([])),
        ferramenta("elidisk_drive_copiar", "Copia do Google Drive para o índice/Telegram.", json!({
            "remote": s("Remote"), "caminho": s("Pasta no Drive"), "destino": s("Pasta virtual de destino")
        }), json!(["caminho", "destino"])),
        ferramenta("elidisk_diagnostico", "Diagnóstico completo do ambiente.", json!({}), json!([])),
        ferramenta("elidisk_logs", "Consulta o registro inteligente.", json!({
            "nivel": s("info | aviso | erro"), "area": s("todas | app | telegram | montagem | sync | bots | drive | mcp | clone"), "busca": s("Texto")
        }), json!([]))
    ])
}

fn chamar(backend: &mut Backend, nome: &str, a: &Value) -> Result<Value, String> {
    let texto = |k: &str| a.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let booleano = |k: &str, padrao: bool| a.get(k).and_then(Value::as_bool).unwrap_or(padrao);
    match nome {
        "elidisk_status" => backend.executar("estado", &[]),
        "elidisk_arquivos" => backend.executar(
            "arquivosListar",
            &[json!({
                "pasta": texto("pasta"),
                "busca": texto("busca"),
                "categoria": texto("categoria"),
                "favoritos": booleano("favoritos", false),
                "lixeira": booleano("lixeira", false),
            })],
        ),
        "elidisk_busca" => backend.executar("arquivosBuscar", &[json!(texto("consulta"))]),
        "elidisk_pasta_criar" => backend.executar("pastaCriar", &[json!(texto("caminho"))]),
        "elidisk_renomear" => backend.executar(
            "arquivoRenomear",
            &[json!({ "caminho": texto("caminho"), "novoNome": texto("novo_nome") })],
        ),
        "elidisk_excluir" => backend.executar("arquivoExcluir", &[json!(texto("caminho"))]),
        "elidisk_restaurar" => backend.executar("arquivoRestaurar", &[json!(texto("caminho"))]),
        "elidisk_favoritar" => backend.executar(
            "arquivoFavoritar",
            &[json!({ "caminho": texto("caminho"), "valor": booleano("valor", true) })],
        ),
        "elidisk_tags" => {
            let tags = a.get("tags").cloned().unwrap_or_else(|| json!([]));
            backend.executar("arquivoTags", &[json!({ "caminho": texto("caminho"), "tags": tags })])
        }
        "elidisk_mover" => backend.executar(
            "arquivoMover",
            &[json!({ "caminho": texto("caminho"), "destino": texto("destino") })],
        ),
        "elidisk_copiar" => backend.executar(
            "arquivoCopiarDireto",
            &[json!({ "caminho": texto("caminho"), "destino": texto("destino") })],
        ),
        "elidisk_importar" => backend.executar(
            "importarArquivo",
            &[json!({ "caminhoLocal": texto("caminho_local"), "destino": texto("destino") })],
        ),
        "elidisk_montar" => {
            let letra = texto("letra");
            backend.executar("montar", &[if letra.is_empty() { json!(null) } else { json!(letra) }])
        }
        "elidisk_desmontar" => backend.executar("desmontar", &[]),
        "elidisk_sincronizar" => backend.executar("sincronizar", &[]),
        "elidisk_contas" => backend.executar("contasListar", &[]),
        "elidisk_conta_adicionar" => backend.executar(
            "contaAdicionar",
            &[json!({
                "nome": texto("nome"), "telefone": texto("telefone"),
                "apiId": texto("api_id"), "apiHash": texto("api_hash")
            })],
        ),
        "elidisk_conta_selecionar" => backend.executar("contaSelecionar", &[json!(texto("id"))]),
        "elidisk_bots" => backend.executar("botsListar", &[]),
        "elidisk_bot_salvar" => {
            let mut obj = a.clone();
            if let Some(o) = obj.as_object_mut() {
                o.insert("chatPadrao".into(), json!(texto("chat_padrao")));
            }
            backend.executar("botSalvar", &[obj])
        }
        "elidisk_bot_excluir" => backend.executar("botExcluir", &[json!(texto("id"))]),
        "elidisk_bot_testar" => backend.executar(
            "botTestar",
            &[json!({ "id": texto("id"), "chat": texto("chat"), "texto": texto("texto") })],
        ),
        "elidisk_clonar" => backend.executar(
            "clonarIniciar",
            &[json!({
                "tipo": texto("tipo"), "origem": texto("origem"), "destino": texto("destino"),
                "mensagens": booleano("mensagens", true), "midias": booleano("midias", true)
            })],
        ),
        "elidisk_clone_status" => backend.executar("clonarStatus", &[]),
        "elidisk_drive_status" => backend.executar("driveStatus", &[]),
        "elidisk_drive_listar" => backend.executar(
            "driveListar",
            &[json!({ "remote": texto("remote"), "caminho": texto("caminho") })],
        ),
        "elidisk_drive_copiar" => backend.executar(
            "driveCopiar",
            &[json!({ "remote": texto("remote"), "caminho": texto("caminho"), "destino": texto("destino") })],
        ),
        "elidisk_diagnostico" => backend.executar("diagnostico", &[]),
        "elidisk_logs" => backend.executar(
            "logs",
            &[json!({ "nivel": texto("nivel"), "area": texto("area"), "busca": texto("busca") })],
        ),
        outro => Err(format!("Ferramenta desconhecida: {outro}")),
    }
}
