//! Compara pastas locais sincronizadas com o índice do EliDisk.

use std::path::Path;

use crate::domain::models::PastaSync;
use crate::domain::normalizar_caminho_virtual;
use crate::infra::store::{hash_arquivo, IndexStore};

fn caminho_virtual_para(raiz_local: &Path, destino_virtual: &str, arquivo: &Path) -> String {
    let rel = arquivo.strip_prefix(raiz_local).unwrap_or(arquivo);
    let rel_str = rel.to_string_lossy().replace('\\', "/");
    let base = normalizar_caminho_virtual(destino_virtual);
    let base = if base == "/" { String::new() } else { base };
    normalizar_caminho_virtual(&format!("{base}/{rel_str}"))
}

/// Conta mudanças sem acumular todos os caminhos/itens em memória.
pub fn buscar_mudancas(pasta: &PastaSync, store: &IndexStore) -> usize {
    let raiz = Path::new(&pasta.caminho_local);
    if !raiz.is_dir() {
        return 0;
    }

    let mut pilha = vec![raiz.to_path_buf()];
    let mut mudancas = 0;
    while let Some(dir) = pilha.pop() {
        let Ok(entradas) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entrada in entradas.flatten() {
            let caminho = entrada.path();
            let Ok(tipo) = entrada.file_type() else {
                continue;
            };
            if tipo.is_dir() {
                pilha.push(caminho);
                continue;
            }
            if !tipo.is_file() {
                continue;
            }

            let Ok(metadata) = entrada.metadata() else {
                continue;
            };
            let virtual_path = caminho_virtual_para(raiz, &pasta.destino_virtual, &caminho);
            let tamanho = metadata.len();
            match store.por_caminho(&virtual_path) {
                None => mudancas += 1,
                Some(existente)
                    if existente.tamanho != tamanho
                        || existente.hash_simples != hash_arquivo(&caminho) =>
                {
                    mudancas += 1;
                }
                Some(_) => {}
            }
        }
    }
    mudancas
}
