//! Ícone da bandeja do sistema (paridade com o original).
//!
//! O app original vivia na bandeja: menu com abrir/montar/desmontar/sair,
//! clique para reabrir a janela e dica na primeira vez que era minimizado.
//! Aqui usamos `tray-icon` + `muda`, com o ícone embutido no executável.

use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

use crate::UserEvent;

/// GUID fixo do ícone: o Windows lembra a preferência do usuário
/// (visível na barra vs. estourado no ^) por esta identidade entre execuções.
const GUID_ELIDISK: u128 = 0xE11D_15C0_2026_0001_0000_0000_0000_E11D;

/// Ícone procedural de reserva (32×32): quadrado ciano sobre fundo escuro.
/// Usado se o PNG embutido não decodificar — nunca deixar a bandeja sem imagem.
fn icone_fallback() -> Option<Icon> {
    let tam = 32u32;
    let mut rgba = vec![0u8; (tam * tam * 4) as usize];
    let px = |x: u32, y: u32| ((y * tam + x) * 4) as usize;
    for y in 2..30 {
        for x in 2..30 {
            let borda = x < 5 || x >= 27 || y < 5 || y >= 27;
            let cor: [u8; 4] = if borda {
                [34, 225, 255, 255] // ciano do tema
            } else if (x as i32 - 16).abs() + (y as i32 - 16).abs() < 7 {
                [61, 255, 154, 255] // losango central verde
            } else {
                [7, 25, 40, 255] // fundo escuro
            };
            let i = px(x, y);
            rgba[i..i + 4].copy_from_slice(&cor);
        }
    }
    Icon::from_rgba(rgba, tam, tam).ok()
}

/// Mantém o ícone vivo enquanto o app estiver aberto.
pub struct Bandeja {
    tray: TrayIcon,
    assinatura: String,
}

impl Bandeja {
    /// Cria o ícone e o menu inicial. Deve ser chamado com o event loop ativo.
    pub fn criar() -> Option<Self> {
        let menu = menu_para("", false, false);
        let mut builder = TrayIconBuilder::new()
            .with_id("elidisk")
            .with_guid(GUID_ELIDISK)
            .with_menu(Box::new(menu))
            .with_tooltip("EliDisk")
            .with_menu_on_left_click(false);
        // Ícone SEMPRE presente: sem imagem o Windows esconde o ícone da bandeja.
        let icone = carregar_icone().or_else(icone_fallback);
        if let Some(icone) = icone {
            builder = builder.with_icon(icone);
        }
        match builder.build() {
            Ok(tray) => Some(Self { tray, assinatura: String::new() }),
            Err(e) => {
                eprintln!("EliDisk: não foi possível criar o ícone da bandeja: {e}");
                None
            }
        }
    }

    /// Atualiza tooltip e menu quando o estado de montagem muda.
    pub fn atualizar(&mut self, montado: bool, letra: &str, conectado: bool) {
        let assinatura = format!("{montado}|{letra}|{conectado}");
        if assinatura == self.assinatura {
            return;
        }
        self.assinatura = assinatura;
        self.tray
            .set_menu(Some(Box::new(menu_para(letra, montado, conectado))));
        let dica = if montado && !letra.is_empty() {
            format!("EliDisk — unidade {letra}: montada")
        } else {
            "EliDisk".to_string()
        };
        let _ = self.tray.set_tooltip(Some(&dica));
    }
}

fn menu_para(letra: &str, montado: bool, conectado: bool) -> Menu {
    let menu = Menu::new();
    let _ = menu.append(&MenuItem::with_id("abrir", "Abrir EliDisk", true, None));
    if montado {
        let texto = if letra.is_empty() {
            "Abrir unidade".to_string()
        } else {
            format!("Abrir unidade {letra}:")
        };
        let _ = menu.append(&MenuItem::with_id("unidade", texto, true, None));
        let _ = menu.append(&MenuItem::with_id("desmontar", "Desmontar", true, None));
    } else {
        let _ = menu.append(&MenuItem::with_id(
            "montar",
            "Montar unidade",
            conectado,
            None,
        ));
    }
    let _ = menu.append(&PredefinedMenuItem::separator());
    let _ = menu.append(&MenuItem::with_id("sair", "Sair", true, None));
    menu
}

/// Liga os eventos de menu/clique ao event loop do winit.
pub fn instalar_ganchos(proxy: winit::event_loop::EventLoopProxy<UserEvent>) {
    let proxy_menu = proxy.clone();
    MenuEvent::set_event_handler(Some(move |evento: MenuEvent| {
        let _ = proxy_menu.send_event(UserEvent::Bandeja(evento.id().0.clone()));
    }));
    tray_icon::TrayIconEvent::set_event_handler(Some(move |evento| {
        if let tray_icon::TrayIconEvent::Click {
            button: tray_icon::MouseButton::Left,
            button_state: tray_icon::MouseButtonState::Up,
            ..
        } = evento
        {
            let _ = proxy.send_event(UserEvent::BandejaClique);
        }
    }));
}

/// Ícone RGBA reduzido para 32×32 (bom para a bandeja).
pub fn rgba_icone() -> Option<(Vec<u8>, u32, u32)> {
    let bytes = include_bytes!("ui/icon.png");
    let decoder = png::Decoder::new(&bytes[..]);
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0u8; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).ok()?;
    let (w, h) = (info.width, info.height);
    if w == 0 || h == 0 {
        return None;
    }
    let rgba = match info.color_type {
        png::ColorType::Rgba => buf[..info.buffer_size()].to_vec(),
        png::ColorType::Rgb => {
            let mut out = Vec::with_capacity((w * h * 4) as usize);
            for px in buf[..info.buffer_size()].chunks_exact(3) {
                out.extend_from_slice(&[px[0], px[1], px[2], 255]);
            }
            out
        }
        _ => return None,
    };
    let alvo = 32u32;
    if w != alvo || h != alvo {
        let mut pequeno = vec![0u8; (alvo * alvo * 4) as usize];
        for y in 0..alvo {
            for x in 0..alvo {
                let sx = x * w / alvo;
                let sy = y * h / alvo;
                let si = ((sy * w + sx) * 4) as usize;
                let di = ((y * alvo + x) * 4) as usize;
                pequeno[di..di + 4].copy_from_slice(&rgba[si..si + 4]);
            }
        }
        Some((pequeno, alvo, alvo))
    } else {
        Some((rgba, w, h))
    }
}

pub fn carregar_icone() -> Option<Icon> {
    let (rgba, w, h) = rgba_icone()?;
    Icon::from_rgba(rgba, w, h).ok()
}

// Nota: nada de diálogos nativos do Windows aqui. Avisos e confirmações da
// bandeja passam pelas janelas do design system dentro do próprio app
// (ver __mostrarAvisoBandeja/__confirmarSaida em src/ui/app.js).
