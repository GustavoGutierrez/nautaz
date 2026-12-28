//! Spec 012 shell: global header, preferences menu, collapsible space list, workspace
//! toolbar and status bar. Brand tokens only; every state carries text or an icon.
//!
//! Everything here is presentation: selecting, filtering, collapsing or switching the
//! distribution never touches a browser. Focus/overview go through the existing `layout`
//! command (same path as the agent, `source:"user"`).

use crate::i18n::{self, Key, Locale, tr, tr_n};
use crate::observe;
use crate::workspace::DistributionPref;
use crate::{FAMILY_BOLD, FAMILY_REGULAR, FAMILY_SEMIBOLD, Viewer, family, fill};
use eframe::egui::{
    self, Align, Color32, FontFamily, FontId, Frame, Galley, Layout, Margin, Rect, Response,
    RichText, Sense, Stroke, Ui, pos2, vec2,
};
use nautaz_protocol::Phase;
use nautaz_theme::{self as theme, density};
use std::sync::Arc;

/// Per-frame data of one space, copied out of the engine so no lock is held while drawing.
pub(crate) struct SpaceView {
    /// Spec 056 (M04): name of the engine.
    pub engine: &'static str,
    /// `false`: `frame` is the last capture and the person cannot act on the page.
    pub live: bool,
    /// Several engines are in use, so the panel names its own.
    pub name_engine: bool,
    pub id: String,
    pub title: String,
    pub url: String,
    pub host: Option<String>,
    pub phase: Phase,
    pub state: Key,
    pub error: Option<String>,
    pub viewport: (u32, u32),
    pub memory_label: String,
    pub memory_tooltip: String,
    pub recording: bool,
    pub agent: Option<String>,
    pub kind: observe::ViewportKind,
    pub has_frame: bool,
    pub cursor: Option<(i32, i32)>,
    /// Real favicon texture, uploaded once per favicon change; `None` = placeholder.
    pub favicon: Option<(egui::TextureId, Option<f32>)>,
    /// Connection security of the URL (real SSL facts; unknown = URL only).
    pub security: nautaz_protocol::UrlSecurity,
    /// Spec 015: Canopy layers drawing something (`Engine::canopy_active`).
    pub canopy: Vec<nautaz_protocol::CanopyTool>,
    /// Spec 018: cookie imports of the space (`status.cookieSessions`, never values).
    pub cookie_sessions: Vec<nautaz_protocol::CookieSession>,
    /// Spec 026: `status.routes` (badge «Red simulada» while rules are active).
    pub routes: nautaz_protocol::RouteStatus,
    /// Spec 042-B: QA profile the space runs on, who changed it last, manual control on.
    pub profile: Option<String>,
    pub actor: Option<crate::supervision_model::ActorChip>,
    pub manual: bool,
    /// Spec 052 (C13): the latest sign-in with a stored credential (`status.credentialSession`).
    pub credential_session: Option<nautaz_protocol::CredentialSession>,
    /// Spec 052 (C10): `policy credentials:"allow"` on this space.
    pub credentials_allowed: bool,
    /// Spec 053 (N01): the space's name (`space.create {name}`).
    pub name: Option<String>,
}

/// Control channel the window really has (spec §6.1 "estado de conexión").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Control {
    Socket,
    Stdin,
    None,
}

impl Control {
    fn keys(self) -> (Key, Key) {
        match self {
            Control::Socket => (Key::ControlSocket, Key::ControlSocketTooltip),
            Control::Stdin => (Key::ControlStdin, Key::ControlStdinTooltip),
            Control::None => (Key::ControlNone, Key::ControlNoneTooltip),
        }
    }
}

/// Local scale mode of the panels (spec §8): fit or 1:1 with local scrolling.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Zoom {
    #[default]
    Fit,
    Actual,
}

/// What the shell asks the viewer to do after drawing.
#[derive(Debug, Default)]
pub(crate) struct ShellActions {
    pub select: Option<String>,
    pub focus: Option<String>,
    pub restore: bool,
    /// Open the inspector's console on this space (spec §10).
    pub console: Option<String>,
    /// Show (`true`) or hide the inspector.
    pub inspector: Option<bool>,
    /// Spec 015: Canopy menu action on a space.
    pub canopy: Option<(String, crate::canopy_ui::CanopyAction)>,
    /// Spec 018: a "Sesión" section action (a `cookies` command).
    pub session: Option<crate::session_ui::SessionAction>,
    /// Spec 042-B: manual control on/off or close, from the space menu.
    pub supervision: Option<(String, crate::supervision_ui::MenuAction)>,
}

// ---------------------------------------------------------------------------------------
// Widgets

/// Single-line galley cut with "…" at `max_width` (titles and URLs are untrusted text).
pub(crate) fn elided(ui: &Ui, text: &str, font: FontId, color: Color32, width: f32) -> Arc<Galley> {
    let mut job = egui::text::LayoutJob::single_section(
        text.to_owned(),
        egui::TextFormat::simple(font, color),
    );
    job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(8.0));
    ui.painter().layout_job(job)
}

/// 2 px focus outline with 2 px offset (spec §14).
pub(crate) fn focus_ring(ui: &Ui, response: &Response, color: Color32) {
    if response.has_focus() {
        ui.painter().rect_stroke(
            response.rect.expand(2.0),
            egui::CornerRadius::same(theme::RADIUS_CONTROL + 2),
            Stroke::new(2.0_f32, color),
            egui::StrokeKind::Outside,
        );
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Icon {
    Grid,
    Focus,
    Restore,
    Gear,
    Eye,
    CollapseLeft,
    ExpandRight,
    Dots,
    /// Neutral placeholder for a page without (or before) its favicon.
    Globe,
    /// Console prompt (`>_`): opens the inspector on this space.
    Console,
    /// Window with a docked bottom pane: shows or hides the inspector.
    Inspector,
    Close,
    ChevronUp,
    ChevronDown,
    /// Spec 014: circular arrow («Actualizar»).
    Refresh,
    /// Spec 014: theme choices and monitors of the preferences panel.
    Sun,
    Moon,
    Monitor,
    Check,
    /// Mouse pointer («Donde está el cursor»).
    Pointer,
    /// Settings modal navigation: Appearance, Window, Sessions, Recordings, Data,
    /// Shortcuts, About, and the search field.
    Palette,
    Window,
    Key,
    Camera,
    Folder,
    Keyboard,
    Info,
    Search,
    /// Spec 043-A: phone + monitor («Grupo responsive»), chain links (a sync on) and
    /// broken links (a sync off).
    Devices,
    Linked,
    Unlinked,
    /// Spec 044-A «Informes»: a report page, a lock (read-only brand), an eyedropper
    /// (take a color from a space) and a warning triangle (an adjusted color).
    Report,
    Lock,
    Eyedropper,
    Warning,
    /// Spec 057: a house («Inicio»).
    Home,
}

/// Line icons in a 16 × 16 box centered at `center`.
pub(crate) fn paint_icon(painter: &egui::Painter, center: egui::Pos2, icon: Icon, ink: Color32) {
    let stroke = Stroke::new(1.5_f32, ink);
    match icon {
        Icon::Grid => {
            for (dx, dy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                let c = center + vec2(dx * 3.75, dy * 3.75);
                painter.rect_stroke(
                    Rect::from_center_size(c, vec2(5.5, 5.5)),
                    1.0,
                    stroke,
                    egui::StrokeKind::Middle,
                );
            }
        }
        Icon::Focus | Icon::Restore => {
            crate::layout_ui::paint_toggle_icon(painter, center, icon == Icon::Restore, ink)
        }
        Icon::Gear => {
            painter.circle_stroke(center, 3.0, stroke);
            for i in 0..8 {
                let a = i as f32 / 8.0 * std::f32::consts::TAU;
                let d = vec2(a.cos(), a.sin());
                painter.line_segment(
                    [center + d * 5.0, center + d * 7.5],
                    Stroke::new(2.0_f32, ink),
                );
            }
            painter.circle_stroke(center, 5.5, stroke);
        }
        Icon::Eye => {
            let points: Vec<egui::Pos2> = (0..=24)
                .map(|i| {
                    let t = i as f32 / 24.0 * std::f32::consts::TAU;
                    center + vec2(7.0 * t.cos(), 4.0 * t.sin())
                })
                .collect();
            painter.add(egui::Shape::closed_line(points, stroke));
            painter.circle_filled(center, 2.0, ink);
        }
        Icon::CollapseLeft | Icon::ExpandRight => {
            let s = if icon == Icon::CollapseLeft {
                1.0
            } else {
                -1.0
            };
            for off in [-2.5_f32, 2.5] {
                let tip = center + vec2(-s * 2.5 + off, 0.0);
                painter.line_segment([tip, tip + vec2(s * 3.5, -4.0)], stroke);
                painter.line_segment([tip, tip + vec2(s * 3.5, 4.0)], stroke);
            }
        }
        Icon::Globe => {
            painter.circle_stroke(center, 6.5, stroke);
            painter.line_segment([center - vec2(6.5, 0.0), center + vec2(6.5, 0.0)], stroke);
            let meridian: Vec<egui::Pos2> = (0..=16)
                .map(|i| {
                    let t = i as f32 / 16.0 * std::f32::consts::TAU;
                    center + vec2(3.0 * t.cos(), 6.5 * t.sin())
                })
                .collect();
            painter.add(egui::Shape::closed_line(meridian, stroke));
        }
        Icon::Console => {
            let r = Rect::from_center_size(center, vec2(14.0, 12.0));
            painter.rect_stroke(r, 1.5, stroke, egui::StrokeKind::Middle);
            let a = r.left_center() + vec2(3.0, -2.5);
            painter.line_segment([a, a + vec2(2.5, 2.5)], stroke);
            painter.line_segment([a + vec2(2.5, 2.5), a + vec2(0.0, 5.0)], stroke);
            painter.line_segment(
                [r.center() + vec2(0.5, 2.5), r.center() + vec2(4.5, 2.5)],
                stroke,
            );
        }
        Icon::Inspector => crate::inspector::paint_inspector_icon(painter, center, ink),
        Icon::Close => {
            painter.line_segment([center + vec2(-4.5, -4.5), center + vec2(4.5, 4.5)], stroke);
            painter.line_segment([center + vec2(-4.5, 4.5), center + vec2(4.5, -4.5)], stroke);
        }
        Icon::ChevronUp | Icon::ChevronDown => {
            let s = if icon == Icon::ChevronUp { -1.0 } else { 1.0 };
            let tip = center + vec2(0.0, s * 2.5);
            painter.line_segment([tip, tip + vec2(-4.5, -s * 4.5)], stroke);
            painter.line_segment([tip, tip + vec2(4.5, -s * 4.5)], stroke);
        }
        Icon::Refresh => {
            let points: Vec<egui::Pos2> = (0..=20)
                .map(|i| {
                    let t = 0.35 + i as f32 / 20.0 * 1.6 * std::f32::consts::PI;
                    center + vec2(5.5 * t.cos(), 5.5 * t.sin())
                })
                .collect();
            let end = *points.last().unwrap();
            painter.add(egui::Shape::line(points, stroke));
            painter.line_segment([end, end + vec2(3.5, -0.5)], stroke);
            painter.line_segment([end, end + vec2(0.5, 3.5)], stroke);
        }
        Icon::Sun => {
            painter.circle_stroke(center, 3.5, stroke);
            for i in 0..8 {
                let a = i as f32 / 8.0 * std::f32::consts::TAU;
                let d = vec2(a.cos(), a.sin());
                painter.line_segment([center + d * 5.5, center + d * 7.5], stroke);
            }
        }
        Icon::Moon => {
            // Crescent: the outer circle minus an offset inner circle.
            let (outer, inner) = (6.5_f32, 5.0_f32);
            let offset = vec2(3.2, -2.2);
            let d = offset.length();
            let u = offset / d;
            let base = u.y.atan2(u.x);
            let x = (d * d + outer * outer - inner * inner) / (2.0 * d);
            let h = (outer * outer - x * x).max(0.0).sqrt();
            let beta = h.atan2(x);
            let gamma = h.atan2(x - d);
            let tau = std::f32::consts::TAU;
            // Two open arcs: a closed path would miter-join the sharp cusps into spikes.
            let outer_arc: Vec<egui::Pos2> = (0..=28)
                .map(|i| {
                    let t = base + beta + (tau - 2.0 * beta) * i as f32 / 28.0;
                    center + vec2(outer * t.cos(), outer * t.sin())
                })
                .collect();
            let inner_center = center + offset;
            let inner_arc: Vec<egui::Pos2> = (0..=20)
                .map(|i| {
                    let t = base + (tau - gamma) - (tau - 2.0 * gamma) * i as f32 / 20.0;
                    inner_center + vec2(inner * t.cos(), inner * t.sin())
                })
                .collect();
            painter.add(egui::Shape::line(outer_arc, stroke));
            painter.add(egui::Shape::line(inner_arc, stroke));
        }
        Icon::Monitor => {
            let screen = Rect::from_center_size(center - vec2(0.0, 1.5), vec2(14.0, 9.5));
            painter.rect_stroke(screen, 1.5, stroke, egui::StrokeKind::Middle);
            painter.line_segment([center + vec2(0.0, 3.5), center + vec2(0.0, 6.0)], stroke);
            painter.line_segment([center + vec2(-3.5, 6.5), center + vec2(3.5, 6.5)], stroke);
        }
        Icon::Check => {
            painter.line_segment(
                [center + vec2(-5.0, 0.5), center + vec2(-1.5, 4.0)],
                Stroke::new(2.0_f32, ink),
            );
            painter.line_segment(
                [center + vec2(-1.5, 4.0), center + vec2(5.5, -4.0)],
                Stroke::new(2.0_f32, ink),
            );
        }
        Icon::Pointer => {
            let tip = center + vec2(-4.0, -6.5);
            let shape = vec![
                tip,
                tip + vec2(0.0, 11.5),
                tip + vec2(3.0, 8.5),
                tip + vec2(5.0, 13.0),
                tip + vec2(7.0, 12.0),
                tip + vec2(5.0, 7.5),
                tip + vec2(9.0, 7.5),
            ];
            painter.add(egui::Shape::closed_line(shape, stroke));
        }
        Icon::Palette => {
            // Painter's palette: a rounded blob with a thumb notch and three paint dots.
            let points: Vec<egui::Pos2> = (0..=28)
                .map(|i| {
                    let t = 0.55 + i as f32 / 28.0 * (std::f32::consts::TAU - 1.1);
                    center + vec2(7.0 * t.cos(), 6.0 * t.sin())
                })
                .collect();
            let (first, last) = (points[0], *points.last().unwrap());
            painter.add(egui::Shape::line(points, stroke));
            let notch = center + vec2(3.0, 0.0);
            painter.line_segment([first, notch], stroke);
            painter.line_segment([notch, last], stroke);
            for (dx, dy) in [(-3.5, -2.0), (0.0, -3.5), (-3.5, 2.0)] {
                painter.circle_filled(center + vec2(dx, dy), 1.2, ink);
            }
        }
        Icon::Window => {
            let r = Rect::from_center_size(center, vec2(14.0, 12.0));
            painter.rect_stroke(r, 1.5, stroke, egui::StrokeKind::Middle);
            painter.line_segment(
                [
                    r.left_top() + vec2(0.0, 3.5),
                    r.right_top() + vec2(0.0, 3.5),
                ],
                stroke,
            );
        }
        Icon::Key => {
            let ring = center + vec2(-3.0, 0.0);
            painter.circle_stroke(ring, 3.5, stroke);
            let shaft = ring + vec2(3.5, 0.0);
            painter.line_segment([shaft, center + vec2(7.0, 0.0)], stroke);
            painter.line_segment([center + vec2(4.0, 0.0), center + vec2(4.0, 3.0)], stroke);
            painter.line_segment([center + vec2(6.5, 0.0), center + vec2(6.5, 2.5)], stroke);
        }
        Icon::Camera => {
            let body = Rect::from_center_size(center + vec2(0.0, 1.0), vec2(14.0, 10.0));
            painter.rect_stroke(body, 2.0, stroke, egui::StrokeKind::Middle);
            painter.line_segment(
                [
                    body.left_top() + vec2(4.0, 0.0),
                    body.left_top() + vec2(5.5, -2.5),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    body.left_top() + vec2(5.5, -2.5),
                    body.left_top() + vec2(8.5, -2.5),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    body.left_top() + vec2(8.5, -2.5),
                    body.left_top() + vec2(10.0, 0.0),
                ],
                stroke,
            );
            painter.circle_stroke(body.center(), 2.75, stroke);
        }
        Icon::Folder => {
            let l = center.x - 7.0;
            let r = center.x + 7.0;
            let t = center.y - 5.0;
            let b = center.y + 5.5;
            let shape = vec![
                egui::pos2(l, b),
                egui::pos2(l, t),
                egui::pos2(l + 4.5, t),
                egui::pos2(l + 6.0, t + 2.0),
                egui::pos2(r, t + 2.0),
                egui::pos2(r, b),
            ];
            painter.add(egui::Shape::closed_line(shape, stroke));
        }
        Icon::Keyboard => {
            let r = Rect::from_center_size(center, vec2(15.0, 10.0));
            painter.rect_stroke(r, 1.5, stroke, egui::StrokeKind::Middle);
            for row in 0..2 {
                for col in 0..4 {
                    let p = r.left_top() + vec2(3.0 + col as f32 * 3.0, 3.0 + row as f32 * 2.5);
                    painter.circle_filled(p, 0.8, ink);
                }
            }
            painter.line_segment(
                [
                    r.left_bottom() + vec2(4.5, -2.5),
                    r.right_bottom() + vec2(-4.5, -2.5),
                ],
                stroke,
            );
        }
        Icon::Info => {
            painter.circle_stroke(center, 6.5, stroke);
            painter.circle_filled(center + vec2(0.0, -3.0), 1.1, ink);
            painter.line_segment([center + vec2(0.0, -0.5), center + vec2(0.0, 3.5)], stroke);
        }
        Icon::Search => {
            let lens = center + vec2(-1.5, -1.5);
            painter.circle_stroke(lens, 4.5, stroke);
            painter.line_segment([lens + vec2(3.3, 3.3), center + vec2(6.0, 6.0)], stroke);
        }
        Icon::Dots => {
            for dx in [-5.0, 0.0, 5.0] {
                painter.circle_filled(center + vec2(dx, 0.0), 1.6, ink);
            }
        }
        Icon::Devices => {
            // Monitor (left, with its stand) and a phone beside it.
            let screen = Rect::from_min_max(center + vec2(-7.5, -6.0), center + vec2(1.0, 2.5));
            painter.rect_stroke(screen, 1.0, stroke, egui::StrokeKind::Middle);
            painter.line_segment([center + vec2(-5.5, 5.5), center + vec2(-1.0, 5.5)], stroke);
            let phone = Rect::from_min_max(center + vec2(2.5, -2.5), center + vec2(7.5, 6.5));
            painter.rect_stroke(phone, 1.5, stroke, egui::StrokeKind::Middle);
        }
        Icon::Linked | Icon::Unlinked => {
            let gap = if icon == Icon::Linked { 0.0 } else { 2.0 };
            for side in [-1.0_f32, 1.0] {
                let link =
                    Rect::from_center_size(center + vec2(side * (3.0 + gap), 0.0), vec2(8.0, 5.0));
                painter.rect_stroke(link, 2.5, stroke, egui::StrokeKind::Middle);
            }
            if icon == Icon::Unlinked {
                painter.line_segment([center + vec2(-1.5, -6.5), center + vec2(1.5, 6.5)], stroke);
            }
        }
        Icon::Report => {
            let page = Rect::from_center_size(center, vec2(11.0, 14.0));
            painter.rect_stroke(page, 1.5, stroke, egui::StrokeKind::Middle);
            for (dy, width) in [(-3.0, 5.0), (0.0, 5.0), (3.0, 3.0)] {
                let y = center.y + dy;
                painter.line_segment(
                    [
                        pos2(page.left() + 3.0, y),
                        pos2(page.left() + 3.0 + width, y),
                    ],
                    stroke,
                );
            }
        }
        Icon::Lock => {
            let body = Rect::from_min_max(center + vec2(-5.0, -1.0), center + vec2(5.0, 6.5));
            painter.rect_stroke(body, 1.5, stroke, egui::StrokeKind::Middle);
            let shackle = vec![
                center + vec2(-3.0, -1.0),
                center + vec2(-3.0, -4.0),
                center + vec2(-1.5, -6.0),
                center + vec2(1.5, -6.0),
                center + vec2(3.0, -4.0),
                center + vec2(3.0, -1.0),
            ];
            painter.add(egui::Shape::line(shackle, stroke));
        }
        Icon::Eyedropper => {
            // Bulb at the top right, glass tube down to the tip at the bottom left.
            painter.circle_filled(center + vec2(4.5, -4.5), 2.6, ink);
            painter.line_segment([center + vec2(2.0, -6.0), center + vec2(6.0, -2.0)], stroke);
            let tube = vec![
                center + vec2(3.0, -1.0),
                center + vec2(-4.0, 6.0),
                center + vec2(-6.0, 6.0),
                center + vec2(-6.0, 4.0),
                center + vec2(1.0, -3.0),
            ];
            painter.add(egui::Shape::line(tube, stroke));
        }
        Icon::Home => {
            let walls = vec![
                center + vec2(-4.5, -0.5),
                center + vec2(-4.5, 6.0),
                center + vec2(4.5, 6.0),
                center + vec2(4.5, -0.5),
            ];
            painter.add(egui::Shape::line(walls, stroke));
            let roof = vec![
                center + vec2(-7.0, 1.0),
                center + vec2(0.0, -6.0),
                center + vec2(7.0, 1.0),
            ];
            painter.add(egui::Shape::line(roof, stroke));
            painter.line_segment([center + vec2(0.0, 2.0), center + vec2(0.0, 6.0)], stroke);
        }
        Icon::Warning => {
            let shape = vec![
                center + vec2(0.0, -6.5),
                center + vec2(7.0, 6.0),
                center + vec2(-7.0, 6.0),
            ];
            painter.add(egui::Shape::closed_line(shape, stroke));
            painter.line_segment([center + vec2(0.0, -2.0), center + vec2(0.0, 2.0)], stroke);
            painter.circle_filled(center + vec2(0.0, 4.0), 0.9, ink);
        }
    }
}

/// Favicon of a space on its rounded chip, or the neutral globe while there is none (never
/// a fake logo). The chip switches to the inverse surface when the icon would vanish.
pub(crate) fn paint_favicon(
    painter: &egui::Painter,
    rect: Rect,
    favicon: Option<(egui::TextureId, Option<f32>)>,
    palette: &theme::Theme,
) {
    let chip = rect.expand(3.0);
    let luminance = favicon.and_then(|(_, l)| l);
    let fill_color =
        crate::favicon_ui::chip_fill(luminance, palette.surface_muted, palette.inverse_surface);
    painter.rect_filled(chip, egui::CornerRadius::same(4), fill(fill_color));
    match favicon {
        Some((texture, _)) => {
            painter.image(
                texture,
                rect,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        }
        None => paint_icon(
            painter,
            rect.center(),
            Icon::Globe,
            fill(palette.text_muted),
        ),
    }
}

/// Icon-only button at `rect` (24–32 px target) with tooltip and accessible name.
#[allow(clippy::too_many_arguments)]
pub(crate) fn icon_button(
    ui: &mut Ui,
    rect: Rect,
    id: egui::Id,
    icon: Icon,
    tooltip: &str,
    ink: Color32,
    hover: Color32,
    focus: Color32,
) -> Response {
    let response = ui.interact(rect, id, Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, tooltip));
    if response.hovered() || response.is_pointer_button_down_on() {
        ui.painter()
            .rect_filled(rect, egui::CornerRadius::same(theme::RADIUS_CONTROL), hover);
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    paint_icon(ui.painter(), rect.center(), icon, ink);
    focus_ring(ui, &response, focus);
    response.on_hover_text(tooltip)
}

/// Toolbar button: optional icon + label. The selected view mode (`primary`) is filled
/// with the action color; a selected option is outlined, so one fill marks the mode.
#[allow(clippy::too_many_arguments)]
pub(crate) fn tool_button(
    ui: &mut Ui,
    icon: Option<Icon>,
    label: &str,
    selected: bool,
    enabled: bool,
    tooltip: &str,
    palette: &theme::Theme,
    primary: bool,
) -> Response {
    let filled = selected && primary;
    let ink = if filled {
        fill(palette.on_action)
    } else if selected {
        fill(palette.action)
    } else if enabled {
        fill(palette.text)
    } else {
        fill(palette.text_muted)
    };
    let galley = ui.painter().layout_no_wrap(
        label.to_owned(),
        FontId::new(13.0, family(FAMILY_SEMIBOLD)),
        ink,
    );
    let icon_w = if icon.is_some() { 22.0 } else { 0.0 };
    let size = vec2(10.0 + icon_w + galley.size().x + 10.0, 28.0);
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(size, sense);
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Button, enabled, selected, label)
    });
    let radius = egui::CornerRadius::same(theme::RADIUS_CONTROL);
    let painter = ui.painter();
    if filled {
        painter.rect_filled(rect, radius, fill(palette.action));
    } else if selected {
        painter.rect_filled(rect, radius, fill(palette.surface_muted));
        painter.rect_stroke(
            rect.shrink(0.5),
            radius,
            Stroke::new(1.0_f32, fill(palette.action)),
            egui::StrokeKind::Inside,
        );
    } else if enabled && response.hovered() {
        // Hover: fill only, so it never reads as the outlined selected option.
        painter.rect_filled(rect, radius, fill(palette.surface_muted));
    }
    let mut x = rect.left() + 10.0;
    if let Some(icon) = icon {
        paint_icon(painter, pos2(x + 8.0, rect.center().y), icon, ink);
        x += icon_w;
    }
    painter.galley(
        pos2(x, rect.center().y - galley.size().y / 2.0),
        galley,
        ink,
    );
    focus_ring(ui, &response, fill(palette.focus));
    if enabled && response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    response.on_hover_text(tooltip)
}

fn vertical_divider(ui: &mut Ui, color: Color32, height: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(9.0, height), Sense::hover());
    ui.painter().line_segment(
        [rect.center_top(), rect.center_bottom()],
        Stroke::new(1.0_f32, color),
    );
}

/// Color of a page state: action for live pages, danger for failures, muted otherwise.
pub(crate) fn state_color(phase: &Phase, palette: &theme::Theme) -> Color32 {
    fill(match phase {
        Phase::Loading | Phase::Loaded => palette.action,
        Phase::Failed | Phase::Crashed => palette.danger,
        Phase::Created | Phase::Closing | Phase::Closed => palette.text_muted,
    })
}

/// Phase used for the icon: a browser without URL is drawn as "created" (no page).
pub(crate) fn icon_phase(view: &SpaceView) -> Phase {
    if view.state == Key::PageNoPage {
        Phase::Created
    } else {
        view.phase.clone()
    }
}

// ---------------------------------------------------------------------------------------
// Header, preferences, status bar

impl Viewer {
    /// Global header (spec §6.1): brand, breadcrumb, observation mode, control channel and
    /// preferences. The window keeps the OS decorations, so no window buttons here.
    pub(crate) fn header(
        &mut self,
        ctx: &egui::Context,
        locale: Locale,
        crumb: &str,
        control: Control,
    ) {
        let bar = theme::SIGNATURE_BAR;
        egui::TopBottomPanel::top("identity")
            .exact_height(density::HEADER_HEIGHT)
            .show_separator_line(false)
            .frame(
                Frame::new()
                    .fill(fill(bar.background))
                    .inner_margin(Margin::symmetric(12, 0)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.add(egui::Image::new((self.logo.id(), vec2(24.0, 24.0))));
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new("Nautaz")
                            .size(18.0)
                            .family(family(FAMILY_BOLD))
                            .color(fill(bar.text)),
                    );
                    ui.add_space(8.0);
                    vertical_divider(ui, fill(bar.text_muted), 20.0);
                    self.home_button(ui, locale);
                    // The pages are next to the workspace, not in it.
                    if self.shown_page() == crate::library_ui::Page::Spaces {
                        ui.label(
                            RichText::new(tr(locale, Key::Workspaces))
                                .size(13.0)
                                .family(family(FAMILY_REGULAR))
                                .color(fill(bar.text_muted)),
                        );
                        ui.label(RichText::new("/").size(13.0).color(fill(bar.text_muted)));
                    }
                    ui.add(
                        egui::Label::new(
                            RichText::new(crumb)
                                .size(13.0)
                                .family(family(FAMILY_SEMIBOLD))
                                .color(fill(bar.text)),
                        )
                        .truncate(),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        self.settings_button(ui, locale);
                        ui.add_space(4.0);
                        vertical_divider(ui, fill(bar.text_muted), 20.0);
                        let (label, tooltip) = control.keys();
                        let text = tr(locale, label);
                        ui.label(
                            RichText::new(text)
                                .size(13.0)
                                .family(family(FAMILY_SEMIBOLD))
                                .color(fill(bar.text)),
                        )
                        .on_hover_text(tr(locale, tooltip));
                        let (dot, _) = ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
                        // Ring = channel present; a dash = none. Text carries the state.
                        if control == Control::None {
                            ui.painter().line_segment(
                                [
                                    dot.left_center() + vec2(2.0, 0.0),
                                    dot.right_center() - vec2(2.0, 0.0),
                                ],
                                Stroke::new(2.0_f32, fill(bar.text)),
                            );
                        } else {
                            ui.painter()
                                .circle_filled(dot.center(), 4.0, fill(bar.text));
                        }
                        ui.add_space(8.0);
                        observation_chip(ui, locale);
                    });
                });
            });
    }

    /// Global status bar (spec §11): control channel, real counts, memory freshness.
    pub(crate) fn status_bar(
        &self,
        ctx: &egui::Context,
        locale: Locale,
        palette: &theme::Theme,
        spaces: &[SpaceView],
        control: Control,
        memory_age_ms: Option<u64>,
    ) {
        egui::TopBottomPanel::bottom("status")
            .exact_height(density::STATUS_BAR_HEIGHT)
            .frame(
                Frame::new()
                    .fill(fill(palette.surface))
                    .stroke(Stroke::new(1.0_f32, fill(palette.border)))
                    .inner_margin(Margin::symmetric(12, 0)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    let small = |text: String| {
                        RichText::new(text)
                            .size(12.0)
                            .family(family(FAMILY_REGULAR))
                            .color(fill(palette.text_muted))
                    };
                    let (label, tooltip) = control.keys();
                    ui.label(small(tr(locale, label).to_owned()))
                        .on_hover_text(tr(locale, tooltip));
                    ui.label(small("·".into()));
                    ui.label(small(i18n::spaces(locale, spaces.len())));
                    let agents = observe::unique_agents(spaces.iter().map(|s| s.agent.as_deref()));
                    if agents > 0 {
                        ui.label(small("·".into()));
                        ui.label(small(i18n::agents(locale, agents)))
                            .on_hover_text(tr(locale, Key::AgentsTooltip));
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if let Some(age) = memory_age_ms {
                            ui.label(small(tr_n(locale, Key::MemoryUpdated, age / 1000)));
                        }
                    });
                });
            });
    }
}
/// "Solo observación" chip: the window never forwards input to pages (spec §12).
fn observation_chip(ui: &mut Ui, locale: Locale) {
    let bar = theme::SIGNATURE_BAR;
    let text = tr(locale, Key::ObserveOnly);
    let galley = ui.painter().layout_no_wrap(
        text.to_owned(),
        FontId::new(13.0, family(FAMILY_SEMIBOLD)),
        fill(bar.chip_text),
    );
    let (rect, response) =
        ui.allocate_exact_size(vec2(32.0 + galley.size().x + 10.0, 28.0), Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, text));
    ui.painter().rect_filled(
        rect,
        egui::CornerRadius::same(theme::RADIUS_CONTROL),
        fill(bar.chip_fill),
    );
    paint_icon(
        ui.painter(),
        rect.left_center() + vec2(16.0, 0.0),
        Icon::Eye,
        fill(bar.chip_text),
    );
    ui.painter().galley(
        rect.left_center() + vec2(30.0, -galley.size().y / 2.0),
        galley,
        fill(bar.chip_text),
    );
    response.on_hover_text(tr(locale, Key::ObserveOnlyTooltip));
}

// ---------------------------------------------------------------------------------------
// Space list and toolbar

impl Viewer {
    /// Collapsible list of spaces (spec §6.2). Returns local actions only.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn sidebar(
        &mut self,
        ctx: &egui::Context,
        locale: Locale,
        palette: &theme::Theme,
        spaces: &[SpaceView],
        visible: &[usize],
        maximized: Option<&str>,
        app_memory: (&str, &str),
    ) -> ShellActions {
        let mut actions = ShellActions::default();
        let collapsed = self.prefs.settings().workspace.sidebar_collapsed;
        let width = if collapsed {
            density::RAIL_WIDTH
        } else {
            self.view.sidebar_width
        };
        egui::SidePanel::left("spaces")
            .exact_width(width)
            .resizable(false)
            .show_separator_line(false)
            .frame(
                Frame::new()
                    .fill(fill(palette.surface))
                    .inner_margin(Margin::symmetric(if collapsed { 4 } else { 8 }, 6)),
            )
            .show(ctx, |ui| {
                // Right border drawn by hand: a frame stroke would leave an unpainted gap
                // next to the exact-width panel.
                let edge = ui.clip_rect().right() - 0.5;
                ui.painter()
                    .with_clip_rect(ctx.content_rect())
                    .line_segment(
                        [
                            pos2(edge, ui.clip_rect().top()),
                            pos2(edge, ui.clip_rect().bottom()),
                        ],
                        Stroke::new(1.0_f32, fill(palette.border)),
                    );
                if collapsed {
                    self.rail(ui, locale, palette, spaces, maximized, &mut actions);
                } else {
                    self.space_list(
                        ui,
                        locale,
                        palette,
                        spaces,
                        visible,
                        maximized,
                        app_memory,
                        &mut actions,
                    );
                }
            });
        actions
    }

    fn set_collapsed(&mut self, collapsed: bool) {
        let mut workspace = self.prefs.settings().workspace;
        workspace.sidebar_collapsed = collapsed;
        if let Err(e) = self.prefs.set_workspace(workspace) {
            eprintln!("nautaz desktop: warning: cannot save preferences: {e}");
        }
    }

    fn rail(
        &mut self,
        ui: &mut Ui,
        locale: Locale,
        palette: &theme::Theme,
        spaces: &[SpaceView],
        maximized: Option<&str>,
        actions: &mut ShellActions,
    ) {
        let (rect, _) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::hover());
        if icon_button(
            ui,
            rect,
            ui.id().with("expand"),
            Icon::ExpandRight,
            tr(locale, Key::ExpandSidebar),
            fill(palette.text),
            fill(palette.surface_muted),
            fill(palette.focus),
        )
        .clicked()
        {
            self.set_collapsed(false);
        }
        ui.add_space(8.0);
        for space in spaces {
            let (rect, response) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::click());
            let selected = self.view.selected.as_deref() == Some(space.id.as_str());
            let name = observe::accessible_name(&space.title, space.state, &space.id, locale);
            response.widget_info(|| {
                egui::WidgetInfo::selected(egui::WidgetType::Button, true, selected, &name)
            });
            let radius = egui::CornerRadius::same(theme::RADIUS_CONTROL);
            if selected {
                ui.painter()
                    .rect_filled(rect, radius, fill(palette.surface_muted));
                ui.painter().rect_stroke(
                    rect.shrink(1.0),
                    radius,
                    Stroke::new(2.0_f32, fill(palette.action)),
                    egui::StrokeKind::Inside,
                );
            } else if response.hovered() {
                ui.painter()
                    .rect_filled(rect, radius, fill(palette.surface_muted));
            }
            let color = state_color(&space.phase, palette);
            paint_favicon(
                ui.painter(),
                Rect::from_center_size(rect.center() - vec2(2.0, 2.0), vec2(16.0, 16.0)),
                space.favicon,
                palette,
            );
            crate::paint_status_icon(
                ui.painter(),
                Rect::from_center_size(rect.right_bottom() - vec2(6.0, 6.0), vec2(10.0, 10.0)),
                &icon_phase(space),
                color,
            );
            focus_ring(ui, &response, fill(palette.focus));
            let response = response.on_hover_text(&name);
            self.row_actions(&response, &space.id, maximized, actions);
        }
    }

    fn row_actions(
        &self,
        response: &Response,
        id: &str,
        maximized: Option<&str>,
        actions: &mut ShellActions,
    ) {
        if response.double_clicked() {
            if maximized == Some(id) {
                actions.restore = true;
            } else {
                actions.focus = Some(id.to_owned());
            }
            actions.select = Some(id.to_owned());
        } else if response.clicked() {
            actions.select = Some(id.to_owned());
            // In focus mode the list switches the focused space, like the old strip did.
            if maximized.is_some_and(|m| m != id) {
                actions.focus = Some(id.to_owned());
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn space_list(
        &mut self,
        ui: &mut Ui,
        locale: Locale,
        palette: &theme::Theme,
        spaces: &[SpaceView],
        visible: &[usize],
        maximized: Option<&str>,
        app_memory: (&str, &str),
        actions: &mut ShellActions,
    ) {
        ui.horizontal(|ui| {
            ui.set_height(28.0);
            ui.label(
                RichText::new(tr(locale, Key::SpacesHeading))
                    .size(14.0)
                    .family(family(FAMILY_BOLD))
                    .color(fill(palette.text)),
            );
            ui.label(
                RichText::new(spaces.len().to_string())
                    .size(12.0)
                    .color(fill(palette.text_muted)),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::hover());
                if icon_button(
                    ui,
                    rect,
                    ui.id().with("collapse"),
                    Icon::CollapseLeft,
                    tr(locale, Key::CollapseSidebar),
                    fill(palette.text),
                    fill(palette.surface_muted),
                    fill(palette.focus),
                )
                .clicked()
                {
                    self.set_collapsed(true);
                }
            });
        });
        ui.add_space(4.0);
        // Local search only when the number of spaces justifies it (spec §6.2).
        if spaces.len() > 3 || !self.view.filter.is_empty() {
            ui.add(
                egui::TextEdit::singleline(&mut self.view.filter)
                    .hint_text(tr(locale, Key::FilterHint))
                    .desired_width(f32::INFINITY)
                    .margin(Margin::symmetric(8, 5)),
            );
            ui.add_space(6.0);
        }
        let resources_height = 64.0;
        let list_height = (ui.available_height() - resources_height).max(48.0);
        egui::ScrollArea::vertical()
            .max_height(list_height)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                if visible.is_empty() && !spaces.is_empty() {
                    ui.label(
                        RichText::new(tr(locale, Key::FilterEmpty))
                            .size(12.0)
                            .color(fill(palette.text_muted)),
                    );
                }
                for &index in visible {
                    let space = &spaces[index];
                    let response = self.list_row(ui, locale, palette, space);
                    self.row_actions(&response, &space.id, maximized, actions);
                }
            });
        // Resources pinned to the bottom of the list.
        let bottom = ui.max_rect().bottom();
        let rect = Rect::from_min_max(
            pos2(ui.max_rect().left(), bottom - resources_height + 8.0),
            pos2(ui.max_rect().right(), bottom),
        );
        ui.painter().line_segment(
            [
                rect.left_top() - vec2(0.0, 4.0),
                rect.right_top() - vec2(0.0, 4.0),
            ],
            Stroke::new(1.0_f32, fill(palette.border)),
        );
        ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
            ui.label(
                RichText::new(tr(locale, Key::Resources))
                    .size(12.0)
                    .family(family(FAMILY_SEMIBOLD))
                    .color(fill(palette.text)),
            );
            ui.add(
                egui::Label::new(
                    RichText::new(app_memory.0)
                        .size(12.0)
                        .family(FontFamily::Monospace)
                        .color(fill(palette.text_muted)),
                )
                .truncate()
                .sense(Sense::hover()),
            )
            .on_hover_text(app_memory.1);
        });
    }

    fn list_row(
        &self,
        ui: &mut Ui,
        locale: Locale,
        palette: &theme::Theme,
        space: &SpaceView,
    ) -> Response {
        let width = ui.available_width();
        let (rect, response) =
            ui.allocate_exact_size(vec2(width, density::LIST_ROW_HEIGHT - 4.0), Sense::click());
        let selected = self.view.selected.as_deref() == Some(space.id.as_str());
        let name = observe::accessible_name(&space.title, space.state, &space.id, locale);
        response.widget_info(|| {
            egui::WidgetInfo::selected(egui::WidgetType::Button, true, selected, &name)
        });
        let radius = egui::CornerRadius::same(theme::RADIUS_CONTROL);
        let painter = ui.painter();
        if selected {
            painter.rect_filled(rect, radius, fill(palette.surface_muted));
            painter.rect_filled(
                Rect::from_min_size(rect.min + vec2(0.0, 6.0), vec2(3.0, rect.height() - 12.0)),
                1.0,
                fill(palette.action),
            );
        } else if response.hovered() {
            painter.rect_filled(rect, radius, fill(palette.surface_muted));
        }
        let color = state_color(&space.phase, palette);
        paint_favicon(
            painter,
            Rect::from_center_size(pos2(rect.left() + 18.0, rect.center().y), vec2(18.0, 18.0)),
            space.favicon,
            palette,
        );
        crate::paint_status_icon(
            painter,
            Rect::from_center_size(
                pos2(rect.right() - 12.0, rect.top() + 14.0),
                vec2(12.0, 12.0),
            ),
            &icon_phase(space),
            color,
        );
        let text_x = rect.left() + 36.0;
        let text_w = rect.right() - text_x - 24.0;
        let title = elided(
            ui,
            &space.title,
            FontId::new(13.0, family(FAMILY_SEMIBOLD)),
            fill(palette.text),
            text_w,
        );
        painter.galley(pos2(text_x, rect.top() + 5.0), title, fill(palette.text));
        // Second line: agent (lease owner) when one exists, else the host; then the state.
        let who = space
            .agent
            .clone()
            .or_else(|| space.host.clone())
            .unwrap_or_default();
        let state = tr(locale, space.state);
        let second = if who.is_empty() {
            state.to_owned()
        } else {
            format!("{who} · {state}")
        };
        let meta = elided(
            ui,
            &second,
            FontId::new(12.0, family(FAMILY_REGULAR)),
            fill(palette.text_muted),
            text_w,
        );
        painter.galley(
            pos2(text_x, rect.top() + 24.0),
            meta,
            fill(palette.text_muted),
        );
        focus_ring(ui, &response, fill(palette.focus));
        if response.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        let mut tooltip = format!("{}\n{}", name, tr(locale, Key::SelectTooltip));
        if let Some(agent) = &space.agent {
            tooltip.push('\n');
            tooltip.push_str(&tr_n(locale, Key::AgentTooltip, agent));
        }
        response.on_hover_text(tooltip)
    }

    /// Workspace toolbar (spec §6.3). Returns local actions.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn toolbar(
        &mut self,
        ui: &mut Ui,
        locale: Locale,
        palette: &theme::Theme,
        spaces: &[SpaceView],
        visible: usize,
        maximized: Option<&str>,
        mixed_possible: bool,
    ) -> ShellActions {
        let mut actions = ShellActions::default();
        ui.horizontal(|ui| {
            ui.set_height(density::TOOLBAR_HEIGHT - 4.0);
            ui.spacing_mut().item_spacing.x = 4.0;
            if tool_button(
                ui,
                Some(Icon::Grid),
                tr(locale, Key::Overview),
                maximized.is_none(),
                true,
                tr(locale, Key::OverviewTooltip),
                palette,
                true,
            )
            .clicked()
                && maximized.is_some()
            {
                actions.restore = true;
            }
            let selected = self
                .view
                .selected
                .clone()
                .filter(|id| spaces.iter().any(|s| s.id == *id));
            let can_focus = selected.is_some() && maximized != selected.as_deref();
            let focus_tip = if selected.is_some() {
                tr(locale, Key::FocusTooltip)
            } else {
                tr(locale, Key::FocusNeedsSelection)
            };
            if tool_button(
                ui,
                Some(Icon::Focus),
                tr(locale, Key::Focus),
                maximized.is_some(),
                can_focus || maximized.is_some(),
                focus_tip,
                palette,
                true,
            )
            .clicked()
                && can_focus
            {
                actions.focus = selected;
            }
            vertical_divider(ui, fill(palette.border), 20.0);
            ui.label(
                RichText::new(tr(locale, Key::Distribution))
                    .size(12.0)
                    .color(fill(palette.text_muted)),
            )
            .on_hover_text(tr(locale, Key::DistributionTooltip));
            let current = self.prefs.settings().workspace.distribution;
            let mut chosen = None;
            for (option, key) in [
                (DistributionPref::Auto, Key::DistributionAuto),
                (DistributionPref::Grid, Key::DistributionGrid),
                (DistributionPref::Mixed, Key::DistributionMixed),
            ] {
                let enabled = option != DistributionPref::Mixed || mixed_possible;
                if tool_button(
                    ui,
                    None,
                    tr(locale, key),
                    current == option,
                    enabled,
                    tr(locale, Key::DistributionTooltip),
                    palette,
                    false,
                )
                .clicked()
                {
                    chosen = Some(option);
                }
            }
            if let Some(option) = chosen.filter(|o| *o != current) {
                let mut workspace = self.prefs.settings().workspace;
                workspace.distribution = option;
                if let Err(e) = self.prefs.set_workspace(workspace) {
                    eprintln!("nautaz desktop: warning: cannot save preferences: {e}");
                }
            }
            vertical_divider(ui, fill(palette.border), 20.0);
            for (zoom, key, tip) in [
                (Zoom::Fit, Key::FitView, Key::FitTooltip),
                (Zoom::Actual, Key::ActualSize, Key::ActualSizeTooltip),
            ] {
                if tool_button(
                    ui,
                    None,
                    tr(locale, key),
                    self.view.zoom == zoom,
                    true,
                    tr(locale, tip),
                    palette,
                    false,
                )
                .clicked()
                {
                    self.view.zoom = zoom;
                }
            }
            // Spec 043-A: one click opens a mobile/tablet/desktop review group.
            vertical_divider(ui, fill(palette.border), 20.0);
            self.group_create_button(ui, locale, palette, spaces.len());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let open = self.view.inspector.open;
                if tool_button(
                    ui,
                    Some(Icon::Inspector),
                    tr(locale, Key::Inspector),
                    open,
                    true,
                    tr(locale, Key::InspectorTooltip),
                    palette,
                    false,
                )
                .clicked()
                {
                    actions.inspector = Some(!open);
                }
                vertical_divider(ui, fill(palette.border), 20.0);
                let muted = |text: String| {
                    RichText::new(text)
                        .size(12.0)
                        .family(family(FAMILY_REGULAR))
                        .color(fill(palette.text_muted))
                };
                if maximized.is_some() && spaces.len() > 1 {
                    ui.label(muted(tr_n(
                        locale,
                        Key::BackgroundRunning,
                        spaces.len() - 1,
                    )));
                } else if visible < spaces.len() {
                    ui.label(muted(format!("{visible} / {}", spaces.len())));
                }
            });
        });
        actions
    }
}
