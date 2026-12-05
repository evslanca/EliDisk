//! Embute no executável (Windows, via rc.exe do SDK):
//! - o ícone (favicon do .exe): ICO multi-tamanho gerado de `src/ui/icon.png`;
//! - o VERSIONINFO (FileVersion/ProductVersion) a partir da versão do Cargo.toml.
//! Se o rc.exe não existir na máquina de build, apenas avisa e segue sem recurso
//! (o app continua funcionando; só perde o ícone no Explorer/propriedades).

use std::io::Write;
use std::path::{Path, PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=src/ui/icon.png");
    println!("cargo:rerun-if-changed=Cargo.toml");
    println!("cargo:rerun-if-changed=build.rs");
    if !cfg!(windows) {
        return;
    }
    let out = match std::env::var("OUT_DIR") {
        Ok(v) => PathBuf::from(v),
        Err(_) => return,
    };
    let manifesto = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default());
    let ico = out.join("elidisk.ico");
    if let Err(e) = gerar_ico(&manifesto.join("src/ui/icon.png"), &ico) {
        println!("cargo:warning=icone do exe nao gerado: {e}");
        return;
    }
    let Some(rc) = localizar_rc() else {
        println!("cargo:warning=rc.exe nao encontrado; icone/versao do exe nao embutidos");
        return;
    };
    let (maj, min, pat, build) = versao();
    let rc_txt = TEMPLATE_RC
        .replace("%ICO_PATH%", &ico.to_string_lossy().replace('\\', "/"))
        .replace("%VMAJ%", &maj.to_string())
        .replace("%VMIN%", &min.to_string())
        .replace("%VPAT%", &pat.to_string())
        .replace("%VBUILD%", &build.to_string());
    let rc_path = out.join("elidisk.rc");
    let res_path = out.join("elidisk.res");
    if std::fs::write(&rc_path, rc_txt).is_err() {
        return;
    }
    let status = Command::new(&rc)
        .arg("/nologo")
        .arg("/fo")
        .arg(&res_path)
        .arg(&rc_path)
        .current_dir(&out)
        .status();
    match status {
        Ok(s) if s.success() => {
            println!("cargo:rustc-link-arg={}", res_path.display());
        }
        other => {
            println!("cargo:warning=rc.exe falhou ({other:?}); icone do exe nao embutido");
        }
    }
}

use std::process::Command;

const TEMPLATE_RC: &str = r#"1 ICON "%ICO_PATH%"
1 VERSIONINFO
FILEVERSION %VMAJ%,%VMIN%,%VPAT%,%VBUILD%
PRODUCTVERSION %VMAJ%,%VMIN%,%VPAT%,%VBUILD%
FILEFLAGSMASK 0x3fL
FILEFLAGS 0x0L
FILEOS 0x40004L
FILETYPE 0x1L
FILESUBTYPE 0x0L
BEGIN
 BLOCK "StringFileInfo"
 BEGIN
  BLOCK "041604b0"
  BEGIN
   VALUE "FileDescription", "EliDisk - Telegram como unidade de disco\0"
   VALUE "FileVersion", "%VMAJ%.%VMIN%.%VPAT%.%VBUILD%\0"
   VALUE "OriginalFilename", "EliDisk.exe\0"
   VALUE "ProductName", "EliDisk\0"
   VALUE "ProductVersion", "%VMAJ%.%VMIN%.%VPAT%.%VBUILD%\0"
   VALUE "CompanyName", "EliDisk\0"
  END
 END
 BLOCK "VarFileInfo"
 BEGIN
  VALUE "Translation", 0x416, 1200
 END
END
"#;

fn versao() -> (u32, u32, u32, u32) {
    let v = std::env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.0.0".into());
    let mut it = v.split('.').map(|p| {
        p.chars()
            .take_while(|c| c.is_ascii_digit())
            .collect::<String>()
            .parse::<u32>()
            .unwrap_or(0)
    });
    (it.next().unwrap_or(0), it.next().unwrap_or(0), it.next().unwrap_or(0), 0)
}

fn localizar_rc() -> Option<PathBuf> {
    if let Ok(rc) = std::env::var("RC") {
        let p = PathBuf::from(rc);
        if p.is_file() {
            return Some(p);
        }
    }
    for base in [
        r"C:\Program Files (x86)\Windows Kits\10\bin",
        r"C:\Program Files\Windows Kits\10\bin",
    ] {
        let Ok(rd) = std::fs::read_dir(base) else { continue };
        let mut versoes: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
        versoes.sort_by(|a, b| b.cmp(a));
        for v in versoes {
            let cand = v.join("x64/rc.exe");
            if cand.is_file() {
                return Some(cand);
            }
        }
    }
    None
}

/// Gera um .ico multi-tamanho (16..256, PNG por entrada) a partir do PNG-fonte.
/// Se a decodificação falhar, copia o PNG original como entrada única (512).
fn gerar_ico(origem: &Path, destino: &Path) -> Result<(), String> {
    let bytes = std::fs::read(origem).map_err(|e| e.to_string())?;
    let entradas: Vec<(u32, Vec<u8>)> = match decodificar_rgba(&bytes) {
        Ok((rgba, larg, alt)) => [16u32, 24, 32, 48, 64, 128, 256]
            .iter()
            .filter_map(|&s| {
                let pequeno = redimensionar(&rgba, larg, alt, s, s);
                codificar_png(&pequeno, s, s).ok().map(|b| (s, b))
            })
            .collect(),
        Err(_) => Vec::new(),
    };
    let entradas = if entradas.is_empty() {
        vec![(512u32, bytes.clone())]
    } else {
        entradas
    };
    let n = entradas.len() as u16;
    let mut ico: Vec<u8> = Vec::new();
    ico.extend_from_slice(&0u16.to_le_bytes()); // reservado
    ico.extend_from_slice(&1u16.to_le_bytes()); // tipo: ícone
    ico.extend_from_slice(&n.to_le_bytes()); // quantidade
    let mut desloc = 6u32 + 16 * n as u32;
    for (tam, dados) in &entradas {
        let byte_dim = if *tam >= 256 { 0u8 } else { *tam as u8 };
        ico.push(byte_dim); // largura
        ico.push(byte_dim); // altura
        ico.push(0); // paleta
        ico.push(0); // reservado
        ico.extend_from_slice(&1u16.to_le_bytes()); // planos
        ico.extend_from_slice(&32u16.to_le_bytes()); // bits por pixel
        ico.extend_from_slice(&(dados.len() as u32).to_le_bytes());
        ico.extend_from_slice(&desloc.to_le_bytes());
        desloc += dados.len() as u32;
    }
    for (_, dados) in &entradas {
        ico.extend_from_slice(dados);
    }
    let mut arq = std::fs::File::create(destino).map_err(|e| e.to_string())?;
    arq.write_all(&ico).map_err(|e| e.to_string())
}

fn decodificar_rgba(bytes: &[u8]) -> Result<(Vec<u8>, u32, u32), String> {
    let decoder = png::Decoder::new(bytes);
    let mut reader = decoder.read_info().map_err(|e| e.to_string())?;
    let mut buf = vec![0u8; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).map_err(|e| e.to_string())?;
    let (larg, alt) = (info.width, info.height);
    let brutos = &buf[..info.buffer_size()];
    let rgba = match info.color_type {
        png::ColorType::Rgba => brutos.to_vec(),
        png::ColorType::Rgb => {
            let mut out = Vec::with_capacity((larg * alt * 4) as usize);
            for px in brutos.chunks_exact(3) {
                out.extend_from_slice(&[px[0], px[1], px[2], 255]);
            }
            out
        }
        png::ColorType::Grayscale => {
            let mut out = Vec::with_capacity((larg * alt * 4) as usize);
            for &g in brutos {
                out.extend_from_slice(&[g, g, g, 255]);
            }
            out
        }
        png::ColorType::GrayscaleAlpha => {
            let mut out = Vec::with_capacity((larg * alt * 4) as usize);
            for px in brutos.chunks_exact(2) {
                out.extend_from_slice(&[px[0], px[0], px[0], px[1]]);
            }
            out
        }
        outro => return Err(format!("tipo de cor nao suportado: {outro:?}")),
    };
    Ok((rgba, larg, alt))
}

fn redimensionar(origem: &[u8], larg: u32, alt: u32, nova_l: u32, nova_a: u32) -> Vec<u8> {
    let mut out = vec![0u8; (nova_l * nova_a * 4) as usize];
    for y in 0..nova_a {
        for x in 0..nova_l {
            let sx = (x * larg / nova_l.max(1)).min(larg.saturating_sub(1));
            let sy = (y * alt / nova_a.max(1)).min(alt.saturating_sub(1));
            let si = ((sy * larg + sx) * 4) as usize;
            let di = ((y * nova_l + x) * 4) as usize;
            if si + 4 <= origem.len() && di + 4 <= out.len() {
                out[di..di + 4].copy_from_slice(&origem[si..si + 4]);
            }
        }
    }
    out
}

fn codificar_png(rgba: &[u8], larg: u32, alt: u32) -> Result<Vec<u8>, String> {
    let mut bytes: Vec<u8> = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut bytes, larg, alt);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header().map_err(|e| e.to_string())?;
        writer.write_image_data(rgba).map_err(|e| e.to_string())?;
    }
    Ok(bytes)
}
