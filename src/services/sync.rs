//! Backup e sincronização de pastas locais (recurso aprimorado do EliDisk).
//! - `buscar_mudancas`: compara arquivos locais com o índice (novo/alterado).
//! - `sincronizar_pasta`: importa os arquivos novos/alterados para o disco virtual.
//! - `backup_pasta`: importa a pasta inteira (mesmo que já exista, atualiza).

use std::path::{Path, PathBuf};

use crate::domain::models::PastaSync;
use crate::domain::{agora_ms, normalizar_caminho_virtual};
use crate::infra::store::{hash_arquivo, IndexStore};

#[derive(Debug, Default, Clone)]
pub struct ResultadoSync {
    pub arquivos: usize,
    pub bytes: u64,
    pub ignorados: usize,
}

#[derive(Debug, Clone)]
pub struct Mudanca {
    pub caminho_local: String,
    pub caminho_virtual: String,
    pub motivo: String, // "novo" | "alterado"
    pub tamanho: u64,
}

/// Lista arquivos (recursivo, sem seguir atalhos) sob uma pasta local.
pub fn listar_locais(raiz: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut pilha = vec![raiz.to_path_buf()];
    while let Some(dir) = pilha.pop() {
        let entradas = match std::fs::read_dir(&dir) {
            Ok(e) => e,
            Err(_) => continue,
        };
        for ent in entradas.flatten() {
            let p = ent.path();
            let eh_dir = ent.file_type().map(|t| t.is_dir()).unwrap_or(false);
            if eh_dir {
                pilha.push(p);
            } else if p.is_file() {
                out.push(p);
            }
        }
    }
    out.sort();
    out
}

fn caminho_virtual_para(raiz_local: &Path, destino_virtual: &str, arquivo: &Path) -> String {
    let rel = arquivo.strip_prefix(raiz_local).unwrap_or(arquivo);
    let rel_str = rel.to_string_lossy().replace('\\', "/");
    let base = normalizar_caminho_virtual(destino_virtual);
    let base = if base == "/" { String::new() } else { base };
    normalizar_caminho_virtual(&format!("{base}/{rel_str}"))
}

/// Compara a pasta local com o índice e retorna o que mudaria num sync.
pub fn buscar_mudancas(pasta: &PastaSync, store: &IndexStore) -> Vec<Mudanca> {
    let raiz = Path::new(&pasta.caminho_local);
    let mut out = Vec::new();
    if !raiz.is_dir() {
        return out;
    }
    for arq in listar_locais(raiz) {
        let virt = caminho_virtual_para(raiz, &pasta.destino_virtual, &arq);
        let tamanho = std::fs::metadata(&arq).map(|m| m.len()).unwrap_or(0);
        match store.por_caminho(&virt) {
            None => out.push(Mudanca {
                caminho_local: arq.to_string_lossy().to_string(),
                caminho_virtual: virt,
                motivo: "novo".to_string(),
                tamanho,
            }),
            Some(existente) => {
                let hash = hash_arquivo(&arq);
                if existente.tamanho != tamanho || existente.hash_simples != hash {
                    out.push(Mudanca {
                        caminho_local: arq.to_string_lossy().to_string(),
                        caminho_virtual: virt,
                        motivo: "alterado".to_string(),
                        tamanho,
                    });
                }
            }
        }
    }
    out
}

/// Sincroniza uma pasta: importa apenas novos/alterados (ou todos, se `todos=true`).
pub fn sincronizar_pasta(
    pasta: &mut PastaSync,
    store: &mut IndexStore,
    pasta_dados: &str,
    todos: bool,
) -> Result<ResultadoSync, String> {
    let raiz = Path::new(&pasta.caminho_local);
    if !raiz.is_dir() {
        return Err(format!("Pasta local não encontrada: {}", pasta.caminho_local));
    }
    if !pasta.destino_virtual.trim().is_empty() {
        store.criar_pasta(&pasta.destino_virtual);
    }
    let mut res = ResultadoSync::default();
    for arq in listar_locais(raiz) {
        let virt = caminho_virtual_para(raiz, &pasta.destino_virtual, &arq);
        let tamanho = std::fs::metadata(&arq).map(|m| m.len()).unwrap_or(0);
        if !todos {
            if let Some(existente) = store.por_caminho(&virt) {
                if existente.tamanho == tamanho && existente.hash_simples == hash_arquivo(&arq) {
                    res.ignorados += 1;
                    continue;
                }
            }
        }
        match store.importar_local(&arq, &virt, pasta_dados) {
            Ok(importado) => {
                res.arquivos += 1;
                res.bytes += importado.tamanho;
            }
            Err(_) => res.ignorados += 1,
        }
    }
    pasta.ultima_sync_ms = agora_ms();
    pasta.arquivos_sync = res.arquivos as u64;
    store.salvar(pasta_dados);
    Ok(res)
}
