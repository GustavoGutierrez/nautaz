//! Maximize/restore controls of the mosaic (brand tokens only; no raw colors).
//!
//! Every control is a 32 px target, keyboard focusable (Tab, then Enter/Space) with the
//! 2 px focus outline, and carries text or a tooltip so state is never color alone.

use super::{FAMILY_SEMIBOLD, family, fill, paint_status_icon};
use eframe::egui::{self, Color32, FontId, Stroke};
use nautaz_protocol::Phase;
use nautaz_theme::{self as theme};

/// Size shared by the strip and the header controls.
pub const CONTROL_HEIGHT: f32 = 32.0;
/// Height reserved by the strip of other spaces in maximized mode (row + spacing).
pub const STRIP_HEIGHT: f32 = CONTROL_HEIGHT + 12.0;
/// Chrome of a maximized tile around its image: padding, header, gaps and meta line.
pub const TILE_CHROME: egui::Vec2 =
    egui::vec2(16.0 * 2.0 + 2.0, 16.0 * 2.0 + 32.0 + 8.0 + 8.0 + 18.0 + 2.0);

/// Image area a maximized tile gets inside the workspace (`available` after the title).
pub fn maximized_image_area(available: egui::Vec2) -> egui::Vec2 {
    egui::vec2(
        (available.x - TILE_CHROME.x).max(1.0),
        (available.y - STRIP_HEIGHT - TILE_CHROME.y).max(1.0),
    )
}

fn focus_outline(ui: &egui::Ui, response: &egui::Response, palette: &theme::Theme) {
    if response.has_focus() {
        ui.painter().rect_stroke(
            response.rect.expand(2.0),
            egui::CornerRadius::same(theme::RADIUS_CONTROL + 2),
            Stroke::new(2.0_f32, fill(palette.focus)),
            egui::StrokeKind::Outside,
        );
    }
}

fn control_frame(
    ui: &egui::Ui,
    rect: egui::Rect,
    response: &egui::Response,
    palette: &theme::Theme,
    selected: bool,
) {
    let radius = egui::CornerRadius::same(theme::RADIUS_CONTROL);
    let painter = ui.painter();
    painter.rect_filled(
        rect,
        radius,
        fill(if selected {
            palette.surface_muted
        } else {
            palette.surface
        }),
    );
    let (width, color) = if response.hovered() {
        (2.0, palette.focus)
    } else {
        (1.0, palette.border)
    };
    painter.rect_stroke(
        rect.shrink(0.5),
        radius,
        Stroke::new(width, fill(color)),
        egui::StrokeKind::Inside,
    );
    focus_outline(ui, response, palette);
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
}

/// Four corner brackets: pointing out = maximize, pointing in = restore.
fn paint_toggle_icon(painter: &egui::Painter, center: egui::Pos2, restore: bool, ink: Color32) {
    let stroke = Stroke::new(1.5_f32, ink);
    let outer = 6.0;
    let arm = 3.5;
    for (sx, sy) in [(-1.0_f32, -1.0_f32), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
        // The corner point and the direction of its two arms.
        let (corner, dir) = if restore {
            (
                center + egui::vec2(sx * (outer - arm), sy * (outer - arm)),
                egui::vec2(sx, sy),
            )
        } else {
            (
                center + egui::vec2(sx * outer, sy * outer),
                egui::vec2(-sx, -sy),
            )
        };
        painter.line_segment([corner, corner + egui::vec2(dir.x * arm, 0.0)], stroke);
        painter.line_segment([corner, corner + egui::vec2(0.0, dir.y * arm)], stroke);
    }
}

/// Icon button of the tile header: maximize in the grid, restore when maximized.
pub fn toggle_button(
    ui: &mut egui::Ui,
    restore: bool,
    tooltip: &str,
    palette: &theme::Theme,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(CONTROL_HEIGHT, CONTROL_HEIGHT),
        egui::Sense::click(),
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, tooltip));
    control_frame(ui, rect, &response, palette, false);
    paint_toggle_icon(ui.painter(), rect.center(), restore, fill(palette.text));
    response.on_hover_text(tooltip)
}

/// Text button with the restore icon ("Restaurar mosaico").
pub fn restore_button(
    ui: &mut egui::Ui,
    label: &str,
    tooltip: &str,
    palette: &theme::Theme,
) -> egui::Response {
    let font = FontId::new(14.0, family(FAMILY_SEMIBOLD));
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font, fill(palette.text));
    let size = egui::vec2(12.0 + 16.0 + 8.0 + galley.size().x + 12.0, CONTROL_HEIGHT);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
    control_frame(ui, rect, &response, palette, false);
    paint_toggle_icon(
        ui.painter(),
        rect.left_center() + egui::vec2(12.0 + 8.0, 0.0),
        true,
        fill(palette.text),
    );
    ui.painter().galley(
        rect.left_center() + egui::vec2(36.0, -galley.size().y / 2.0),
        galley,
        fill(palette.text),
    );
    response.on_hover_text(tooltip)
}

/// One entry of the strip: space name + state icon/label (+ recording text).
#[allow(clippy::too_many_arguments)]
pub fn strip_chip(
    ui: &mut egui::Ui,
    title: &str,
    phase: &Phase,
    phase_label: &str,
    phase_color: Color32,
    recording: Option<&str>,
    tooltip: &str,
    palette: &theme::Theme,
) -> egui::Response {
    let title_font = FontId::new(13.0, family(FAMILY_SEMIBOLD));
    let meta_font = FontId::new(12.0, family(FAMILY_SEMIBOLD));
    let painter = ui.painter();
    let title_galley = painter.layout_no_wrap(title.to_owned(), title_font, fill(palette.text));
    let phase_galley =
        painter.layout_no_wrap(phase_label.to_owned(), meta_font.clone(), phase_color);
    let recording_galley = recording
        .map(|text| painter.layout_no_wrap(text.to_owned(), meta_font, fill(palette.danger)));
    let mut width = 12.0 + title_galley.size().x + 12.0 + 12.0 + 4.0 + phase_galley.size().x + 12.0;
    if let Some(galley) = &recording_galley {
        width += 8.0 + 8.0 + 4.0 + galley.size().x;
    }
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(width, CONTROL_HEIGHT), egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, tooltip));
    control_frame(ui, rect, &response, palette, false);
    let painter = ui.painter();
    let mut x = rect.left() + 12.0;
    let mid = rect.center().y;
    let text_y = |galley: &std::sync::Arc<egui::Galley>| mid - galley.size().y / 2.0;
    painter.galley(
        egui::pos2(x, text_y(&title_galley)),
        title_galley.clone(),
        fill(palette.text),
    );
    x += title_galley.size().x + 12.0;
    let icon = egui::Rect::from_center_size(egui::pos2(x + 6.0, mid), egui::vec2(12.0, 12.0));
    paint_status_icon(painter, icon, phase, phase_color);
    x += 16.0;
    painter.galley(
        egui::pos2(x, text_y(&phase_galley)),
        phase_galley.clone(),
        phase_color,
    );
    x += phase_galley.size().x;
    if let Some(galley) = recording_galley {
        x += 8.0;
        painter.circle_filled(egui::pos2(x + 4.0, mid), 4.0, fill(palette.danger));
        x += 12.0;
        painter.galley(egui::pos2(x, text_y(&galley)), galley, fill(palette.danger));
    }
    response.on_hover_text(tooltip)
}

/// `layout` command built by the UI (presentation only; the human never fits the viewport).
pub fn layout_command(action: &str, space: Option<String>) -> nautaz_protocol::Command {
    nautaz_protocol::Command::Layout {
        action: action.to_string(),
        space,
        fit_viewport: None,
        lease: None,
    }
}

/// Phase shown by the frame: a fresh browser is "Creado" until it has a URL.
pub fn display_phase(surface: &nautaz_cef::Surface) -> Phase {
    if surface.state.url.is_empty() && surface.state.phase == Phase::Loaded {
        Phase::Created
    } else {
        surface.state.phase.clone()
    }
}

impl super::Viewer {
    /// Desktop-only stdin hook for tests: `{"id":"1","method":"ui.layout","params":
    /// {"action":"maximize","space":"ID"}}` runs exactly what the tile button, the header
    /// double-click, the strip or Esc run (`source:"user"`). Not part of the protocol.
    pub(super) fn ui_layout_command(
        &mut self,
        line: &[u8],
        start: std::time::Instant,
    ) -> Option<nautaz_protocol::Response> {
        let value: serde_json::Value = serde_json::from_slice(line).ok()?;
        if value.get("method")?.as_str()? != "ui.layout" {
            return None;
        }
        let id = value
            .get("id")
            .and_then(|v| v.as_str())
            .unwrap_or("invalid")
            .to_owned();
        let params = value.get("params").cloned().unwrap_or_default();
        let action = params.get("action").and_then(|v| v.as_str()).unwrap_or("");
        let space = params
            .get("space")
            .and_then(|v| v.as_str())
            .map(str::to_owned);
        let result = self
            .engine
            .inner_mut()
            .execute_user(layout_command(action, space));
        Some(nautaz_protocol::respond(id, start, result))
    }

    /// Runs the queued UI layout action through the engine (same path as an agent).
    pub(super) fn run_pending_layout(&mut self) {
        if let Some(command) = self.pending_layout.take()
            && let Err(error) = self.engine.inner_mut().execute_user(command)
        {
            eprintln!("nautaz desktop: layout: {}", error.message);
        }
    }

    /// Uploads the latest OSR frame of `surface` when it changed and returns its texture.
    /// Call it only for a space that is drawn this frame (spec 010).
    pub(super) fn sync_texture(
        &mut self,
        ctx: &egui::Context,
        surface: &nautaz_cef::Surface,
    ) -> egui::TextureId {
        let started = std::time::Instant::now();
        let frame = crate::textures::FrameRef {
            width: surface.frame.width,
            height: surface.frame.height,
            generation: surface.frame.generation,
            bgra: &surface.frame.bgra,
        };
        let (texture, uploaded) = self.textures.sync(ctx, &surface.state.id, frame);
        if let Some(bytes) = uploaded {
            self.perf.upload(started.elapsed(), bytes);
        }
        texture
    }

    /// Maximized mode: strip of the other spaces + one tile filling the workspace.
    /// The hidden spaces are only not drawn; the engine keeps painting and running them.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn maximized_view(
        &mut self,
        ctx: &egui::Context,
        ui: &mut egui::Ui,
        surfaces: &[nautaz_cef::Shared],
        space: &str,
        image_area: egui::Vec2,
        palette: &theme::Theme,
        locale: super::Locale,
    ) {
        use super::{FAMILY_REGULAR, Key, phase_display, short_id, status_chip, tr, tr_n};
        use eframe::egui::{Align, FontFamily, Frame, Layout, Margin, RichText};

        let mut request: Option<nautaz_protocol::Command> = None;
        let others = surfaces.len().saturating_sub(1);
        ui.horizontal(|ui| {
            ui.set_min_height(CONTROL_HEIGHT);
            ui.label(
                RichText::new(tr(
                    locale,
                    if others == 0 {
                        Key::NoOtherSpaces
                    } else {
                        Key::OtherSpaces
                    },
                ))
                .size(14.0)
                .family(family(FAMILY_SEMIBOLD))
                .color(fill(palette.text)),
            );
            for (index, shared) in surfaces.iter().enumerate() {
                let s = shared.lock().unwrap();
                if s.state.id == space {
                    continue;
                }
                let phase = display_phase(&s);
                let (label, color) = phase_display(&phase, palette, locale);
                let title = tr_n(locale, Key::SpaceTitle, index + 1);
                let recording = s.recording.is_active().then(|| tr(locale, Key::Recording));
                let memory = s.state.memory.view(nautaz_protocol::unix_time_ms());
                let tooltip = format!(
                    "{}\n{}",
                    tr_n(locale, Key::SwitchTooltip, index + 1),
                    super::memory_ui::space_label(locale, &memory)
                );
                if strip_chip(
                    ui, &title, &phase, label, color, recording, &tooltip, palette,
                )
                .clicked()
                {
                    request = Some(layout_command("maximize", Some(s.state.id.clone())));
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let label = tr(locale, Key::RestoreGrid);
                if restore_button(ui, label, tr(locale, Key::RestoreTooltip), palette).clicked() {
                    request = Some(layout_command("restore", None));
                }
                if others > 0 {
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new(tr_n(locale, Key::BackgroundRunning, others))
                            .size(12.0)
                            .family(family(FAMILY_REGULAR))
                            .color(fill(palette.text_muted)),
                    );
                }
            });
        });
        ui.add_space(STRIP_HEIGHT - CONTROL_HEIGHT - ui.spacing().item_spacing.y);

        let Some((index, shared)) = surfaces
            .iter()
            .enumerate()
            .find(|(_, shared)| shared.lock().unwrap().state.id == space)
        else {
            return;
        };
        let s = shared.lock().unwrap();
        let phase = display_phase(&s);
        let (label, status_color) = phase_display(&phase, palette, locale);
        let content_width = image_area.x;
        let texture = (s.frame.generation > 0).then(|| self.sync_texture(ctx, &s));
        Frame::new()
            .fill(fill(palette.surface))
            .stroke(Stroke::new(1.0_f32, fill(palette.border)))
            .corner_radius(theme::RADIUS_PANEL)
            .inner_margin(Margin::symmetric(16, 16))
            .show(ui, |ui| {
                ui.set_width(content_width);
                ui.vertical(|ui| {
                    let header = ui.interact(
                        egui::Rect::from_min_size(
                            ui.cursor().min,
                            egui::vec2(content_width, CONTROL_HEIGHT),
                        ),
                        ui.id().with(("max-header", &s.state.id)),
                        egui::Sense::CLICK,
                    );
                    if header.double_clicked() {
                        request = Some(layout_command("restore", None));
                    }
                    ui.horizontal(|ui| {
                        ui.set_min_height(CONTROL_HEIGHT);
                        ui.label(
                            RichText::new(tr_n(locale, Key::SpaceTitle, index + 1))
                                .size(14.0)
                                .family(family(FAMILY_SEMIBOLD))
                                .color(fill(palette.text)),
                        );
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(short_id(&s.state.id))
                                .size(12.0)
                                .family(FontFamily::Monospace)
                                .color(fill(palette.text_muted)),
                        );
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(tr(locale, Key::Maximized))
                                .size(12.0)
                                .family(family(FAMILY_SEMIBOLD))
                                .color(fill(palette.action)),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let tooltip = tr(locale, Key::RestoreTooltip);
                            if toggle_button(ui, true, tooltip, palette).clicked() {
                                request = Some(layout_command("restore", None));
                            }
                            status_chip(ui, &phase, label, status_color, palette);
                            ui.add_space(4.0);
                            let memory = s.state.memory.view(nautaz_protocol::unix_time_ms());
                            super::memory_ui::badge(
                                ui,
                                &super::memory_ui::space_label(locale, &memory),
                                &super::memory_ui::space_tooltip(locale, &memory),
                                palette,
                            );
                        });
                    });
                    ui.add_space(8.0);
                    let (area_rect, _) = ui.allocate_exact_size(image_area, egui::Sense::hover());
                    let viewport = &s.state.viewport;
                    let scale = (image_area.x / viewport.width as f32)
                        .min(image_area.y / viewport.height as f32);
                    if let Some(texture) = texture {
                        let size =
                            egui::vec2(viewport.width as f32, viewport.height as f32) * scale;
                        let rect = egui::Rect::from_center_size(
                            egui::pos2(area_rect.center().x, area_rect.top() + size.y / 2.0),
                            size,
                        );
                        ui.painter().image(
                            texture,
                            rect,
                            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                            Color32::WHITE,
                        );
                        if let Some(cursor) = s.state.cursor {
                            super::paint_agent_cursor(
                                ui,
                                rect,
                                cursor,
                                viewport.width,
                                viewport.height,
                                palette,
                                tr(locale, Key::AgentCursor),
                            );
                        }
                    } else {
                        ui.painter().rect_filled(
                            area_rect,
                            egui::CornerRadius::same(theme::RADIUS_CONTROL),
                            fill(palette.surface_muted),
                        );
                        ui.painter().text(
                            area_rect.center(),
                            egui::Align2::CENTER_CENTER,
                            tr(locale, Key::NoFrame),
                            FontId::new(12.0, family(super::FAMILY_REGULAR)),
                            fill(palette.text_muted),
                        );
                    }
                    ui.add_space(8.0);
                    let url = if s.state.url.is_empty() {
                        tr(locale, Key::NoUrl)
                    } else {
                        s.state.url.as_str()
                    };
                    let meta = format!(
                        "{} × {} · {} · {url}",
                        viewport.width,
                        viewport.height,
                        tr_n(locale, Key::Scale, format!("{:.0}", scale * 100.0))
                    );
                    ui.add(
                        egui::Label::new(
                            RichText::new(meta)
                                .size(12.0)
                                .family(FontFamily::Monospace)
                                .color(fill(palette.text_muted)),
                        )
                        .truncate(),
                    );
                });
            });
        drop(s);
        if request.is_some() {
            self.pending_layout = request;
        }
    }
}
