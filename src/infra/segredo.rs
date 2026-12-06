//! Segredos em repouso com DPAPI (paridade com `safeStorage` do original).
//!
//! O app original cifrava `apiHash` e `session` com o DPAPI do Windows antes
//! de gravar o `config.json`. Aqui fazemos o mesmo para o `api_hash`, para os
//! tokens dos bots e para o `api_hash` de cada conta: o JSON guarda apenas
//! `*Enc` em base64, decifrável somente pelo mesmo usuário do Windows.

use base64::Engine as _;
use serde_json::Value;

#[cfg(windows)]
#[repr(C)]
struct DataBlob {
    cb_data: u32,
    pb_data: *mut u8,
}

#[cfg(windows)]
#[link(name = "crypt32")]
extern "system" {
    fn CryptProtectData(
        entrada: *const DataBlob,
        descricao: *const u16,
        entropia: *const DataBlob,
        reservado: *mut std::ffi::c_void,
        prompt: *mut std::ffi::c_void,
        flags: u32,
        saida: *mut DataBlob,
    ) -> i32;
    fn CryptUnprotectData(
        entrada: *const DataBlob,
        descricao: *mut *mut u16,
        entropia: *const DataBlob,
        reservado: *mut std::ffi::c_void,
        prompt: *mut std::ffi::c_void,
        flags: u32,
        saida: *mut DataBlob,
    ) -> i32;
}

#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
    fn LocalFree(ptr: *mut std::ffi::c_void) -> *mut std::ffi::c_void;
}

/// `CRYPTPROTECT_UI_FORBIDDEN` — nunca mostra prompt na cara do usuário.
#[cfg(windows)]
const SEM_PROMPT: u32 = 0x1;

/// Cifra um texto com DPAPI e devolve base64. `None` se não for possível.
pub fn proteger(texto: &str) -> Option<String> {
    if texto.is_empty() {
        return None;
    }
    #[cfg(windows)]
    {
        let mut entrada = texto.as_bytes().to_vec();
        let blob_in = DataBlob {
            cb_data: entrada.len() as u32,
            pb_data: entrada.as_mut_ptr(),
        };
        let mut blob_out = DataBlob {
            cb_data: 0,
            pb_data: std::ptr::null_mut(),
        };
        let ok = unsafe {
            CryptProtectData(
                &blob_in,
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                SEM_PROMPT,
                &mut blob_out,
            )
        };
        if ok == 0 || blob_out.pb_data.is_null() {
            return None;
        }
        let bytes =
            unsafe { std::slice::from_raw_parts(blob_out.pb_data, blob_out.cb_data as usize) };
        let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
        unsafe {
            LocalFree(blob_out.pb_data as *mut std::ffi::c_void);
        }
        Some(b64)
    }
    #[cfg(not(windows))]
    {
        let _ = texto;
        None
    }
}

/// Decifra um base64 gerado por [`proteger`]. `None` se não for possível.
pub fn revelar(b64: &str) -> Option<String> {
    if b64.is_empty() {
        return None;
    }
    let bytes = base64::engine::general_purpose::STANDARD.decode(b64).ok()?;
    #[cfg(windows)]
    {
        let mut entrada = bytes;
        let blob_in = DataBlob {
            cb_data: entrada.len() as u32,
            pb_data: entrada.as_mut_ptr(),
        };
        let mut blob_out = DataBlob {
            cb_data: 0,
            pb_data: std::ptr::null_mut(),
        };
        let ok = unsafe {
            CryptUnprotectData(
                &blob_in,
                std::ptr::null_mut(),
                std::ptr::null(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                SEM_PROMPT,
                &mut blob_out,
            )
        };
        if ok == 0 || blob_out.pb_data.is_null() {
            return None;
        }
        let saida =
            unsafe { std::slice::from_raw_parts(blob_out.pb_data, blob_out.cb_data as usize) };
        let texto = String::from_utf8(saida.to_vec()).ok();
        unsafe {
            LocalFree(blob_out.pb_data as *mut std::ffi::c_void);
        }
        texto
    }
    #[cfg(not(windows))]
    {
        let _ = bytes;
        None
    }
}

fn cifrar_campo(obj: &mut Value, campo: &str, cifrado: &str) {
    let Some(valor) = obj.get(campo).and_then(Value::as_str).map(str::to_string) else {
        return;
    };
    if valor.is_empty() {
        return;
    }
    if let Some(b64) = proteger(&valor) {
        obj[cifrado] = Value::String(b64);
        if let Some(mapa) = obj.as_object_mut() {
            mapa.remove(campo);
        }
    }
}

fn revelar_campo(obj: &mut Value, campo: &str, cifrado: &str) {
    let Some(b64) = obj.get(cifrado).and_then(Value::as_str).map(str::to_string) else {
        return;
    };
    if let Some(mapa) = obj.as_object_mut() {
        mapa.remove(cifrado);
    }
    if let Some(texto) = revelar(&b64) {
        obj[campo] = Value::String(texto);
    }
}

/// Substitui segredos por versões cifradas antes de gravar o config.json.
pub fn cifrar_campos(config: &mut Value) {
    cifrar_campo(config, "api_hash", "apiHashEnc");
    cifrar_campo(config, "token_webdav", "tokenWebdavEnc");
    for lista in ["contas", "bots"] {
        if let Some(arr) = config.get_mut(lista).and_then(Value::as_array_mut) {
            for item in arr {
                if lista == "bots" {
                    cifrar_campo(item, "token", "tokenEnc");
                } else {
                    cifrar_campo(item, "api_hash", "apiHashEnc");
                }
            }
        }
    }
}

/// Restaura os segredos cifrados ao carregar o config.json.
pub fn revelar_campos(config: &mut Value) {
    revelar_campo(config, "api_hash", "apiHashEnc");
    revelar_campo(config, "token_webdav", "tokenWebdavEnc");
    for lista in ["contas", "bots"] {
        if let Some(arr) = config.get_mut(lista).and_then(Value::as_array_mut) {
            for item in arr {
                if lista == "bots" {
                    revelar_campo(item, "token", "tokenEnc");
                } else {
                    revelar_campo(item, "api_hash", "apiHashEnc");
                }
            }
        }
    }
}

#[cfg(all(test, windows))]
mod testes {
    use super::*;

    #[test]
    fn ida_e_volta() {
        let segredo = "12345:token-do-botfather";
        let cifrado = proteger(segredo).expect("deve cifrar");
        assert_ne!(cifrado, segredo);
        assert_eq!(revelar(&cifrado).as_deref(), Some(segredo));
    }

    #[test]
    fn campos_do_config() {
        let mut v = serde_json::json!({
            "api_hash": "hash-secreto",
            "bots": [{ "token": "token-secreto" }],
            "contas": [{ "api_hash": "hash-conta" }],
        });
        cifrar_campos(&mut v);
        assert!(v.get("api_hash").is_none());
        assert!(v["bots"][0].get("token").is_none());
        revelar_campos(&mut v);
        assert_eq!(v["api_hash"], "hash-secreto");
        assert_eq!(v["bots"][0]["token"], "token-secreto");
        assert_eq!(v["contas"][0]["api_hash"], "hash-conta");
    }
}
