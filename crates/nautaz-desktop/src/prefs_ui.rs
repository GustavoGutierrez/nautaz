//! Spec 014: preferences panel anchored to the gear button of the header.
//!
//! Same functions and persistence as the spec 012/013 menu (`desktop.json` through
//! `Prefs`, the `ui.settings` hook untouched): theme, language, the monitor to open on,
//! the workspace view and the keyboard shortcuts. Flat surfaces (surface + border tokens,
//! brand radius), 8 px grid, ≥ 32 px targets, visible focus, Esc / click outside to close
//! and full keyboard use (Tab moves, arrows change a segmented choice).

use crate::i18n::{Key, Locale, tr, tr_n};
use crate::monitor::{self, MonitorPref, Source};
use crate::settings::{LocalePref, ThemePref};
use crate::shell::{Icon, focus_ring, icon_button, paint_icon, tool_button};
use crate::workspace::DistributionPref;
use crate::{FAMILY_BOLD, FAMILY_REGULAR, FAMILY_SEMIBOLD, Viewer, family, fill};
use eframe::egui::{
    self, CornerRadius, FontFamily, FontId, Rect, Response, Sense, Stroke, Ui, pos2, vec2,
};
use nautaz_theme::{self as theme, density};
use std::sync::OnceLock;

pub const PANEL_WIDTH: f32 = 368.0;
const SEGMENT_HEIGHT: f32 = 32.0;
const ROW_HEIGHT: f32 = 44.0;
const GRID: f32 = 8.0;

static VERSION: OnceLock<&'static str> = OnceLock::new();

/// The application version shown in the footer (set once by the binary).
pub fn set_version(version: &'static str) {
    let _ = VERSION.set(version);
}

pub(crate) fn version() -> &'static str {
    VERSION.get().copied().unwrap_or(env!("CARGO_PKG_VERSION"))
}

fn section_label(ui: &mut Ui, text: &str, palette: &theme::Theme) {
    ui.add_space(GRID);
    let galley = ui.painter().layout_no_wrap(
        text.to_uppercase(),
        FontId::new(11.0, family(FAMILY_SEMIBOLD)),
        fill(palette.text_muted),
    );
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 16.0), Sense::hover());
    ui.painter().galley(
        pos2(rect.left(), rect.center().y - galley.size().y / 2.0),
        galley,
        fill(palette.text_muted),
    );
    ui.add_space(GRID / 2.0);
}

fn note(ui: &mut Ui, text: &str, palette: &theme::Theme) {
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

/// One option of a segmented control.
struct Segment<T> {
    value: T,
    icon: Option<Icon>,
    label: String,
    tooltip: String,
}

/// Segmented control: a muted track with equal segments; the selected one is a raised
/// surface with the action border and text. Left/Right move the choice while focused.
fn segmented<T: Copy + PartialEq>(
    ui: &mut Ui,
    id: egui::Id,
    segments: &[Segment<T>],
    selected: T,
    enabled: bool,
    palette: &theme::Theme,
    take_focus: bool,
) -> Option<T> {
    let width = ui.available_width();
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

/// On/off switch row (checkbox semantics), 40 px tall.
fn switch_row(ui: &mut Ui, id: egui::Id, label: &str, on: bool, palette: &theme::Theme) -> bool {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::hover());
    let response = ui.interact(rect, id, Sense::click());
    response
        .widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, on, label));
    let painter = ui.painter();
    if response.hovered() {
        painter.rect_filled(
            rect,
            CornerRadius::same(theme::RADIUS_CONTROL),
            fill(palette.surface_muted),
        );
    }
    painter.text(
        pos2(rect.left() + 8.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        FontId::new(13.0, family(FAMILY_SEMIBOLD)),
        fill(palette.text),
    );
    let track =
        Rect::from_center_size(pos2(rect.right() - 28.0, rect.center().y), vec2(36.0, 20.0));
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
    let toggled = response.clicked();
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    toggled
}

/// Keycap chips (`Ctrl` `J`) followed by what the shortcut does.
fn shortcut_row(ui: &mut Ui, keys: &[&str], text: &str, palette: &theme::Theme) {
    ui.horizontal(|ui| {
        ui.set_min_height(28.0);
        ui.spacing_mut().item_spacing.x = 4.0;
        let (slot, _) = ui.allocate_exact_size(vec2(148.0, 24.0), Sense::hover());
        let mut x = slot.left();
        for key in keys {
            let galley = ui.painter().layout_no_wrap(
                (*key).to_owned(),
                FontId::new(11.0, FontFamily::Monospace),
                fill(palette.text),
            );
            let cap = Rect::from_min_size(
                pos2(x, slot.center().y - 11.0),
                vec2((galley.size().x + 12.0).max(22.0), 22.0),
            );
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
            x = cap.right() + 4.0;
        }
        ui.add(
            egui::Label::new(
                egui::RichText::new(text)
                    .size(12.0)
                    .family(family(FAMILY_REGULAR))
                    .color(fill(palette.text)),
            )
            .wrap(),
        );
    });
}

impl Viewer {
    /// Gear button of the header; toggles the panel. Esc returns the focus here.
    pub(crate) fn settings_button(&mut self, ctx: &egui::Context, ui: &mut Ui, locale: Locale) {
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
        if self.view.prefs_open {
            // Keyboard users land on the first control; pointer users keep their focus.
            let by_keyboard = just_opened
                && (response.has_focus() || std::mem::take(&mut self.view.prefs_keyboard));
            self.prefs_panel(ctx, rect, locale, by_keyboard);
        }
    }

    fn prefs_panel(&mut self, ctx: &egui::Context, anchor: Rect, locale: Locale, take_focus: bool) {
        let screen = ctx.content_rect();
        let left = (anchor.right() + 4.0 - PANEL_WIDTH)
            .clamp(GRID, (screen.right() - PANEL_WIDTH - GRID).max(GRID));
        let top = density::HEADER_HEIGHT + 4.0;
        let max_height = (screen.bottom() - top - GRID).max(160.0);
        let dark = ctx.style().visuals.dark_mode;
        let palette = if dark { theme::DARK } else { theme::LIGHT };
        let area = egui::Area::new(egui::Id::new("nautaz-prefs-panel"))
            .order(egui::Order::Foreground)
            .fixed_pos(pos2(left, top))
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(fill(palette.surface))
                    .stroke(Stroke::new(1.0_f32, fill(palette.border)))
                    .corner_radius(CornerRadius::same(theme::RADIUS_PANEL))
                    .inner_margin(egui::Margin::same(16))
                    .show(ui, |ui| {
                        ui.set_width(PANEL_WIDTH - 32.0);
                        ui.spacing_mut().item_spacing = vec2(GRID, GRID / 2.0);
                        self.prefs_title(ui, locale, &palette);
                        // Title (~48) + footer (~72) + margins (32): the body scrolls inside
                        // the window instead of pushing the panel over the header.
                        egui::ScrollArea::vertical()
                            .id_salt("prefs-scroll")
                            .max_height((max_height - 152.0).max(96.0))
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                self.prefs_body(ctx, ui, locale, &palette, take_focus)
                            });
                        self.prefs_footer(ui, locale, &palette);
                    });
            });
        let panel = area.response.rect;
        // Whether the keyboard focus is on one of the panel's controls (`ui.view`).
        self.view.prefs_focus_in_panel = ctx
            .memory(|m| m.focused())
            .and_then(|id| ctx.read_response(id))
            .is_some_and(|r| panel.contains_rect(r.rect));
        // Click outside (not on the gear, which toggles by itself) closes the panel. Only
        // once it was laid out last frame: on its first frame egui sizes the area first.
        let laid_out = self.view.prefs_rect;
        let outside = laid_out.is_some()
            && ctx.input(|i| {
                i.pointer.any_pressed()
                    && i.pointer.interact_pos().is_some_and(|p| {
                        !panel.contains(p)
                            && !laid_out.is_some_and(|r| r.contains(p))
                            && !anchor.contains(p)
                    })
            });
        if outside {
            self.view.prefs_open = false;
        }
        self.view.prefs_rect = Some(panel);
    }

    fn prefs_title(&mut self, ui: &mut Ui, locale: Locale, palette: &theme::Theme) {
        ui.horizontal(|ui| {
            ui.set_height(32.0);
            ui.label(
                egui::RichText::new(tr(locale, Key::PrefsTitle))
                    .size(16.0)
                    .family(family(FAMILY_BOLD))
                    .color(fill(palette.text)),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::hover());
                if icon_button(
                    ui,
                    rect,
                    ui.id().with("prefs-close"),
                    Icon::Close,
                    tr(locale, Key::PrefsClose),
                    fill(palette.text),
                    fill(palette.surface_muted),
                    fill(palette.focus),
                )
                .clicked()
                {
                    self.view.prefs_open = false;
                    self.view.prefs_focus_gear = true;
                }
            });
        });
        let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
        ui.painter()
            .rect_filled(line, CornerRadius::ZERO, fill(palette.border));
    }

    fn prefs_body(
        &mut self,
        ctx: &egui::Context,
        ui: &mut Ui,
        locale: Locale,
        palette: &theme::Theme,
        take_focus: bool,
    ) {
        // Appearance.
        section_label(ui, tr(locale, Key::PrefsAppearance), palette);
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
        if let Some(theme) = segmented(
            ui,
            ui.id().with("theme"),
            &segments,
            saved,
            !forced,
            palette,
            take_focus,
        ) {
            self.set_theme(ctx, theme);
        }
        if forced {
            note(
                ui,
                &tr_n(
                    locale,
                    Key::ThemeForcedTooltip,
                    tr(locale, self.prefs.theme().label_key()),
                ),
                palette,
            );
        }
        // Language.
        section_label(ui, tr(locale, Key::SettingsLanguage), palette);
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
        if let Some(choice) = segmented(
            ui,
            ui.id().with("locale"),
            &segments,
            saved,
            true,
            palette,
            false,
        ) {
            self.set_locale(choice);
        }
        // Window (spec 013): where the next launch opens; "Mover ahora" moves it now.
        if self.monitor_available() {
            section_label(ui, tr(locale, Key::PrefsWindow), palette);
            self.monitor_rows(ctx, ui, locale, palette);
        }
        // Spec 018: default browser profile of cookie imports (`cookies setDefault`).
        section_label(ui, tr(locale, Key::PrefsCookieDefault), palette);
        let mut row = |ui: &mut Ui, id: egui::Id, title: &str, subtitle: &str, selected: bool| {
            choice_row(
                ui,
                id,
                Icon::Globe,
                title,
                subtitle,
                None,
                selected,
                palette,
            )
            .clicked()
        };
        self.session_default_rows(ui, locale, palette, &mut row);
        // Spec 019: output folders and the default recording format (`artifacts`).
        section_label(ui, tr(locale, Key::ArtifactsSection), palette);
        self.artifacts_rows(ui, locale, palette);
        // Upload size limits (`artifacts setUploadLimits`).
        section_label(ui, tr(locale, Key::UploadsSection), palette);
        self.upload_limit_rows(ui, locale, palette);
        // View: the workspace preferences the toolbar and the list also change.
        section_label(ui, tr(locale, Key::PrefsView), palette);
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
        let mut changed = false;
        if let Some(choice) = segmented(
            ui,
            ui.id().with("distribution"),
            &segments,
            workspace.distribution,
            true,
            palette,
            false,
        ) {
            workspace.distribution = choice;
            changed = true;
        }
        if switch_row(
            ui,
            ui.id().with("sidebar"),
            tr(locale, Key::PrefsSidebarCollapsed),
            workspace.sidebar_collapsed,
            palette,
        ) {
            workspace.sidebar_collapsed = !workspace.sidebar_collapsed;
            changed = true;
        }
        if changed && let Err(e) = self.prefs.set_workspace(workspace) {
            eprintln!("nautaz desktop: warning: cannot save preferences: {e}");
        }
        // Keyboard shortcuts.
        section_label(ui, tr(locale, Key::ShortcutsHeading), palette);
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
        for (keys, key) in shortcuts {
            shortcut_row(ui, keys, tr(locale, key), palette);
        }
        note(ui, tr(locale, Key::ShortcutPages), palette);
    }

    fn monitor_rows(
        &mut self,
        ctx: &egui::Context,
        ui: &mut Ui,
        locale: Locale,
        palette: &theme::Theme,
    ) {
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
                ui.id().with(("monitor", index)),
                icon,
                &title,
                &subtitle,
                badge.as_deref(),
                pref == saved,
                palette,
            );
            if response.clicked() {
                chosen = Some(pref);
            }
        }
        if let Some(pref) = chosen.filter(|p| *p != saved) {
            self.set_monitor(ctx, pref, false);
        }
        ui.add_space(GRID / 2.0);
        let mut hint = tr(locale, Key::PrefsNextLaunch).to_owned();
        let by = match self.launch.source {
            Source::Flag => Some(monitor::FLAG),
            Source::Env => Some(monitor::ENV),
            Source::Saved | Source::Default => None,
        };
        if let Some(by) = by {
            hint = format!("{hint} {}", tr_n(locale, Key::MonitorOverride, by));
        }
        let width = ui.available_width();
        ui.horizontal_top(|ui| {
            let button_width = 112.0;
            ui.allocate_ui_with_layout(
                vec2(width - button_width - GRID, 32.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(hint)
                                .size(12.0)
                                .color(fill(palette.text_muted)),
                        )
                        .wrap(),
                    )
                    .on_hover_text(crate::monitor_ui::tooltip(locale, &self.launch));
                },
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                if tool_button(
                    ui,
                    Some(Icon::Monitor),
                    tr(locale, Key::PrefsMoveNow),
                    false,
                    true,
                    tr(locale, Key::PrefsMoveNowTooltip),
                    palette,
                    false,
                )
                .clicked()
                {
                    let saved = self.prefs.settings().monitor.clone();
                    self.set_monitor(ctx, saved, true);
                }
            });
        });
    }

    fn prefs_footer(&mut self, ui: &mut Ui, locale: Locale, palette: &theme::Theme) {
        ui.add_space(GRID);
        let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
        ui.painter()
            .rect_filled(line, CornerRadius::ZERO, fill(palette.border));
        ui.add_space(GRID);
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(format!("Nautaz Browser {}", version()))
                    .size(12.0)
                    .family(family(FAMILY_SEMIBOLD))
                    .color(fill(palette.text)),
            );
            // Spec 015: the About modal (Nautaz and the bundled Canopy Ruler credits).
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                self.about_button(ui, locale, palette);
            });
        });
        note(ui, tr(locale, Key::Descriptor), palette);
    }
}
