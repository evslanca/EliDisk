use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::domain::models::{tipo_por_nome, Arquivo, Pasta};
use crate::domain::{agora_ms, caminho_pai, normalizar_caminho_virtual};

/// Índice do disco virtual + blobs em `storage/`.
/// Persistência: `index.json` na pasta de dados.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct IndexStore {
    pub arquivos: Vec<Arquivo>,
    pub pastas: Vec<Pasta>,
    /// Marcador de versão do formato.
    pub versao: u32,
}

impl IndexStore {
    pub fn caminho_indice(pasta_dados: &str) -> PathBuf {
        PathBuf::from(pasta_dados).join("index.json")
    }

    pub fn pasta_storage(pasta_dados: &str) -> PathBuf {
        PathBuf::from(pasta_dados).join("storage")
    }

    pub fn carregar(pasta_dados: &str) -> Self {
        let _ = std::fs::create_dir_all(Self::pasta_storage(pasta_dados));
        let caminho = Self::caminho_indice(pasta_dados);
        match std::fs::read_to_string(&caminho) {
            Ok(txt) => {
                let mut s: Self = serde_json::from_str(&txt).unwrap_or_default();
                if s.versao == 0 {
                    s.versao = 1;
                }
                s
            }
            Err(_) => Self { arquivos: Vec::new(), pastas: Vec::new(), versao: 1 },
        }
    }

    pub fn salvar(&self, pasta_dados: &str) {
        let _ = std::fs::create_dir_all(pasta_dados);
        if let Ok(txt) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(Self::caminho_indice(pasta_dados), txt);
        }
    }

    /// Caminho físico do blob de um arquivo.
    pub fn caminho_blob(&self, pasta_dados: &str, arq: &Arquivo) -> PathBuf {
        Self::pasta_storage(pasta_dados).join(&arq.blob)
    }

    pub fn por_caminho(&self, caminho: &str) -> Option<&Arquivo> {
        let c = normalizar_caminho_virtual(caminho);
        self.arquivos.iter().find(|a| a.caminho == c && !a.lixeira)
    }

    #[allow(dead_code)]
    pub fn por_caminho_com_lixeira(&self, caminho: &str) -> Option<&Arquivo> {
        let c = normalizar_caminho_virtual(caminho);
        self.arquivos.iter().find(|a| a.caminho == c)
    }

    /// Arquivos filhos diretos de uma pasta virtual (sem lixeira).
    pub fn listar_em(&self, pasta: &str) -> Vec<&Arquivo> {
        let pai = normalizar_caminho_virtual(pasta);
        self.arquivos
            .iter()
            .filter(|a| !a.lixeira && caminho_pai(&a.caminho) == pai)
            .collect()
    }

    /// Subpastas diretas (derivadas dos caminhos + pastas cadastradas), ordenadas.
    pub fn subpastas(&self, pasta: &str) -> Vec<String> {
        let pai = normalizar_caminho_virtual(pasta);
        let prefixo = if pai == "/" { "/".to_string() } else { format!("{pai}/") };
        let mut set = BTreeSet::new();
        for p in &self.pastas {
            if caminho_pai(&p.caminho) == pai {
                set.insert(p.caminho.clone());
            }
        }
        for a in &self.arquivos {
            if a.lixeira {
                continue;
            }
            if let Some(resto) = a.caminho.strip_prefix(&prefixo) {
                if let Some(i) = resto.find('/') {
                    set.insert(format!("{}{}", prefixo, &resto[..i]));
                }
            }
        }
        set.into_iter().collect()
    }

    /// Existe arquivo (fora da lixeira) ou pasta exatamente neste caminho?
    pub fn existe_item(&self, caminho: &str) -> bool {
        let c = normalizar_caminho_virtual(caminho);
        c != "/"
            && (self.arquivos.iter().any(|a| a.caminho == c && !a.lixeira)
                || self.pastas.iter().any(|p| p.caminho == c))
    }

    pub fn existe_pasta(&self, pasta: &str) -> bool {
        let p = normalizar_caminho_virtual(pasta);
        p == "/" || self.pastas.iter().any(|x| x.caminho == p) || !self.subpastas(&caminho_pai(&p)).is_empty() && self.subpastas(&caminho_pai(&p)).contains(&p)
    }

    pub fn criar_pasta(&mut self, caminho: &str) -> bool {
        let c = normalizar_caminho_virtual(caminho);
        if c == "/" || self.pastas.iter().any(|p| p.caminho == c) {
            return false;
        }
        // Cria ancestrais também (como mkdir -p).
        let mut partes = Vec::new();
        let mut atual = c.clone();
        while atual != "/" {
            partes.push(atual.clone());
            atual = caminho_pai(&atual);
        }
        for p in partes.iter().rev() {
            if !self.pastas.iter().any(|x| &x.caminho == p) {
                self.pastas.push(Pasta::nova(p.clone()));
            }
        }
        true
    }

    /// Cadastra um arquivo novo a partir de um arquivo local (copia para o storage).
    /// Retorna o Arquivo criado/atualizado.
    pub fn importar_local(&mut self, origem: &Path, caminho_virtual: &str, pasta_dados: &str) -> Result<Arquivo, String> {
        let caminho = normalizar_caminho_virtual(caminho_virtual);
        let nome = caminho.rsplit('/').next().unwrap_or("sem-nome").to_string();
        let tamanho = std::fs::metadata(origem).map(|m| m.len()).map_err(|e| e.to_string())?;
        let hash = hash_arquivo(origem);

        if let Some(existente) = self.arquivos.iter_mut().find(|a| a.caminho == caminho && !a.lixeira) {
            let blob_path = Self::pasta_storage(pasta_dados).join(&existente.blob);
            std::fs::copy(origem, &blob_path).map_err(|e| e.to_string())?;
            existente.tamanho = tamanho;
            existente.atualizado_ms = agora_ms();
            existente.hash_simples = hash;
            let criado = existente.clone();
            // Garante pasta pai cadastrada.
            self.criar_pasta(&caminho_pai(&caminho));
            return Ok(criado);
        }

        let mut novo = Arquivo::novo(caminho.clone(), nome, tamanho, tipo_por_nome(&caminho), hash);
        let blob_path = self.caminho_blob(pasta_dados, &novo);
        let _ = std::fs::create_dir_all(Self::pasta_storage(pasta_dados));
        std::fs::copy(origem, &blob_path).map_err(|e| e.to_string())?;
        novo.tamanho = std::fs::metadata(&blob_path).map(|m| m.len()).unwrap_or(tamanho);
        self.arquivos.push(novo.clone());
        self.criar_pasta(&caminho_pai(&caminho));
        let _ = novo; // nome/tipo já usados
        Ok(self.arquivos.iter().find(|a| a.caminho == caminho).cloned().unwrap())
    }

    pub fn mover_para_lixeira(&mut self, caminho: &str) -> bool {
        let c = normalizar_caminho_virtual(caminho);
        let mut mudou = false;
        for a in &mut self.arquivos {
            if a.caminho == c || a.caminho.starts_with(&format!("{c}/")) {
                a.lixeira = true;
                a.atualizado_ms = agora_ms();
                mudou = true;
            }
        }
        mudou
    }

    pub fn restaurar(&mut self, caminho: &str) -> bool {
        let c = normalizar_caminho_virtual(caminho);
        let mut mudou = false;
        for a in &mut self.arquivos {
            if a.caminho == c {
                a.lixeira = false;
                mudou = true;
            }
        }
        mudou
    }

    pub fn excluir_definitivo(&mut self, pasta_dados: &str, caminho: &str) -> bool {
        let c = normalizar_caminho_virtual(caminho);
        let mut blobs = Vec::new();
        self.arquivos.retain(|a| {
            if a.caminho == c {
                blobs.push(a.blob.clone());
                false
            } else {
                true
            }
        });
        for b in blobs {
            let _ = std::fs::remove_file(Self::pasta_storage(pasta_dados).join(b));
        }
        true
    }

    /// Renomeia um arquivo ou uma pasta inteira. Retorna o novo caminho.
    pub fn renomear(&mut self, caminho: &str, novo_nome: &str) -> Result<String, String> {
        let c = normalizar_caminho_virtual(caminho);
        let nome = novo_nome.trim();
        if nome.is_empty() || nome.contains('/') || nome.contains('\\') {
            return Err("Nome inválido: não use barras e não deixe vazio.".into());
        }
        let pai = caminho_pai(&c);
        let novo = if pai == "/" { format!("/{nome}") } else { format!("{pai}/{nome}") };
        if novo == c {
            return Ok(novo);
        }
        if self.arquivos.iter().any(|a| a.caminho == novo) || self.pastas.iter().any(|p| p.caminho == novo) {
            return Err(format!("Já existe um item chamado \"{nome}\"."));
        }
        let eh_pasta = self.pastas.iter().any(|p| p.caminho == c)
            || self.arquivos.iter().any(|a| a.caminho.starts_with(&format!("{c}/")));
        if eh_pasta {
            let prefixo = format!("{c}/");
            let novo_prefixo = format!("{novo}/");
            for p in &mut self.pastas {
                if p.caminho == c {
                    p.caminho = novo.clone();
                } else if let Some(resto) = p.caminho.strip_prefix(&prefixo) {
                    p.caminho = format!("{novo_prefixo}{resto}");
                }
            }
            for a in &mut self.arquivos {
                if a.caminho == c {
                    a.caminho = novo.clone();
                    a.nome = nome.to_string();
                    a.atualizado_ms = agora_ms();
                } else if let Some(resto) = a.caminho.strip_prefix(&prefixo) {
                    a.caminho = format!("{novo_prefixo}{resto}");
                    a.atualizado_ms = agora_ms();
                }
            }
        } else if let Some(a) = self.arquivos.iter_mut().find(|a| a.caminho == c) {
            a.caminho = novo.clone();
            a.nome = nome.to_string();
            a.atualizado_ms = agora_ms();
        } else {
            return Err("Arquivo ou pasta não encontrado.".into());
        }
        Ok(novo)
    }

    /// Move um arquivo ou pasta para outra pasta virtual.
    pub fn mover(&mut self, caminho: &str, destino_pasta: &str) -> Result<String, String> {
        let c = normalizar_caminho_virtual(caminho);
        let destino = normalizar_caminho_virtual(destino_pasta);
        if destino == c || destino.starts_with(&format!("{c}/")) {
            return Err("Não é possível mover uma pasta para dentro dela mesma.".into());
        }
        self.criar_pasta(&destino);
        let nome = c.rsplit('/').next().unwrap_or("item").to_string();
        let novo = if destino == "/" { format!("/{nome}") } else { format!("{destino}/{nome}") };
        if novo == c {
            return Ok(novo);
        }
        if self.arquivos.iter().any(|a| a.caminho == novo) || self.pastas.iter().any(|p| p.caminho == novo) {
            return Err(format!("Já existe \"{nome}\" na pasta de destino."));
        }
        self.renomear(&c, &nome)?;
        // renomear não muda o pai; faz a troca de prefixo completa.
        let prefixo = format!("{c}/");
        let novo_prefixo = format!("{novo}/");
        for p in &mut self.pastas {
            if p.caminho == c {
                p.caminho = novo.clone();
            } else if let Some(resto) = p.caminho.strip_prefix(&prefixo) {
                p.caminho = format!("{novo_prefixo}{resto}");
            }
        }
        for a in &mut self.arquivos {
            if a.caminho == c {
                a.caminho = novo.clone();
                a.atualizado_ms = agora_ms();
            } else if let Some(resto) = a.caminho.strip_prefix(&prefixo) {
                a.caminho = format!("{novo_prefixo}{resto}");
                a.atualizado_ms = agora_ms();
            }
        }
        Ok(novo)
    }

    /// Move um arquivo ou pasta para um caminho completo de destino (com
    /// nome possivelmente novo). Se `sobrescrever`, substitui o destino.
    /// Nunca move para dentro dela mesma nem sobre um ancestral dela.
    pub fn mover_para(
        &mut self,
        caminho: &str,
        destino_completo: &str,
        pasta_dados: &str,
        sobrescrever: bool,
    ) -> Result<String, String> {
        let c = normalizar_caminho_virtual(caminho);
        let dest = normalizar_caminho_virtual(destino_completo);
        if dest == "/"
            || dest == c
            || dest.starts_with(&format!("{c}/"))
            || c.starts_with(&format!("{dest}/"))
        {
            return Err("Destino inválido: não é possível mover para dentro ou sobre a própria pasta.".into());
        }
        let nome_dest = dest.rsplit('/').next().unwrap_or("item").to_string();
        if self.existe_item(&dest) {
            if !sobrescrever {
                return Err(format!("Já existe \"{nome_dest}\" no destino."));
            }
            let prefixo = format!("{dest}/");
            let removidos: Vec<String> = self
                .arquivos
                .iter()
                .filter(|a| a.caminho == dest || a.caminho.starts_with(&prefixo))
                .map(|a| a.blob.clone())
                .collect();
            self.arquivos.retain(|a| !(a.caminho == dest || a.caminho.starts_with(&prefixo)));
            self.pastas.retain(|p| !(p.caminho == dest || p.caminho.starts_with(&prefixo)));
            for b in removidos {
                let _ = std::fs::remove_file(Self::pasta_storage(pasta_dados).join(b));
            }
        }
        self.criar_pasta(&caminho_pai(&dest));
        // Renomeia no lugar (se preciso) e depois troca o prefixo completo.
        let apos = self.renomear(&c, &nome_dest)?;
        if apos == dest {
            return Ok(dest);
        }
        let prefixo = format!("{apos}/");
        let novo_prefixo = format!("{dest}/");
        for p in &mut self.pastas {
            if p.caminho == apos {
                p.caminho = dest.clone();
            } else if let Some(resto) = p.caminho.clone().strip_prefix(&prefixo) {
                p.caminho = format!("{novo_prefixo}{resto}");
            }
        }
        for a in &mut self.arquivos {
            if a.caminho == apos {
                a.caminho = dest.clone();
                a.atualizado_ms = agora_ms();
            } else if let Some(resto) = a.caminho.clone().strip_prefix(&prefixo) {
                a.caminho = format!("{novo_prefixo}{resto}");
                a.atualizado_ms = agora_ms();
            }
        }
        Ok(dest)
    }

    /// Copia um arquivo ou pasta (blobs inclusos) para outra pasta.
    pub fn copiar(&mut self, caminho: &str, destino_pasta: &str, pasta_dados: &str) -> Result<Vec<String>, String> {
        let c = normalizar_caminho_virtual(caminho);
        let destino = normalizar_caminho_virtual(destino_pasta);
        self.criar_pasta(&destino);
        let nome = c.rsplit('/').next().unwrap_or("item").to_string();
        let base = if destino == "/" { format!("/{nome}") } else { format!("{destino}/{nome}") };
        self.copiar_base(&c, &base, pasta_dados, false)
    }

    /// Copia um arquivo ou pasta para um caminho completo de destino
    /// (semântica do COPY do WebDAV). Se `sobrescrever`, substitui o destino.
    pub fn copiar_como(
        &mut self,
        caminho: &str,
        destino_completo: &str,
        pasta_dados: &str,
        sobrescrever: bool,
    ) -> Result<Vec<String>, String> {
        let c = normalizar_caminho_virtual(caminho);
        let destino = normalizar_caminho_virtual(destino_completo);
        if destino == "/" || destino == c {
            return Err("Destino inválido para a cópia.".into());
        }
        self.criar_pasta(&caminho_pai(&destino));
        self.copiar_base(&c, &destino, pasta_dados, sobrescrever)
    }

    fn copiar_base(&mut self, c: &str, base: &str, pasta_dados: &str, sobrescrever: bool) -> Result<Vec<String>, String> {
        if sobrescrever {
            // Remove (arquivos + blobs + pastas) o que já existe no destino.
            let prefixo = format!("{base}/");
            let removidos: Vec<String> = self
                .arquivos
                .iter()
                .filter(|a| a.caminho == base || a.caminho.starts_with(&prefixo))
                .map(|a| a.blob.clone())
                .collect();
            self.arquivos.retain(|a| !(a.caminho == base || a.caminho.starts_with(&prefixo)));
            self.pastas.retain(|p| !(p.caminho == base || p.caminho.starts_with(&prefixo)));
            for b in removidos {
                let _ = std::fs::remove_file(Self::pasta_storage(pasta_dados).join(b));
            }
        }
        let mut criados = Vec::new();

        let arquivos_origem: Vec<Arquivo> = if let Some(a) = self.arquivos.iter().find(|a| a.caminho == c && !a.lixeira) {
            vec![a.clone()]
        } else {
            let prefixo = format!("{c}/");
            self.arquivos
                .iter()
                .filter(|a| !a.lixeira && a.caminho.starts_with(&prefixo))
                .cloned()
                .collect()
        };
        if arquivos_origem.is_empty() {
            // pasta vazia: copia só a estrutura
            self.criar_pasta(base);
            return Ok(vec![base.to_string()]);
        }

        let _ = std::fs::create_dir_all(Self::pasta_storage(pasta_dados));
        for origem in arquivos_origem {
            let resto = origem.caminho.strip_prefix(&format!("{c}/")).unwrap_or(&origem.nome);
            let novo_caminho = if origem.caminho == c {
                base.to_string()
            } else {
                format!("{base}/{resto}")
            };
            if self.arquivos.iter().any(|a| a.caminho == novo_caminho && !a.lixeira) {
                return Err(format!("Já existe \"{novo_caminho}\" no destino."));
            }
            let mut novo = origem.clone();
            novo.id = crate::domain::novo_id("arq");
            novo.blob = format!("{}.bin", novo.id);
            novo.caminho = novo_caminho.clone();
            novo.criado_ms = agora_ms();
            novo.atualizado_ms = agora_ms();
            novo.lixeira = false;
            let de = Self::pasta_storage(pasta_dados).join(&origem.blob);
            let para = Self::pasta_storage(pasta_dados).join(&novo.blob);
            if de.is_file() {
                std::fs::copy(&de, &para).map_err(|e| format!("Falha ao copiar blob: {e}"))?;
            } else {
                let _ = std::fs::write(&para, b"");
            }
            self.criar_pasta(&caminho_pai(&novo_caminho));
            criados.push(novo_caminho.clone());
            self.arquivos.push(novo);
        }
        Ok(criados)
    }

    pub fn definir_tags(&mut self, caminho: &str, tags: Vec<String>) -> bool {
        let c = normalizar_caminho_virtual(caminho);
        if let Some(a) = self.arquivos.iter_mut().find(|a| a.caminho == c) {
            a.tags = tags.into_iter().map(|t| t.trim().to_string()).filter(|t| !t.is_empty()).collect();
            a.atualizado_ms = agora_ms();
            return true;
        }
        false
    }

    pub fn favoritar(&mut self, caminho: &str, valor: bool) -> bool {
        let c = normalizar_caminho_virtual(caminho);
        let mut achou = false;
        for a in &mut self.arquivos {
            if a.caminho == c {
                a.favorito = valor;
                achou = true;
            }
        }
        for p in &mut self.pastas {
            if p.caminho == c {
                p.favorita = valor;
                achou = true;
            }
        }
        achou
    }

    /// Busca inteligente simples: nome, caminho, tags, conversa e tipo.
    /// Ordena por relevância (nome exato > começa com > contém > tag).
    pub fn busca(&self, consulta: &str) -> Vec<&Arquivo> {
        let q = consulta.trim().to_lowercase();
        if q.is_empty() {
            let mut v: Vec<&Arquivo> = self.arquivos.iter().filter(|a| !a.lixeira).collect();
            v.sort_by(|a, b| b.atualizado_ms.cmp(&a.atualizado_ms));
            return v;
        }
        let termos: Vec<&str> = q.split_whitespace().collect();
        let mut achados: Vec<(i32, &Arquivo)> = Vec::new();
        for a in self.arquivos.iter().filter(|a| !a.lixeira) {
            let nome = a.nome.to_lowercase();
            let caminho = a.caminho.to_lowercase();
            let tags = a.tags.join(" ").to_lowercase();
            let conversa = a.conversa.to_lowercase();
            let mut pontos = 0;
            let mut todos = true;
            for t in &termos {
                if nome == *t {
                    pontos += 100;
                } else if nome.starts_with(t) {
                    pontos += 60;
                } else if nome.contains(t) {
                    pontos += 30;
                } else if tags.contains(t) {
                    pontos += 20;
                } else if conversa.contains(t) {
                    pontos += 10;
                } else if caminho.contains(t) || a.tipo.contains(t) {
                    pontos += 5;
                } else {
                    todos = false;
                    break;
                }
            }
            if todos {
                pontos += (a.favorito as i32) * 15;
                achados.push((pontos, a));
            }
        }
        achados.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.atualizado_ms.cmp(&a.1.atualizado_ms)));
        achados.into_iter().map(|(_, a)| a).collect()
    }

    /// Joga uma pasta inteira (com conteúdo) na lixeira.
    pub fn pasta_para_lixeira(&mut self, caminho: &str) -> bool {
        let c = normalizar_caminho_virtual(caminho);
        let prefixo = format!("{c}/");
        let mut mudou = false;
        for a in &mut self.arquivos {
            if a.caminho == c || a.caminho.starts_with(&prefixo) {
                if !a.lixeira {
                    a.lixeira = true;
                    a.atualizado_ms = agora_ms();
                    mudou = true;
                }
            }
        }
        self.pastas.retain(|p| p.caminho != c && !p.caminho.starts_with(&prefixo));
        mudou
    }

    pub fn esvaziar_lixeira(&mut self, pasta_dados: &str) -> usize {
        let mut blobs = Vec::new();
        let antes = self.arquivos.len();
        self.arquivos.retain(|a| {
            if a.lixeira {
                blobs.push(a.blob.clone());
                false
            } else {
                true
            }
        });
        for b in blobs {
            let _ = std::fs::remove_file(Self::pasta_storage(pasta_dados).join(b));
        }
        antes - self.arquivos.len()
    }

    /// Estatísticas rápidas para o painel.
    pub fn total_bytes(&self) -> u64 {
        self.arquivos.iter().filter(|a| !a.lixeira).map(|a| a.tamanho).sum()
    }

    pub fn na_lixeira(&self) -> Vec<&Arquivo> {
        self.arquivos.iter().filter(|a| a.lixeira).collect()
    }

    pub fn recentes(&self, limite: usize) -> Vec<&Arquivo> {
        let mut v: Vec<&Arquivo> = self.arquivos.iter().filter(|a| !a.lixeira).collect();
        v.sort_by(|a, b| b.atualizado_ms.cmp(&a.atualizado_ms));
        v.truncate(limite);
        v
    }
}

/// Hash simples FNV-1a 64-bit do arquivo (hex). Suficiente p/ detectar mudanças locais.
pub fn hash_arquivo(caminho: &Path) -> String {
    let mut f = match std::fs::File::open(caminho) {
        Ok(f) => f,
        Err(_) => return "0".to_string(),
    };
    let mut hash: u64 = 0xcbf29ce484222325;
    let mut buf = [0u8; 8192];
    loop {
        match f.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                for b in &buf[..n] {
                    hash ^= *b as u64;
                    hash = hash.wrapping_mul(0x100000001b3);
                }
            }
            Err(_) => break,
        }
    }
    format!("{:016x}", hash)
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn caminhos_e_listagem() {
        let mut s = IndexStore::default();
        s.criar_pasta("/Fotos/2026");
        assert!(s.subpastas("/").contains(&"/Fotos".to_string()));
        assert!(s.subpastas("/Fotos").contains(&"/Fotos/2026".to_string()));
        assert_eq!(crate::domain::caminho_pai("/Fotos/2026/a.jpg"), "/Fotos/2026");
    }
}
