//! Spec 015: Canopy design tools in the desktop window.
//!
//! The pure part (testable without a window) composes the per-space indicator, the rows
//! of the "Canopy" section of the panel "…" menu and the `canopy` command each row runs.
//! The window part draws the chip in the identity row, the menu section and runs the
//! queued action through the host engine with `source:"ui"` (the same path an agent's
//! `canopy` takes, so a lease held by an agent is honoured and never bypassed).
//!
//! State is read from `Engine::canopy_active` (host state only, no probe) on frames that
//! are drawn anyway: nothing here asks egui for a repaint.

use crate::i18n::{Key, Locale, tr, tr_n};
use crate::{FAMILY_SEMIBOLD, Viewer, family, fill};
use eframe::egui::{self, Color32, FontId, Rect, RichText, Sense, Stroke, Ui, pos2, vec2};
use nautaz_protocol::{
    ActivitySource, CANOPY_TOOLS, CanopyQuery, CanopyTool, Command, CommandError,
};
use nautaz_theme as theme;

/// Name of a layer in the active language.
pub fn layer_label(tool: CanopyTool) -> Key {
    match tool {
        CanopyTool::Grid => Key::CanopyGrid,
        CanopyTool::PageRulers => Key::CanopyPageRulers,
        CanopyTool::Xray => Key::CanopyXray,
        CanopyTool::Breakpoints => Key::CanopyBreakpoints,
        CanopyTool::Rulers => Key::CanopyRulers,
        CanopyTool::Drawings => Key::CanopyDrawings,
        CanopyTool::Marks => Key::CanopyMarks,
        CanopyTool::Reference => Key::CanopyReference,
    }
}

/// Content layers are created by agents and visible by default; tool layers start off.
pub fn is_content_layer(tool: CanopyTool) -> bool {
    matches!(
        tool,
        CanopyTool::Rulers | CanopyTool::Drawings | CanopyTool::Marks | CanopyTool::Reference
    )
}

/// Chip of the identity row: short label and the accessible name / tooltip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CanopyIndicator {
    pub label: String,
    pub tooltip: String,
}

/// Indicator for the active layers of a space; `None` (hidden) when nothing is drawn.
/// Layers are listed in the protocol order (`CANOPY_TOOLS`), whatever the input order.
pub fn indicator(locale: Locale, active: &[CanopyTool]) -> Option<CanopyIndicator> {
    let names: Vec<&str> = CANOPY_TOOLS
        .iter()
        .filter(|tool| active.contains(tool))
        .map(|tool| tr(locale, layer_label(*tool)))
        .collect();
    if names.is_empty() {
        return None;
    }
    Some(CanopyIndicator {
        label: tr_n(locale, Key::CanopyIndicator, names.len()),
        tooltip: tr_n(locale, Key::CanopyIndicatorTooltip, names.join(", ")),
    })
}

/// One checkable row of the menu section.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuRow {
    pub tool: CanopyTool,
    pub label: Key,
    pub checked: bool,
    /// Extra muted text: a content layer that draws nothing is empty or hidden (the host
    /// only knows "active"), so the row stays usable to show it again.
    pub hint: Option<Key>,
}

/// Rows of the menu section: tool layers first, then the agents' content layers.
pub fn menu_rows(active: &[CanopyTool]) -> (Vec<MenuRow>, Vec<MenuRow>) {
    let row = |tool: CanopyTool| {
        let checked = active.contains(&tool);
        MenuRow {
            tool,
            label: layer_label(tool),
            checked,
            hint: (is_content_layer(tool) && !checked).then_some(Key::CanopyContentEmpty),
        }
    };
    let (content, tools): (Vec<CanopyTool>, Vec<CanopyTool>) =
        CANOPY_TOOLS.into_iter().partition(|t| is_content_layer(*t));
    (
        tools.into_iter().map(row).collect(),
        content.into_iter().map(row).collect(),
    )
}

/// What a click in the menu section asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CanopyAction {
    /// Show (`on`) or hide one layer without deleting its content.
    Toggle { tool: CanopyTool, on: bool },
    /// `reset` of every layer: tools off, rulers/drawings/marks removed.
    Clear,
}

/// The `canopy` command a menu action runs (no lease: the window never holds one).
pub fn command(space: &str, action: CanopyAction) -> Command {
    let query = match action {
        CanopyAction::Toggle { tool, on } => CanopyQuery {
            space: space.to_owned(),
            action: if on { "enable" } else { "disable" }.into(),
            tools: Some(vec![tool.as_str().into()]),
            ..Default::default()
        },
        CanopyAction::Clear => CanopyQuery {
            space: space.to_owned(),
            action: "reset".into(),
            tools: None,
            ..Default::default()
        },
    };
    Command::Canopy(Box::new(query))
}

/// Human text for a failed menu action, in the active language.
pub fn error_text(locale: Locale, error: &CommandError) -> String {
    match error.code.as_str() {
        "LEASE_REQUIRED" | "LEASE_MISMATCH" | "LEASE_BUSY" => {
            tr(locale, Key::CanopyErrorLease).to_owned()
        }
        "ENGINE_UNAVAILABLE" => tr(locale, Key::CanopyErrorUnavailable).to_owned(),
        _ => tr_n(locale, Key::CanopyErrorGeneric, &error.message),
    }
}

/// Last failed action of a space, shown in its menu section for a few seconds.
#[derive(Debug, Clone)]
pub(crate) struct CanopyError {
    pub space: String,
    pub text: String,
    pub at: std::time::Instant,
}

/// How long a failure stays in the menu.
const ERROR_TTL: std::time::Duration = std::time::Duration::from_secs(8);

/// Small "ruler" glyph (a bar with ticks), 14 × 14, painted in `ink`.
pub(crate) fn paint_ruler_glyph(painter: &egui::Painter, center: egui::Pos2, ink: Color32) {
    let stroke = Stroke::new(1.4_f32, ink);
    let body = Rect::from_center_size(center, vec2(13.0, 6.0));
    painter.rect_stroke(body, 1.0, stroke, egui::StrokeKind::Middle);
    for (i, x) in [-3.75_f32, -1.25, 1.25, 3.75].into_iter().enumerate() {
        let len = if i % 2 == 0 { 2.5 } else { 1.5 };
        painter.line_segment(
            [
                pos2(center.x + x, body.top()),
                pos2(center.x + x, body.top() + len),
            ],
            stroke,
        );
    }
}

/// Width of the chip for `label` (0 when hidden), so the title row can make room.
pub(crate) fn chip_width(ui: &Ui, label: &str) -> f32 {
    let galley = ui.painter().layout_no_wrap(
        label.to_owned(),
        FontId::new(12.0, family(FAMILY_SEMIBOLD)),
        Color32::WHITE,
    );
    galley.size().x + 32.0
}

/// Draws the chip ending at `right` (vertically centered on `mid`) and returns its rect.
/// Hover shows the layer list; the accessible name carries it too.
pub(crate) fn paint_chip(
    ui: &mut Ui,
    id: egui::Id,
    right: f32,
    mid: f32,
    indicator: &CanopyIndicator,
    palette: &theme::Theme,
) -> Rect {
    let ink = fill(palette.text);
    let galley = ui.painter().layout_no_wrap(
        indicator.label.clone(),
        FontId::new(12.0, family(FAMILY_SEMIBOLD)),
        ink,
    );
    let width = galley.size().x + 28.0;
    let rect = Rect::from_min_max(pos2(right - width, mid - 10.0), pos2(right, mid + 10.0));
    let painter = ui.painter();
    painter.rect_filled(
        rect,
        egui::CornerRadius::same(theme::RADIUS_CONTROL),
        fill(palette.surface_muted),
    );
    paint_ruler_glyph(painter, pos2(rect.left() + 12.0, mid), ink);
    painter.galley(
        pos2(rect.left() + 22.0, mid - galley.size().y / 2.0),
        galley,
        ink,
    );
    let response = ui.interact(rect, id, Sense::hover());
    let name = indicator.tooltip.clone();
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, &name));
    response.on_hover_text(&indicator.tooltip);
    rect
}

/// "Canopy" section of the panel menu. Returns the action the person picked, if any.
/// The menu stays open after a toggle so the result (or an error) is visible in place.
pub(crate) fn menu_section(
    ui: &mut Ui,
    active: &[CanopyTool],
    error: Option<&str>,
    locale: Locale,
    palette: &theme::Theme,
) -> Option<CanopyAction> {
    let muted = fill(palette.text_muted);
    let mut picked = None;
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
        paint_ruler_glyph(ui.painter(), rect.center(), fill(palette.text));
        ui.label(RichText::new(tr(locale, Key::CanopyMenuHeading)).family(family(FAMILY_SEMIBOLD)));
    });
    let (tools, content) = menu_rows(active);
    let mut rows = |ui: &mut Ui, rows: Vec<MenuRow>| {
        for row in rows {
            let mut checked = row.checked;
            let label = tr(locale, row.label);
            let response = ui.checkbox(&mut checked, label);
            let response = match row.hint {
                Some(hint) => {
                    let text = tr(locale, hint);
                    response.on_hover_text(text)
                }
                None => response,
            };
            if response.changed() {
                picked = Some(CanopyAction::Toggle {
                    tool: row.tool,
                    on: checked,
                });
            }
        }
    };
    rows(ui, tools);
    ui.label(
        RichText::new(tr(locale, Key::CanopyContentHeading))
            .size(12.0)
            .family(family(FAMILY_SEMIBOLD))
            .color(muted),
    );
    // One note for the content rows that draw nothing (empty or hidden: the host only
    // knows "active"), instead of one line per row.
    let hidden = content.iter().any(|row| row.hint.is_some());
    rows(ui, content);
    if hidden {
        ui.label(
            RichText::new(tr(locale, Key::CanopyContentEmpty))
                .size(12.0)
                .color(muted),
        );
    }
    // Always available: hidden content still exists and `reset` removes it too.
    let clear = ui
        .button(tr(locale, Key::CanopyClear))
        .on_hover_text(tr(locale, Key::CanopyClearTooltip));
    if clear.clicked() {
        picked = Some(CanopyAction::Clear);
    }
    if let Some(text) = error {
        ui.horizontal_wrapped(|ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
            crate::paint_status_icon(
                ui.painter(),
                rect,
                &nautaz_protocol::Phase::Failed,
                fill(palette.danger),
            );
            ui.label(RichText::new(text).size(12.0).color(fill(palette.danger)));
        });
    }
    picked
}

impl Viewer {
    /// Spec 015: runs one Canopy menu action on `space` through the host engine with
    /// `source:"ui"` (recorded in `activity`). The `ui.canopy` test hook calls exactly
    /// this. A failure is kept for the menu (lease held by an agent, engine missing).
    pub(crate) fn run_canopy_action(
        &mut self,
        space: &str,
        action: CanopyAction,
        locale: Locale,
    ) -> Result<serde_json::Value, CommandError> {
        use nautaz_runtime::BrowserEngine;
        let result = self
            .engine
            .borrow_mut()
            .execute_from(command(space, action), ActivitySource::Ui);
        self.canopy_outcome(space, locale, result)
    }

    /// Shows (or clears) the menu error of `space` for a finished Canopy action.
    pub(crate) fn canopy_outcome(
        &mut self,
        space: &str,
        locale: Locale,
        result: Result<serde_json::Value, CommandError>,
    ) -> Result<serde_json::Value, CommandError> {
        match &result {
            Ok(_) => {
                if self
                    .view
                    .canopy_error
                    .as_ref()
                    .is_some_and(|e| e.space == space)
                {
                    self.view.canopy_error = None;
                }
            }
            Err(error) => {
                self.view.canopy_error = Some(CanopyError {
                    space: space.to_owned(),
                    text: error_text(locale, error),
                    at: std::time::Instant::now(),
                });
            }
        }
        result
    }

    /// Queues the action of the menu this frame (spec 016: a task in queue order; its
    /// result reaches the menu through [`Viewer::canopy_outcome`]).
    pub(crate) fn run_pending_canopy(&mut self, _locale: Locale) {
        if let Some((space, action)) = self.pending_canopy.take() {
            self.submit_ui(crate::commands::UiJob::Canopy { space, action });
        }
    }

    /// Error text to show in `space`'s menu, while it is fresh.
    pub(crate) fn canopy_error_for(&mut self, space: &str) -> Option<String> {
        let fresh = self
            .view
            .canopy_error
            .as_ref()
            .is_some_and(|e| e.at.elapsed() < ERROR_TTL);
        if !fresh {
            self.view.canopy_error = None;
            return None;
        }
        self.view
            .canopy_error
            .as_ref()
            .filter(|e| e.space == space)
            .map(|e| e.text.clone())
    }

    /// Desktop-only stdin hook for tests: `{"id":"1","method":"ui.canopy","params":
    /// {"space":"ID","tool":"grid","on":true}}` toggles one layer, `{"space":"ID",
    /// "clear":true}` clears every layer; both run exactly what the panel menu runs
    /// (`run_canopy_action`, `source:"ui"`). The reply is the `canopy` result or its
    /// error (e.g. `LEASE_REQUIRED`). Not part of the protocol.
    pub(super) fn ui_canopy_command(
        &mut self,
        line: &[u8],
        start: std::time::Instant,
    ) -> Option<nautaz_protocol::Response> {
        let value: serde_json::Value = serde_json::from_slice(line).ok()?;
        if value.get("method")?.as_str()? != "ui.canopy" {
            return None;
        }
        let id = value
            .get("id")
            .and_then(|v| v.as_str())
            .unwrap_or("invalid")
            .to_owned();
        let params = value.get("params").cloned().unwrap_or_default();
        let respond_err = |id: String, message: String| {
            Some(nautaz_protocol::respond(
                id,
                start,
                Err::<serde_json::Value, _>(CommandError::invalid_argument(message)),
            ))
        };
        let Some(space) = params.get("space").and_then(|v| v.as_str()) else {
            return respond_err(id, "ui.canopy needs params.space".into());
        };
        let action = if params.get("clear").and_then(|v| v.as_bool()) == Some(true) {
            CanopyAction::Clear
        } else {
            let tool = match params.get("tool").and_then(|v| v.as_str()) {
                Some(name) => match CanopyTool::parse(name) {
                    Ok(tool) => tool,
                    Err(error) => return respond_err(id, error.message),
                },
                None => return respond_err(id, "ui.canopy needs params.tool or clear".into()),
            };
            let Some(on) = params.get("on").and_then(|v| v.as_bool()) else {
                return respond_err(id, "ui.canopy params.on must be a boolean".into());
            };
            CanopyAction::Toggle { tool, on }
        };
        let locale = self.prefs.locale();
        let space = space.to_owned();
        let result = self.run_canopy_action(&space, action, locale);
        Some(nautaz_protocol::respond(id, start, result))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn s015_indicator_is_hidden_without_active_layers() {
        assert_eq!(indicator(Locale::Es, &[]), None);
        assert_eq!(indicator(Locale::En, &[]), None);
    }

    #[test]
    fn s015_indicator_counts_and_lists_layers_in_protocol_order() {
        let active = [CanopyTool::Marks, CanopyTool::Grid, CanopyTool::Xray];
        let es = indicator(Locale::Es, &active).expect("visible");
        assert_eq!(es.label, "Canopy · 3");
        assert_eq!(
            es.tooltip,
            "Capas activas de Canopy: Cuadrícula, Rayos X, Marcas (resaltados)"
        );
        let en = indicator(Locale::En, &active).expect("visible");
        assert_eq!(en.label, "Canopy · 3");
        assert_eq!(
            en.tooltip,
            "Active Canopy layers: Grid, X-Ray, Marks (highlights)"
        );
    }

    #[test]
    fn s015_menu_rows_split_tools_and_content_with_checked_state() {
        let (tools, content) = menu_rows(&[CanopyTool::PageRulers, CanopyTool::Drawings]);
        let names: Vec<_> = tools.iter().map(|r| r.tool).collect();
        assert_eq!(
            names,
            [
                CanopyTool::Grid,
                CanopyTool::PageRulers,
                CanopyTool::Xray,
                CanopyTool::Breakpoints
            ]
        );
        assert!(tools.iter().all(|r| r.hint.is_none()));
        assert_eq!(
            tools
                .iter()
                .filter(|r| r.checked)
                .map(|r| r.tool)
                .collect::<Vec<_>>(),
            [CanopyTool::PageRulers]
        );
        let names: Vec<_> = content.iter().map(|r| r.tool).collect();
        assert_eq!(
            names,
            [
                CanopyTool::Rulers,
                CanopyTool::Drawings,
                CanopyTool::Marks,
                CanopyTool::Reference
            ]
        );
        // Spec 049 R10: annotations live in the drawings layer; the mockup overlay is its
        // own content layer, named in both languages.
        assert_eq!(
            tr(Locale::Es, layer_label(CanopyTool::Drawings)),
            "Dibujos y anotaciones"
        );
        assert_eq!(
            tr(Locale::En, layer_label(CanopyTool::Reference)),
            "Reference (mockup)"
        );
        assert_eq!(
            tr(Locale::Es, layer_label(CanopyTool::Reference)),
            "Referencia (maqueta)"
        );
        // Active content: checked, no hint. Inactive content: empty or hidden.
        let drawings = &content[1];
        assert!(drawings.checked && drawings.hint.is_none());
        assert!(!content[0].checked);
        assert_eq!(content[0].hint, Some(Key::CanopyContentEmpty));
    }

    #[test]
    fn s015_toggle_maps_to_enable_or_disable_of_one_tool() {
        let on = command(
            "s1",
            CanopyAction::Toggle {
                tool: CanopyTool::PageRulers,
                on: true,
            },
        );
        let Command::Canopy(query) = on else {
            panic!("canopy command")
        };
        assert_eq!(query.space, "s1");
        assert_eq!(query.action, "enable");
        assert_eq!(query.tools, Some(vec!["pageRulers".to_owned()]));
        assert_eq!(query.lease, None);
        let off = command(
            "s1",
            CanopyAction::Toggle {
                tool: CanopyTool::Marks,
                on: false,
            },
        );
        let Command::Canopy(query) = off else {
            panic!("canopy command")
        };
        assert_eq!(query.action, "disable");
        assert_eq!(query.tools, Some(vec!["marks".to_owned()]));
        // The command is valid as a wire request (same validation as an agent's).
        assert!(command("s1", CanopyAction::Clear).validate().is_ok());
    }

    #[test]
    fn s015_clear_is_a_reset_of_every_layer() {
        let Command::Canopy(query) = command("s2", CanopyAction::Clear) else {
            panic!("canopy command")
        };
        assert_eq!(query.action, "reset");
        assert_eq!(query.tools, None);
        assert_eq!(query.space, "s2");
    }

    #[test]
    fn s015_errors_are_human_and_never_suggest_bypassing_the_lease() {
        let lease = CommandError::new("LEASE_REQUIRED", "space s1 is leased");
        assert_eq!(
            error_text(Locale::En, &lease),
            "An agent holds this space's lease; Canopy cannot be changed from the window."
        );
        let missing = CommandError::new("ENGINE_UNAVAILABLE", "no browser");
        assert_eq!(error_text(Locale::Es, &missing), "Navegador no disponible.");
        let other = CommandError::new("UNKNOWN_SPACE", "no space x");
        assert_eq!(
            error_text(Locale::En, &other),
            "Could not change Canopy: no space x"
        );
    }
}
