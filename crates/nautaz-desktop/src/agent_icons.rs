//! Spec 042: the client marks next to their names (sources in `assets/agents/NOTICE.md`).
//! Textures are decoded once per egui context and theme; the terminal mark is drawn.

use crate::agent_identity::AgentKind;
use eframe::egui::{
    self, Color32, FontId, Rect, Response, Sense, Stroke, TextureHandle, TextureOptions, Ui, pos2,
    vec2,
};

const CLAUDE: &[u8] = include_bytes!("../assets/agents/claude.png");
const OPENAI_LIGHT: &[u8] = include_bytes!("../assets/agents/openai-light.png");
const OPENAI_DARK: &[u8] = include_bytes!("../assets/agents/openai-dark.png");
const CURSOR_LIGHT: &[u8] = include_bytes!("../assets/agents/cursor-light.png");
const CURSOR_DARK: &[u8] = include_bytes!("../assets/agents/cursor-dark.png");
const MCP_LIGHT: &[u8] = include_bytes!("../assets/agents/mcp-light.png");
const MCP_DARK: &[u8] = include_bytes!("../assets/agents/mcp-dark.png");

/// The PNG of a mark for a theme (`dark` = dark UI, so the light variant).
fn png(kind: AgentKind, dark: bool) -> Option<&'static [u8]> {
    Some(match (kind, dark) {
        (AgentKind::Claude, _) => CLAUDE,
        (AgentKind::Codex, false) => OPENAI_LIGHT,
        (AgentKind::Codex, true) => OPENAI_DARK,
        (AgentKind::Cursor, false) => CURSOR_LIGHT,
        (AgentKind::Cursor, true) => CURSOR_DARK,
        (AgentKind::Mcp, false) => MCP_LIGHT,
        (AgentKind::Mcp, true) => MCP_DARK,
        (AgentKind::Nautaz, _) => crate::ICON_128,
        (AgentKind::Terminal, _) => return None,
    })
}

fn texture(ctx: &egui::Context, kind: AgentKind, dark: bool) -> Option<TextureHandle> {
    let bytes = png(kind, dark)?;
    let id = egui::Id::new(("nautaz-agent-icon", kind.id(), dark));
    if let Some(handle) = ctx.data(|data| data.get_temp::<TextureHandle>(id)) {
        return Some(handle);
    }
    let theme = if dark { "dark" } else { "light" };
    let handle = ctx.load_texture(
        format!("agent-{}-{theme}", kind.id()),
        crate::decode_png(bytes),
        TextureOptions::LINEAR,
    );
    ctx.data_mut(|data| data.insert_temp(id, handle.clone()));
    Some(handle)
}

/// Paint the mark of `kind` inside `rect` (square). `ink` colours the drawn terminal.
pub(crate) fn paint(ui: &Ui, rect: Rect, kind: AgentKind, ink: Color32) {
    let painter = ui.painter();
    match texture(ui.ctx(), kind, ui.visuals().dark_mode) {
        Some(handle) => {
            painter.image(
                handle.id(),
                rect,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        }
        None => {
            // A terminal window: frame, prompt chevron and cursor.
            let r = rect.shrink(rect.width() * 0.06);
            let stroke = Stroke::new((rect.width() / 11.0).max(1.2), ink);
            painter.rect_stroke(
                r,
                egui::CornerRadius::same(2),
                stroke,
                egui::StrokeKind::Inside,
            );
            let (w, h) = (r.width(), r.height());
            let at = |x: f32, y: f32| pos2(r.left() + w * x, r.top() + h * y);
            painter.add(egui::Shape::line(
                vec![at(0.22, 0.32), at(0.42, 0.5), at(0.22, 0.68)],
                stroke,
            ));
            painter.line_segment([at(0.5, 0.7), at(0.78, 0.7)], stroke);
        }
    }
}

/// The mark followed by `text`, as one widget whose accessible name is `text` (the mark is
/// decoration: the name always goes with it). `hover` = tooltip.
pub(crate) fn icon_label(
    ui: &mut Ui,
    kind: AgentKind,
    text: &str,
    font: FontId,
    color: Color32,
    hover: Option<&str>,
) -> Response {
    let size = font.size + 2.0;
    let galley = ui.painter().layout_no_wrap(text.to_owned(), font, color);
    let gap = 6.0;
    let desired = vec2(size + gap + galley.size().x, size.max(galley.size().y));
    let (rect, response) = ui.allocate_exact_size(desired, Sense::hover());
    let icon = Rect::from_min_size(
        pos2(rect.left(), rect.center().y - size / 2.0),
        vec2(size, size),
    );
    paint(ui, icon, kind, color);
    ui.painter().galley(
        pos2(icon.right() + gap, rect.center().y - galley.size().y / 2.0),
        galley,
        color,
    );
    let name = text.to_owned();
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, &name));
    match hover {
        Some(hover) => response.on_hover_text(hover),
        None => response,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn s042_every_bundled_mark_decodes_as_rgba() {
        for kind in [
            AgentKind::Claude,
            AgentKind::Codex,
            AgentKind::Cursor,
            AgentKind::Mcp,
            AgentKind::Nautaz,
        ] {
            for dark in [false, true] {
                let image = crate::decode_png(png(kind, dark).unwrap());
                assert!(
                    image.size[0] >= 64 && image.size[0] == image.size[1],
                    "{kind:?}"
                );
            }
        }
        assert!(png(AgentKind::Terminal, false).is_none());
        assert_ne!(png(AgentKind::Codex, false), png(AgentKind::Codex, true));
    }
}
