//! Interface do EliDisk embutida no executável.
//!
//! O HTML/CSS/JS fica em `src/ui/`; na hora de abrir, o CSS e o JS entram
//! inline, o ícone vira data URL e a ponte `window.api` é injetada antes do
//! `app.js`.

use base64::Engine as _;

const INDEX_HTML: &str = include_str!("index.html");
const DESIGN_SYSTEM_CSS: &str = include_str!("design-system.css");
const STYLE_CSS: &str = include_str!("style.css");
const APP_JS: &str = include_str!("app.js");
const MEDIA_PLAYER_JS: &str = include_str!("media-player.js");
const INJECT_JS: &str = include_str!("inject.js");
const LOGO_SVG: &str = include_str!("logo.svg");
const ICONE_PNG: &[u8] = include_bytes!("icon.png");

pub fn montar_html() -> String {
    let icone = base64::engine::general_purpose::STANDARD.encode(ICONE_PNG);
    let icone_url = format!("data:image/png;base64,{icone}");
    let logo = base64::engine::general_purpose::STANDARD.encode(LOGO_SVG.as_bytes());
    let logo_url = format!("data:image/svg+xml;base64,{logo}");

    let mut html = INDEX_HTML.to_string();
    html = html.replace(
        "<link rel=\"stylesheet\" href=\"style.css\">",
        &format!("<style>\n{DESIGN_SYSTEM_CSS}\n{STYLE_CSS}\n</style>"),
    );
    html = html.replace(
        "<script type=\"module\" src=\"app.js\"></script>\n<script src=\"media-player.js\"></script>",
        &format!("<script>\n{INJECT_JS}\n</script>\n<script>\n{APP_JS}\n</script>\n<script>\n{MEDIA_PLAYER_JS}\n</script>"),
    );
    html = html.replace("src=\"icon.png\"", &format!("src=\"{icone_url}\""));
    html = html.replace("src=\"logo.svg\"", &format!("src=\"{logo_url}\""));
    html
}
