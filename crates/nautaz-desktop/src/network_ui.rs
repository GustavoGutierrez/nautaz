//! Spec 026: the «Red simulada» badge of a panel header. Shown only while the space has
//! active `route` rules under `policy.routes:"allow"`, so the person watching the window
//! knows the page may be answered by an agent and not by the server.
//!
//! Spec 032: the badge has its own glyph (two opposite arrows: requests answered or changed
//! on the way) and outline in the theme's warning role, over the muted surface; colors come
//! from `nautaz_theme::simulated_network_badge` (WCAG AA in both themes, tested there).

use crate::i18n::{Key, Locale, tr};
use crate::{FAMILY_SEMIBOLD, family, fill};
use eframe::egui::{self, FontId, Rect, Sense, Stroke, Ui, pos2};
use nautaz_protocol::{RoutePolicy, RouteStatus};
use nautaz_theme as theme;

/// Name of the badge glyph reported by the `ui.view` hook.
pub const BADGE_ICON: &str = "simulated-network";

/// Label and tooltip of the badge.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetworkBadge {
    pub label: String,
    pub tooltip: String,
}

/// Width of the badge for `label` (glyph + padding), so the title row can make room.
pub(crate) fn badge_width(ui: &Ui, label: &str) -> f32 {
    if label.is_empty() {
        return 24.0;
    }
    let galley = ui.painter().layout_no_wrap(
        label.to_owned(),
        FontId::new(12.0, family(FAMILY_SEMIBOLD)),
        egui::Color32::WHITE,
    );
    galley.size().x + 30.0
}

/// Two opposite arrows (top to the right, bottom to the left), 14 × 12, in `ink`.
pub(crate) fn paint_network_glyph(painter: &egui::Painter, center: egui::Pos2, ink: egui::Color32) {
    let stroke = Stroke::new(1.6_f32, ink);
    let (left, right) = (center.x - 6.0, center.x + 6.0);
    let (top, bottom) = (center.y - 3.0, center.y + 3.0);
    painter.line_segment([pos2(left, top), pos2(right, top)], stroke);
    painter.line_segment([pos2(right, top), pos2(right - 3.5, top - 3.0)], stroke);
    painter.line_segment([pos2(right, top), pos2(right - 3.5, top + 3.0)], stroke);
    painter.line_segment([pos2(right, bottom), pos2(left, bottom)], stroke);
    painter.line_segment([pos2(left, bottom), pos2(left + 3.5, bottom - 3.0)], stroke);
    painter.line_segment([pos2(left, bottom), pos2(left + 3.5, bottom + 3.0)], stroke);
}

/// Draws the badge ending at `right` (vertically centered on `mid`) and returns its rect.
/// A narrow panel passes an empty label: the glyph stays, the text moves to the tooltip
/// and the accessible name.
pub(crate) fn paint_badge(
    ui: &mut Ui,
    id: egui::Id,
    right: f32,
    mid: f32,
    badge: &NetworkBadge,
    palette: &theme::Theme,
) -> Rect {
    let colors = theme::simulated_network_badge(palette);
    let width = badge_width(ui, &badge.label);
    let rect = Rect::from_min_max(pos2(right - width, mid - 10.0), pos2(right, mid + 10.0));
    let painter = ui.painter();
    let radius = egui::CornerRadius::same(theme::RADIUS_CONTROL);
    painter.rect_filled(rect, radius, fill(colors.background));
    painter.rect_stroke(
        rect,
        radius,
        Stroke::new(1.0_f32, fill(colors.border)),
        egui::StrokeKind::Inside,
    );
    paint_network_glyph(painter, pos2(rect.left() + 12.0, mid), fill(colors.icon));
    if !badge.label.is_empty() {
        let galley = painter.layout_no_wrap(
            badge.label.clone(),
            FontId::new(12.0, family(FAMILY_SEMIBOLD)),
            fill(colors.text),
        );
        painter.galley(
            pos2(rect.left() + 23.0, mid - galley.size().y / 2.0),
            galley,
            fill(colors.text),
        );
    }
    let response = ui.interact(rect, id, Sense::hover());
    let name = if badge.label.is_empty() {
        badge.tooltip.clone()
    } else {
        format!("{}. {}", badge.label, badge.tooltip)
    };
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, &name));
    response.on_hover_text(&badge.tooltip);
    rect
}

/// `None` (hidden) unless interception is allowed and at least one rule is still active.
pub fn badge(locale: Locale, routes: &RouteStatus) -> Option<NetworkBadge> {
    if routes.policy != RoutePolicy::Allow || routes.active == 0 {
        return None;
    }
    Some(NetworkBadge {
        label: tr(locale, Key::SimulatedNetwork).to_owned(),
        tooltip: tr(locale, Key::SimulatedNetworkTooltip)
            .replace("{rules}", &routes.active.to_string())
            .replace("{hits}", &routes.hits.to_string()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(policy: RoutePolicy, active: usize, hits: u64) -> RouteStatus {
        RouteStatus {
            policy,
            active,
            hits,
        }
    }

    #[test]
    fn s026_badge_only_while_rules_are_active() {
        assert_eq!(badge(Locale::Es, &status(RoutePolicy::Deny, 0, 0)), None);
        assert_eq!(badge(Locale::Es, &status(RoutePolicy::Allow, 0, 7)), None);
        let es = badge(Locale::Es, &status(RoutePolicy::Allow, 2, 5)).unwrap();
        assert_eq!(es.label, "Red simulada");
        assert!(es.tooltip.contains("2 reglas") && es.tooltip.contains("5 peticiones"));
        let en = badge(Locale::En, &status(RoutePolicy::Allow, 1, 0)).unwrap();
        assert_eq!(en.label, "Simulated network");
        assert!(!en.tooltip.contains('{'));
    }
}
