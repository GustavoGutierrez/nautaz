//! «Ajustes» / «Settings» modal, opened from the gear button of the header.
//!
//! Same functions and persistence as before (`desktop.json` through `Prefs`, the
//! `ui.settings` hook untouched): theme, language, the monitor to open on, the workspace
//! view, the default cookie profile, output folders, upload limits and the keyboard
//! shortcuts, now grouped in sections. Left: a search field and the section navigation
//! (`settings_nav.rs`, pure); right: the selected section, scrolling. Flat surfaces
//! (surface + border tokens, panel radius), 4 px grid, 32 px controls, visible focus,
//! Esc / click on the backdrop to close and full keyboard use (Tab: search → navigation →
//! content → close; ↑/↓ between sections; ←/→ change a segmented choice).

use crate::i18n::{Key, Locale, tr, tr_n};
use crate::monitor::{self, MonitorPref, Source};
use crate::settings::{LocalePref, ThemePref};
use crate::settings_nav::{self as nav, Section};
use crate::shell::{Icon, elided, focus_ring, icon_button, paint_icon, tool_button};
use crate::workspace::DistributionPref;
use crate::{FAMILY_BOLD, FAMILY_REGULAR, FAMILY_SEMIBOLD, Viewer, family, fill};
use eframe::egui::{
    self, Color32, CornerRadius, FontFamily, FontId, Rect, Response, Sense, Stroke, Ui, pos2, vec2,
};
use nautaz_theme as theme;
use std::sync::OnceLock;

const SEGMENT_HEIGHT: f32 = 32.0;
const ROW_HEIGHT: f32 = 44.0;
const HEADER_HEIGHT: f32 = 56.0;
const NAV_ITEM_HEIGHT: f32 = 32.0;
const CONTENT_PAD: f32 = 24.0;
/// Description text never runs longer than this (~60 characters at 13 px).
const TEXT_MAX_WIDTH: f32 = 400.0;
const SEARCH_ID: &str = "nautaz-settings-search";

static VERSION: OnceLock<&'static str> = OnceLock::new();

/// The application version shown in the navigation footer (set once by the binary).
pub fn set_version(version: &'static str) {
    let _ = VERSION.set(version);
}

pub(crate) fn version() -> &'static str {
    VERSION.get().copied().unwrap_or(env!("CARGO_PKG_VERSION"))
}

fn section_icon(section: Section) -> Icon {
    match section {
        Section::Appearance => Icon::Palette,
        Section::Window => Icon::Window,
        Section::Viewports => Icon::Devices,
        Section::Engines => Icon::Inspector,
        Section::Agents => Icon::Pointer,
        Section::AgentGlow => Icon::Eye,
        Section::Profiles => Icon::Globe,
        Section::Sessions => Icon::Key,
        Section::Credentials => Icon::Lock,
        Section::Recordings => Icon::Camera,
        Section::Data => Icon::Folder,
        Section::Reports => Icon::Report,
        Section::Updates => Icon::Refresh,
        Section::Shortcuts => Icon::Keyboard,
    }
}

pub(crate) fn note(ui: &mut Ui, text: &str, palette: &theme::Theme) {
    ui.add(
        egui::Label::new(
            egui::RichText::new(text)
                .size(12.0)
                .family(family(FAMILY_REGULAR))
                .color(fill(palette.text_muted)),
        )
        .wrap(),
    );
}

/// 1 px border line across the content, between rows.
pub(crate) fn row_divider(ui: &mut Ui, palette: &theme::Theme) {
    let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter()
        .rect_filled(line, CornerRadius::ZERO, fill(palette.border));
}

/// Heading of a block inside a section («Carpetas», «Archivos adjuntos»).
pub(crate) fn subheading(ui: &mut Ui, text: &str, palette: &theme::Theme) {
    ui.add_space(16.0);
    ui.label(
        egui::RichText::new(text)
            .size(15.0)
            .family(family(FAMILY_BOLD))
            .color(fill(palette.text)),
    );
    ui.add_space(4.0);
}

/// One settings row: label (600) and an optional muted description on the left, the
/// control right-aligned and vertically centered. When the content is too narrow for
/// both, the control goes under the text. `control` is the control's size.
pub(crate) fn setting_row(
    ui: &mut Ui,
    label: &str,
    description: Option<&str>,
    control: egui::Vec2,
    palette: &theme::Theme,
    add: impl FnOnce(&mut Ui),
) {
    let width = ui.available_width();
    let stacked = width - control.x - 24.0 < 180.0;
    let text_width = if stacked {
        width.min(TEXT_MAX_WIDTH)
    } else {
        (width - control.x - 24.0).min(TEXT_MAX_WIDTH)
    };
    let title = ui.painter().layout(
        label.to_owned(),
        FontId::new(14.0, family(FAMILY_SEMIBOLD)),
        fill(palette.text),
        text_width,
    );
    let detail = description.map(|d| {
        ui.painter().layout(
            d.to_owned(),
            FontId::new(13.0, family(FAMILY_REGULAR)),
            fill(palette.text_muted),
            text_width,
        )
    });
    let text_height = title.size().y + detail.as_ref().map_or(0.0, |g| 2.0 + g.size().y);
    let pad = 12.0;
    let height = if stacked {
        text_height + 8.0 + control.y + 2.0 * pad
    } else {
        text_height.max(control.y) + 2.0 * pad
    };
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let text_top = if stacked {
        rect.top() + pad
    } else {
        rect.center().y - text_height / 2.0
    };
    let title_height = title.size().y;
    ui.painter()
        .galley(pos2(rect.left(), text_top), title, fill(palette.text));
    if let Some(detail) = detail {
        ui.painter().galley(
            pos2(rect.left(), text_top + title_height + 2.0),
            detail,
            fill(palette.text_muted),
        );
    }
    let control_rect = if stacked {
        Rect::from_min_size(pos2(rect.left(), rect.bottom() - pad - control.y), control)
    } else {
        Rect::from_min_size(
            pos2(rect.right() - control.x, rect.center().y - control.y / 2.0),
            control,
        )
    };
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(control_rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    add(&mut child);
}

/// One option of a segmented control.
pub(crate) struct Segment<T> {
    pub value: T,
    pub icon: Option<Icon>,
    pub label: String,
    pub tooltip: String,
}

/// Segmented control: a muted track with equal segments; the selected one is a raised
/// surface with the action border and text. Left/Right move the choice while focused.
/// Icon-only segments (`show_labels: false`) keep the label as accessible name.
#[allow(clippy::too_many_arguments)]
pub(crate) fn segmented<T: Copy + PartialEq>(
    ui: &mut Ui,
    id: egui::Id,
    segments: &[Segment<T>],
    selected: T,
    enabled: bool,
    palette: &theme::Theme,
    take_focus: bool,
    segment_width: f32,
    show_labels: bool,
) -> Option<T> {
    let width = segment_width * segments.len() as f32 + 4.0;
    let (track, _) = ui.allocate_exact_size(vec2(width, SEGMENT_HEIGHT + 4.0), Sense::hover());
    ui.painter().rect_filled(
        track,
        CornerRadius::same(theme::RADIUS_CONTROL + 2),
        fill(palette.surface_muted),
    );
    let inner = track.shrink(2.0);
    let w = inner.width() / segments.len() as f32;
    let mut chosen = None;
    let mut moved = false;
    for (index, segment) in segments.iter().enumerate() {
        let rect = Rect::from_min_size(
            pos2(inner.left() + w * index as f32, inner.top()),
            vec2(w, SEGMENT_HEIGHT),
        );
        let sense = if enabled {
            Sense::click()
        } else {
            Sense::hover()
        };
        let response = ui.interact(rect, id.with(index), sense);
        let is_selected = segment.value == selected;
        response.widget_info(|| {
            egui::WidgetInfo::selected(
                egui::WidgetType::RadioButton,
                enabled,
                is_selected,
                &segment.label,
            )
        });
        if take_focus && is_selected {
            response.request_focus();
        }
        let radius = CornerRadius::same(theme::RADIUS_CONTROL);
        let painter = ui.painter();
        let ink = if !enabled {
            fill(palette.text_muted)
        } else if is_selected {
            fill(palette.action)
        } else {
            fill(palette.text)
        };
        if is_selected {
            painter.rect(
                rect,
                radius,
                fill(palette.surface),
                Stroke::new(1.0_f32, fill(palette.action)),
                egui::StrokeKind::Inside,
            );
        } else if enabled && response.is_pointer_button_down_on() {
            painter.rect_filled(rect, radius, fill(palette.border));
        } else if enabled && response.hovered() {
            painter.rect_filled(rect, radius, fill(palette.surface));
        }
        if show_labels {
            let galley = painter.layout_no_wrap(
                segment.label.clone(),
                FontId::new(13.0, family(FAMILY_SEMIBOLD)),
                ink,
            );
            let icon_w = if segment.icon.is_some() { 22.0 } else { 0.0 };
            let content = icon_w + galley.size().x;
            let mut x = rect.center().x - content / 2.0;
            if let Some(icon) = segment.icon {
                paint_icon(painter, pos2(x + 8.0, rect.center().y), icon, ink);
                x += icon_w;
            }
            painter.galley(
                pos2(x, rect.center().y - galley.size().y / 2.0),
                galley,
                ink,
            );
        } else if let Some(icon) = segment.icon {
            paint_icon(painter, rect.center(), icon, ink);
        }
        focus_ring(ui, &response, fill(palette.focus));
        if enabled && response.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        // Widget focus, not `Response::has_focus` (that also needs the OS window focus,
        // which this window never takes by itself; keys only arrive once it has it).
        if !moved && ui.memory(|m| m.has_focus(response.id)) {
            let mut step = 0i32;
            // ←/→ belong to the segmented control (radio group), not to egui's focus moves.
            ui.memory_mut(|m| {
                m.set_focus_lock_filter(
                    response.id,
                    egui::EventFilter {
                        horizontal_arrows: true,
                        ..Default::default()
                    },
                )
            });
            ui.input_mut(|i| {
                if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowRight) {
                    step = 1;
                } else if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowLeft) {
                    step = -1;
                }
            });
            if step != 0 {
                moved = true;
                let next = (index as i32 + step).rem_euclid(segments.len() as i32) as usize;
                chosen = Some(segments[next].value);
                ui.memory_mut(|m| m.request_focus(id.with(next)));
            }
        }
        if response.clicked() {
            chosen = Some(segment.value);
        }
        response.on_hover_text(&segment.tooltip);
    }
    chosen.filter(|c| *c != selected)
}

/// Selectable list row (radio semantics): indicator, title, subtitle and optional badge.
#[allow(clippy::too_many_arguments)]
fn choice_row(
    ui: &mut Ui,
    id: egui::Id,
    icon: Icon,
    title: &str,
    subtitle: &str,
    badge: Option<&str>,
    selected: bool,
    palette: &theme::Theme,
) -> Response {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), Sense::hover());
    let response = ui.interact(rect, id, Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::RadioButton, true, selected, title)
    });
    let radius = CornerRadius::same(theme::RADIUS_CONTROL);
    let painter = ui.painter();
    if selected {
        painter.rect(
            rect,
            radius,
            fill(palette.surface),
            Stroke::new(1.0_f32, fill(palette.action)),
            egui::StrokeKind::Inside,
        );
    } else if response.is_pointer_button_down_on() {
        painter.rect_filled(rect, radius, fill(palette.border));
    } else if response.hovered() {
        painter.rect_filled(rect, radius, fill(palette.surface_muted));
    }
    let ink = if selected {
        fill(palette.action)
    } else {
        fill(palette.text)
    };
    paint_icon(
        painter,
        pos2(rect.left() + 20.0, rect.center().y),
        icon,
        ink,
    );
    let x = rect.left() + 40.0;
    painter.text(
        pos2(x, rect.top() + 7.0),
        egui::Align2::LEFT_TOP,
        title,
        FontId::new(13.0, family(FAMILY_SEMIBOLD)),
        fill(palette.text),
    );
    painter.text(
        pos2(x, rect.top() + 25.0),
        egui::Align2::LEFT_TOP,
        subtitle,
        FontId::new(11.0, family(FAMILY_REGULAR)),
        fill(palette.text_muted),
    );
    let mut right = rect.right() - 12.0;
    if selected {
        paint_icon(
            painter,
            pos2(right - 8.0, rect.center().y),
            Icon::Check,
            fill(palette.action),
        );
        right -= 24.0;
    }
    if let Some(badge) = badge {
        let galley = painter.layout_no_wrap(
            badge.to_owned(),
            FontId::new(11.0, family(FAMILY_SEMIBOLD)),
            fill(palette.text),
        );
        let chip = Rect::from_min_size(
            pos2(right - galley.size().x - 12.0, rect.center().y - 10.0),
            vec2(galley.size().x + 12.0, 20.0),
        );
        painter.rect(
            chip,
            CornerRadius::same(10),
            fill(palette.surface_muted),
            Stroke::new(1.0_f32, fill(palette.border)),
            egui::StrokeKind::Inside,
        );
        painter.galley(
            chip.min + vec2(6.0, 10.0 - galley.size().y / 2.0),
            galley,
            fill(palette.text),
        );
    }
    focus_ring(ui, &response, fill(palette.focus));
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    response
}

/// On/off switch (checkbox semantics) in a 44 × 32 target; `label` is its accessible name.
pub(crate) fn switch(
    ui: &mut Ui,
    id: egui::Id,
    label: &str,
    on: bool,
    palette: &theme::Theme,
) -> Response {
    let (rect, _) = ui.allocate_exact_size(vec2(44.0, 32.0), Sense::hover());
    let response = ui.interact(rect, id, Sense::click());
    response
        .widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, on, label));
    let painter = ui.painter();
    let track = Rect::from_center_size(rect.center(), vec2(36.0, 20.0));
    painter.rect(
        track,
        CornerRadius::same(10),
        if on {
            fill(palette.action)
        } else {
            fill(palette.surface_muted)
        },
        Stroke::new(
            1.0_f32,
            if on {
                fill(palette.action)
            } else {
                fill(palette.text_muted)
            },
        ),
        egui::StrokeKind::Inside,
    );
    let knob_x = if on {
        track.right() - 10.0
    } else {
        track.left() + 10.0
    };
    painter.circle_filled(
        pos2(knob_x, track.center().y),
        7.0,
        if on {
            fill(palette.on_action)
        } else {
            fill(palette.text_muted)
        },
    );
    focus_ring(ui, &response, fill(palette.focus));
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    response
}

/// Keycap chips (`Ctrl` `J`), laid out left to right; returns their total width when
/// `paint` is false (measuring pass).
fn keycaps(ui: &Ui, origin: egui::Pos2, keys: &[&str], palette: &theme::Theme, paint: bool) -> f32 {
    let mut x = origin.x;
    for key in keys {
        let galley = ui.painter().layout_no_wrap(
            (*key).to_owned(),
            FontId::new(11.0, FontFamily::Monospace),
            fill(palette.text),
        );
        let cap = Rect::from_min_size(
            pos2(x, origin.y - 11.0),
            vec2((galley.size().x + 12.0).max(22.0), 22.0),
        );
        if paint {
            ui.painter().rect(
                cap,
                CornerRadius::same(4),
                fill(palette.surface),
                Stroke::new(1.0_f32, fill(palette.border)),
                egui::StrokeKind::Inside,
            );
            // Bottom edge a shade heavier: reads as a key, still flat.
            ui.painter().line_segment(
                [
                    cap.left_bottom() + vec2(2.0, -0.5),
                    cap.right_bottom() + vec2(-2.0, -0.5),
                ],
                Stroke::new(1.0_f32, fill(palette.text_muted)),
            );
            ui.painter().galley(
                pos2(
                    cap.center().x - galley.size().x / 2.0,
                    cap.center().y - galley.size().y / 2.0,
                ),
                galley,
                fill(palette.text),
            );
        }
        x = cap.right() + 4.0;
    }
    x - origin.x - 4.0
}

/// One navigation item: line icon + label; the selected one has a muted filled
/// background and a bolder label. Icon-only items show the label as tooltip.
fn nav_item(
    ui: &mut Ui,
    id: egui::Id,
    icon: Icon,
    label: &str,
    selected: bool,
    icon_only: bool,
    palette: &theme::Theme,
) -> Response {
    let (rect, _) =
        ui.allocate_exact_size(vec2(ui.available_width(), NAV_ITEM_HEIGHT), Sense::hover());
    let response = ui.interact(rect, id, Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, selected, label)
    });
    let radius = CornerRadius::same(theme::RADIUS_CONTROL);
    let painter = ui.painter();
    if selected {
        painter.rect_filled(rect, radius, fill(palette.surface_muted));
    } else if response.is_pointer_button_down_on() {
        painter.rect_filled(rect, radius, fill(palette.border));
    } else if response.hovered() {
        painter.rect_filled(rect, radius, fill(palette.background));
    }
    let ink = fill(palette.text);
    if icon_only {
        paint_icon(painter, rect.center(), icon, ink);
    } else {
        paint_icon(
            painter,
            pos2(rect.left() + 18.0, rect.center().y),
            icon,
            ink,
        );
        let font = FontId::new(
            14.0,
            family(if selected {
                FAMILY_SEMIBOLD
            } else {
                FAMILY_REGULAR
            }),
        );
        let galley = elided(ui, label, font, ink, rect.width() - 40.0);
        ui.painter().galley(
            pos2(rect.left() + 38.0, rect.center().y - galley.size().y / 2.0),
            galley,
            ink,
        );
    }
    focus_ring(ui, &response, fill(palette.focus));
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if icon_only {
        response.on_hover_text(label)
    } else {
        response
    }
}

pub(crate) fn veil(color: Color32) -> Color32 {
    Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 210)
}

impl Viewer {
    /// Gear button of the header; opens the settings modal. Esc returns the focus here.
    pub(crate) fn settings_button(&mut self, ui: &mut Ui, locale: Locale) {
        let bar = theme::SIGNATURE_BAR;
        let (rect, _) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::hover());
        if self.view.prefs_open {
            ui.painter().rect_filled(
                rect,
                CornerRadius::same(theme::RADIUS_CONTROL),
                fill(bar.chip_fill),
            );
        }
        let response = icon_button(
            ui,
            rect,
            ui.id().with("settings"),
            Icon::Gear,
            tr(locale, Key::Settings),
            fill(bar.text),
            fill(bar.chip_fill),
            fill(bar.control_border),
        );
        if self.view.prefs_focus_gear {
            self.view.prefs_focus_gear = false;
            response.request_focus();
        }
        let mut just_opened = false;
        if response.clicked() {
            self.view.prefs_open = !self.view.prefs_open;
            just_opened = self.view.prefs_open;
        }
        if let Some(open) = self.view.prefs_request.take() {
            just_opened = open && !self.view.prefs_open;
            self.view.prefs_open = open;
        }
        if !self.view.prefs_open || just_opened {
            self.view.prefs_rect = None;
        }
        if just_opened {
            // Keyboard users land on the first control; pointer users keep their focus.
            self.view.prefs_focus_first =
                response.has_focus() || std::mem::take(&mut self.view.prefs_keyboard);
        }
    }

    /// Draws the settings modal while it is open. Call once per frame after the panels
    /// and before the About modal (which stacks over it).
    pub(crate) fn settings_modal(&mut self, ctx: &egui::Context, locale: Locale) {
        if !self.view.prefs_open {
            self.view.prefs_rect = None;
            self.view.prefs_focus_in_panel = false;
            self.view.prefs_search_focused = false;
            return;
        }
        let palette = crate::active_palette(ctx);
        let screen = ctx.content_rect();
        let (width, height) = nav::modal_size(screen.width(), screen.height());
        let visible = nav::visible(locale, &self.view.prefs_search);
        if let Some(section) = nav::reselect(self.view.prefs_section, &visible) {
            self.view.prefs_section = section;
        }
        // Esc: clears the search first (focus stays in the field), otherwise closes. egui
        // already dropped the focus when Esc arrived, so the field's focus is last frame's.
        let mut close = false;
        if !self.view.about_open
            && !self.brands.captures_escape(ctx)
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            if self.view.prefs_search_focused && !self.view.prefs_search.is_empty() {
                self.view.prefs_search.clear();
                ctx.memory_mut(|m| m.request_focus(egui::Id::new(SEARCH_ID)));
            } else {
                close = true;
            }
        }
        let modal = egui::Modal::new(egui::Id::new("nautaz-settings"))
            .backdrop_color(veil(fill(palette.background)))
            .frame(
                egui::Frame::new()
                    .fill(fill(palette.surface))
                    .stroke(Stroke::new(1.0_f32, fill(palette.border)))
                    .corner_radius(CornerRadius::same(theme::RADIUS_PANEL)),
            )
            .show(ctx, |ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
                self.settings_layout(ctx, ui, rect, locale, &palette, &visible)
            });
        let rect = modal.response.rect;
        self.view.prefs_rect = Some(rect);
        // Whether the keyboard focus is on one of the modal's controls (`ui.view`).
        self.view.prefs_focus_in_panel = ctx
            .memory(|m| m.focused())
            .and_then(|id| ctx.read_response(id))
            .is_some_and(|r| rect.contains_rect(r.rect));
        self.view.prefs_search_focused = ctx.memory(|m| m.has_focus(egui::Id::new(SEARCH_ID)));
        if modal.inner || modal.backdrop_response.clicked() || close {
            self.view.prefs_open = false;
            self.view.prefs_focus_gear = true;
        }
    }

    /// Header, navigation and content inside the modal's `rect`. Returns `true` when the
    /// close button was pressed. Widgets are created in Tab order (search, navigation,
    /// content, close), so the close button is drawn last although it sits at the top.
    fn settings_layout(
        &mut self,
        ctx: &egui::Context,
        ui: &mut Ui,
        rect: Rect,
        locale: Locale,
        palette: &theme::Theme,
        visible: &[Section],
    ) -> bool {
        let header = Rect::from_min_size(rect.min, vec2(rect.width(), HEADER_HEIGHT));
        ui.painter().text(
            pos2(header.left() + CONTENT_PAD, header.center().y),
            egui::Align2::LEFT_CENTER,
            tr(locale, Key::PrefsTitle),
            FontId::new(18.0, family(FAMILY_BOLD)),
            fill(palette.text),
        );
        let border = fill(palette.border);
        ui.painter().line_segment(
            [
                pos2(rect.left(), header.bottom() - 0.5),
                pos2(rect.right(), header.bottom() - 0.5),
            ],
            Stroke::new(1.0_f32, border),
        );
        let body = Rect::from_min_max(pos2(rect.left(), header.bottom()), rect.max);
        let icon_only = nav::icon_only(rect.width());
        let nav_rect =
            Rect::from_min_size(body.min, vec2(nav::nav_width(rect.width()), body.height()));
        ui.painter().line_segment(
            [
                pos2(nav_rect.right() - 0.5, body.top()),
                pos2(nav_rect.right() - 0.5, body.bottom()),
            ],
            Stroke::new(1.0_f32, border),
        );
        let mut nav_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(nav_rect.shrink(8.0))
                .layout(egui::Layout::top_down(egui::Align::Min))
                .id_salt("settings-nav"),
        );
        self.settings_nav(&mut nav_ui, locale, palette, visible, icon_only);
        let content_rect = Rect::from_min_max(pos2(nav_rect.right(), body.top()), body.max);
        let mut content_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(content_rect)
                .layout(egui::Layout::top_down(egui::Align::Min))
                .id_salt("settings-content"),
        );
        content_ui.set_clip_rect(content_rect.shrink(1.0));
        let section = self.view.prefs_section;
        egui::ScrollArea::vertical()
            .id_salt(("settings-scroll", section.id()))
            .auto_shrink([false, false])
            .show(&mut content_ui, |ui| {
                egui::Frame::new()
                    .inner_margin(egui::Margin {
                        left: CONTENT_PAD as i8,
                        right: CONTENT_PAD as i8,
                        top: 20,
                        bottom: 24,
                    })
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.spacing_mut().item_spacing = vec2(8.0, 4.0);
                        ui.label(
                            egui::RichText::new(tr(locale, section.title_key()))
                                .size(20.0)
                                .family(family(FAMILY_BOLD))
                                .color(fill(palette.text)),
                        );
                        ui.add_space(4.0);
                        self.settings_section(ctx, ui, section, locale, palette);
                    });
            });
        // Nothing focusable in the section (or still loading): focus its nav item.
        if std::mem::take(&mut self.view.prefs_focus_first) {
            self.view.prefs_focus_nav = true;
        }
        let close_rect = Rect::from_center_size(
            pos2(header.right() - 12.0 - 16.0, header.center().y),
            vec2(32.0, 32.0),
        );
        icon_button(
            ui,
            close_rect,
            egui::Id::new("nautaz-settings-close"),
            Icon::Close,
            tr(locale, Key::PrefsClose),
            fill(palette.text),
            fill(palette.surface_muted),
            fill(palette.focus),
        )
        .clicked()
    }

    fn settings_nav(
        &mut self,
        ui: &mut Ui,
        locale: Locale,
        palette: &theme::Theme,
        visible: &[Section],
        icon_only: bool,
    ) {
        ui.spacing_mut().item_spacing = vec2(0.0, 2.0);
        let full = ui.max_rect();
        if !icon_only {
            ui.add_space(4.0);
            let field = egui::TextEdit::singleline(&mut self.view.prefs_search)
                .id(egui::Id::new(SEARCH_ID))
                .hint_text(tr(locale, Key::SettingsSearch))
                .desired_width(f32::INFINITY)
                .margin(egui::Margin {
                    left: 30,
                    right: 8,
                    top: 7,
                    bottom: 7,
                });
            let response = ui.add(field);
            let label = tr(locale, Key::SettingsSearchLabel);
            let text = self.view.prefs_search.clone();
            response.widget_info(|| {
                egui::WidgetInfo::text_edit(true, String::new(), text.clone(), label)
            });
            paint_icon(
                ui.painter(),
                pos2(response.rect.left() + 16.0, response.rect.center().y),
                Icon::Search,
                fill(palette.text_muted),
            );
            ui.add_space(8.0);
        }
        // Bottom block: About and, with labels and room for every item, the version and
        // the descriptor (a short window keeps only About).
        let groups = visible
            .windows(2)
            .filter(|w| w[0].group() != w[1].group())
            .count();
        let list_needed = visible.len() as f32 * (NAV_ITEM_HEIGHT + 2.0) + groups as f32 * 12.0;
        let with_text = !icon_only && ui.available_height() - 104.0 >= list_needed;
        let bottom_height = if with_text { 104.0 } else { 40.0 };
        let list_height = (ui.available_height() - bottom_height).max(NAV_ITEM_HEIGHT);
        let mut chosen = None;
        egui::ScrollArea::vertical()
            .id_salt("settings-nav-scroll")
            .max_height(list_height)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = vec2(0.0, 2.0);
                if visible.is_empty() {
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.add_space(10.0);
                        note(ui, tr(locale, Key::SettingsNoResults), palette);
                    });
                }
                let mut group = None;
                for (index, section) in visible.iter().copied().enumerate() {
                    if group.is_some_and(|g| g != section.group()) {
                        ui.add_space(4.0);
                        row_divider(ui, palette);
                        ui.add_space(4.0);
                    }
                    group = Some(section.group());
                    let selected = section == self.view.prefs_section;
                    let response = nav_item(
                        ui,
                        egui::Id::new(("nautaz-settings-nav", section.id())),
                        section_icon(section),
                        tr(locale, section.title_key()),
                        selected,
                        icon_only,
                        palette,
                    );
                    if selected && std::mem::take(&mut self.view.prefs_focus_nav) {
                        response.request_focus();
                    }
                    if ui.memory(|m| m.has_focus(response.id)) {
                        // ↑/↓ move between the sections instead of egui's spatial focus.
                        ui.memory_mut(|m| {
                            m.set_focus_lock_filter(
                                response.id,
                                egui::EventFilter {
                                    vertical_arrows: true,
                                    ..Default::default()
                                },
                            )
                        });
                        let delta = ui.input_mut(|i| {
                            if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown) {
                                1
                            } else if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp) {
                                -1
                            } else {
                                0
                            }
                        });
                        if delta != 0
                            && let Some(next) = visible
                                .get((index as i32 + delta).clamp(0, visible.len() as i32 - 1)
                                    as usize)
                        {
                            chosen = Some(*next);
                            ui.memory_mut(|m| {
                                m.request_focus(egui::Id::new(("nautaz-settings-nav", next.id())))
                            });
                        }
                    }
                    if response.clicked() {
                        chosen = Some(section);
                        // A pointer click also gives the item the focus (↑/↓ continue).
                        response.request_focus();
                    }
                }
            });
        if let Some(section) = chosen {
            self.view.prefs_section = section;
        }
        let mut bottom = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(Rect::from_min_max(
                    pos2(full.left(), full.bottom() - bottom_height),
                    full.max,
                ))
                .layout(egui::Layout::top_down(egui::Align::Min))
                .id_salt("settings-nav-bottom"),
        );
        bottom.spacing_mut().item_spacing = vec2(0.0, 2.0);
        row_divider(&mut bottom, palette);
        bottom.add_space(4.0);
        let about = nav_item(
            &mut bottom,
            egui::Id::new("nautaz-settings-about"),
            Icon::Info,
            tr(locale, Key::SettingsNavAbout),
            false,
            icon_only,
            palette,
        );
        if std::mem::take(&mut self.view.prefs_focus_about) {
            about.request_focus();
        }
        if about.clicked() {
            self.open_about(about.has_focus());
        }
        if with_text {
            bottom.add_space(6.0);
            bottom.horizontal(|ui| {
                ui.add_space(10.0);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.label(
                        egui::RichText::new(format!("Nautaz Browser {}", version()))
                            .size(12.0)
                            .family(family(FAMILY_SEMIBOLD))
                            .color(fill(palette.text_muted)),
                    );
                    note(ui, tr(locale, Key::Descriptor), palette);
                });
            });
        }
    }

    fn settings_section(
        &mut self,
        ctx: &egui::Context,
        ui: &mut Ui,
        section: Section,
        locale: Locale,
        palette: &theme::Theme,
    ) {
        match section {
            Section::Appearance => self.appearance_section(ctx, ui, locale, palette),
            Section::Window => self.window_section(ctx, ui, locale, palette),
            Section::Viewports => self.viewports_section(ui, locale, palette),
            Section::Engines => self.engines_section(ui, locale, palette),
            Section::Updates => self.updates_section(ui, locale, palette),
            Section::Agents => self.agents_section(ui, locale, palette),
            Section::AgentGlow => self.agent_glow_section(ui, locale, palette),
            Section::Profiles => self.profiles_section(ui, locale, palette),
            Section::Sessions => self.sessions_section(ui, locale, palette),
            Section::Credentials => self.credentials_section(ui, locale, palette),
            Section::Recordings => self.recording_rows(ui, locale, palette),
            Section::Data => {
                subheading(ui, tr(locale, Key::ArtifactsDataHeading), palette);
                self.data_dir_rows(ui, locale, palette);
                subheading(ui, tr(locale, Key::UploadsSection), palette);
                self.upload_limit_rows(ui, locale, palette);
            }
            Section::Reports => self.reports_section(ui, locale, palette),
            Section::Shortcuts => shortcuts_section(ui, locale, palette),
        }
    }

    /// Gives the keyboard focus to `response` when the modal opened from the keyboard
    /// and no control of the section took it yet.
    pub(crate) fn claim_first_focus(&mut self, response: &Response) {
        if std::mem::take(&mut self.view.prefs_focus_first) {
            response.request_focus();
        }
    }

    fn appearance_section(
        &mut self,
        ctx: &egui::Context,
        ui: &mut Ui,
        locale: Locale,
        palette: &theme::Theme,
    ) {
        let forced = self.prefs.theme_forced();
        let saved = self.prefs.settings().theme;
        let segments: Vec<Segment<ThemePref>> = [
            (ThemePref::System, Icon::Monitor),
            (ThemePref::Light, Icon::Sun),
            (ThemePref::Dark, Icon::Moon),
        ]
        .into_iter()
        .map(|(value, icon)| Segment {
            value,
            icon: Some(icon),
            label: tr(locale, value.label_key()).to_owned(),
            tooltip: tr_n(
                locale,
                Key::PrefsThemeTooltip,
                tr(locale, value.label_key()),
            ),
        })
        .collect();
        let description = if forced {
            tr_n(
                locale,
                Key::ThemeForcedTooltip,
                tr(locale, self.prefs.theme().label_key()),
            )
        } else {
            tr(locale, Key::SettingsThemeHint).to_owned()
        };
        let take_focus = std::mem::take(&mut self.view.prefs_focus_first);
        let mut theme_choice = None;
        setting_row(
            ui,
            tr(locale, Key::SettingsTheme),
            Some(&description),
            vec2(3.0 * 44.0 + 4.0, SEGMENT_HEIGHT + 4.0),
            palette,
            |ui| {
                theme_choice = segmented(
                    ui,
                    egui::Id::new("nautaz-settings-theme"),
                    &segments,
                    saved,
                    !forced,
                    palette,
                    take_focus,
                    44.0,
                    false,
                );
            },
        );
        if let Some(theme) = theme_choice {
            self.set_theme(ctx, theme);
        }
        row_divider(ui, palette);
        let saved = self.prefs.settings().locale;
        let system = self.prefs.system_locale();
        let segments: Vec<Segment<LocalePref>> = LocalePref::OPTIONS
            .into_iter()
            .map(|value| Segment {
                value,
                icon: None,
                label: value.short_label(locale),
                tooltip: value.tooltip(locale, system),
            })
            .collect();
        let mut locale_choice = None;
        setting_row(
            ui,
            tr(locale, Key::SettingsLanguage),
            Some(tr(locale, Key::SettingsLanguageHint)),
            vec2(3.0 * 60.0 + 4.0, SEGMENT_HEIGHT + 4.0),
            palette,
            |ui| {
                locale_choice = segmented(
                    ui,
                    egui::Id::new("nautaz-settings-locale"),
                    &segments,
                    saved,
                    true,
                    palette,
                    false,
                    60.0,
                    true,
                );
            },
        );
        if let Some(choice) = locale_choice {
            self.set_locale(choice);
        }
    }

    fn window_section(
        &mut self,
        ctx: &egui::Context,
        ui: &mut Ui,
        locale: Locale,
        palette: &theme::Theme,
    ) {
        // Spec 013: where the next launch opens; «Mover ahora» moves it now (X11 only).
        if self.monitor_available() {
            self.monitor_rows(ctx, ui, locale, palette);
            ui.add_space(8.0);
            row_divider(ui, palette);
        }
        let mut workspace = self.prefs.settings().workspace;
        let segments: Vec<Segment<DistributionPref>> = [
            (DistributionPref::Auto, Key::DistributionAuto),
            (DistributionPref::Grid, Key::DistributionGrid),
            (DistributionPref::Mixed, Key::DistributionMixed),
        ]
        .into_iter()
        .map(|(value, key)| Segment {
            value,
            icon: None,
            label: tr(locale, key).to_owned(),
            tooltip: tr(locale, Key::DistributionTooltip).to_owned(),
        })
        .collect();
        let take_focus = std::mem::take(&mut self.view.prefs_focus_first);
        let mut changed = false;
        let mut choice = None;
        setting_row(
            ui,
            tr(locale, Key::Distribution),
            Some(tr(locale, Key::SettingsDistributionHint)),
            vec2(3.0 * 96.0 + 4.0, SEGMENT_HEIGHT + 4.0),
            palette,
            |ui| {
                choice = segmented(
                    ui,
                    egui::Id::new("nautaz-settings-distribution"),
                    &segments,
                    workspace.distribution,
                    true,
                    palette,
                    take_focus,
                    96.0,
                    true,
                );
            },
        );
        if let Some(choice) = choice {
            workspace.distribution = choice;
            changed = true;
        }
        row_divider(ui, palette);
        let mut toggled = false;
        let label = tr(locale, Key::PrefsSidebarCollapsed);
        setting_row(
            ui,
            label,
            Some(tr(locale, Key::SettingsSidebarHint)),
            vec2(44.0, 32.0),
            palette,
            |ui| {
                toggled = switch(
                    ui,
                    egui::Id::new("nautaz-settings-sidebar"),
                    label,
                    workspace.sidebar_collapsed,
                    palette,
                )
                .clicked();
            },
        );
        if toggled {
            workspace.sidebar_collapsed = !workspace.sidebar_collapsed;
            changed = true;
        }
        if changed && let Err(e) = self.prefs.set_workspace(workspace) {
            eprintln!("nautaz desktop: warning: cannot save preferences: {e}");
        }
    }

    fn sessions_section(&mut self, ui: &mut Ui, locale: Locale, palette: &theme::Theme) {
        // Spec 018: default browser profile of cookie imports (`cookies setDefault`).
        setting_row(
            ui,
            tr(locale, Key::PrefsCookieDefault),
            Some(tr(locale, Key::SettingsCookieHint)),
            vec2(0.0, 0.0),
            palette,
            |_| {},
        );
        if self.engine_missing_note(ui, locale, palette) {
            return;
        }
        let mut take_focus = std::mem::take(&mut self.view.prefs_focus_first);
        let mut row = |ui: &mut Ui, id: egui::Id, title: &str, subtitle: &str, selected: bool| {
            let response = choice_row(
                ui,
                id,
                Icon::Globe,
                title,
                subtitle,
                None,
                selected,
                palette,
            );
            if std::mem::take(&mut take_focus) {
                response.request_focus();
            }
            response.clicked()
        };
        self.session_default_rows(ui, locale, palette, &mut row);
    }

    fn monitor_rows(
        &mut self,
        ctx: &egui::Context,
        ui: &mut Ui,
        locale: Locale,
        palette: &theme::Theme,
    ) {
        let mut hint = tr(locale, Key::PrefsNextLaunch).to_owned();
        let by = match self.launch.source {
            Source::Flag => Some(monitor::FLAG),
            Source::Env => Some(monitor::ENV),
            Source::Saved | Source::Default => None,
        };
        if let Some(by) = by {
            hint = format!("{hint} {}", tr_n(locale, Key::MonitorOverride, by));
        }
        let move_label = tr(locale, Key::PrefsMoveNow);
        let move_width = ui
            .painter()
            .layout_no_wrap(
                move_label.to_owned(),
                FontId::new(13.0, family(FAMILY_SEMIBOLD)),
                fill(palette.text),
            )
            .size()
            .x
            + 42.0;
        let mut move_now = false;
        setting_row(
            ui,
            tr(locale, Key::MonitorMenuTitle),
            Some(&hint),
            vec2(move_width, 28.0),
            palette,
            |ui| {
                move_now = tool_button(
                    ui,
                    Some(Icon::Monitor),
                    move_label,
                    false,
                    true,
                    tr(locale, Key::PrefsMoveNowTooltip),
                    palette,
                    false,
                )
                .on_hover_text(crate::monitor_ui::tooltip(locale, &self.launch))
                .clicked();
            },
        );
        let saved = self.prefs.settings().monitor.clone();
        let mut options: Vec<(MonitorPref, Icon, String, String, Option<String>)> = vec![(
            MonitorPref::Cursor,
            Icon::Pointer,
            tr(locale, Key::MonitorCursor).to_owned(),
            tr(locale, Key::PrefsCursorHint).to_owned(),
            None,
        )];
        for m in &self.launch.monitors {
            options.push((
                MonitorPref::Named(m.name.clone()),
                Icon::Monitor,
                m.name.clone(),
                format!("{} × {}", m.width, m.height),
                m.primary
                    .then(|| tr(locale, Key::PrefsPrimaryBadge).to_owned()),
            ));
        }
        if !options.iter().any(|(pref, ..)| *pref == saved) {
            let name = crate::monitor_ui::pref_name(locale, &saved, &self.launch.monitors);
            options.push((saved.clone(), Icon::Monitor, name, String::new(), None));
        }
        let mut chosen = None;
        for (index, (pref, icon, title, subtitle, badge)) in options.into_iter().enumerate() {
            let response = choice_row(
                ui,
                egui::Id::new(("nautaz-settings-monitor", index)),
                icon,
                &title,
                &subtitle,
                badge.as_deref(),
                pref == saved,
                palette,
            );
            if pref == saved {
                self.claim_first_focus(&response);
            }
            if response.clicked() {
                chosen = Some(pref);
            }
        }
        if let Some(pref) = chosen.filter(|p| *p != saved) {
            self.set_monitor(ctx, pref, false);
        }
        if move_now {
            let saved = self.prefs.settings().monitor.clone();
            self.set_monitor(ctx, saved, true);
        }
    }
}

/// «Atajos de teclado»: what each shortcut does, keycaps on the right.
fn shortcuts_section(ui: &mut Ui, locale: Locale, palette: &theme::Theme) {
    let shortcuts: [(&[&str], Key); 8] = [
        (&["Ctrl", "J"], Key::ShortcutInspector),
        (&["Ctrl", "1–6"], Key::ShortcutTabs),
        (&["Ctrl", "B"], Key::ShortcutSidebar),
        (&["Ctrl", "Shift", "F"], Key::ShortcutFocus),
        (&["Esc"], Key::ShortcutEscape),
        (&["Alt", "↑", "↓"], Key::ShortcutSpaces),
        (&["Tab"], Key::ShortcutTab),
        (&["←", "→"], Key::ShortcutArrows),
    ];
    for (index, (keys, key)) in shortcuts.into_iter().enumerate() {
        if index > 0 {
            row_divider(ui, palette);
        }
        let width = keycaps(ui, pos2(0.0, 0.0), keys, palette, false);
        setting_row(
            ui,
            tr(locale, key),
            None,
            vec2(width, 24.0),
            palette,
            |ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(width, 24.0), Sense::hover());
                keycaps(ui, rect.left_center(), keys, palette, true);
            },
        );
    }
    row_divider(ui, palette);
    ui.add_space(8.0);
    note(ui, tr(locale, Key::ShortcutPages), palette);
}
