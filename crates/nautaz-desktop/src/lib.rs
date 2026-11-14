//! Native observer: no webview, no network or browser API exposed to UI content.
//!
//! The frame follows the Nautaz brand manual v2.1: Abisal signature bar,
//! Sal/Bruma surfaces, Canal action, Manrope type and the Paso app icon.
//! The pages keep their own colors; this theme owns only the Nautaz frame.
use eframe::egui::{
    self, Align, Align2, Color32, FontData, FontDefinitions, FontFamily, FontId, Frame, Layout,
    Margin, RichText, Stroke, TextureHandle, TextureOptions,
};
use nautaz_cef::Engine;
use nautaz_protocol::{Command, Phase, Request, respond};
use nautaz_theme::{self as theme, Rgb};
use std::{
    collections::BTreeMap,
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

const ICON_128: &[u8] = include_bytes!("../../../docs/manual-marca/assets/nautaz-icono-128.png");
const ICON_256: &[u8] = include_bytes!("../../../docs/manual-marca/assets/nautaz-icono-256.png");
const MANROPE_REGULAR: &[u8] =
    include_bytes!("../../../docs/manual-marca/assets/Manrope-Regular.ttf");
const MANROPE_SEMIBOLD: &[u8] =
    include_bytes!("../../../docs/manual-marca/assets/Manrope-SemiBold.ttf");
const MANROPE_BOLD: &[u8] = include_bytes!("../../../docs/manual-marca/assets/Manrope-Bold.ttf");

const FAMILY_REGULAR: &str = "nautaz-manrope";
const FAMILY_SEMIBOLD: &str = "nautaz-manrope-semibold";
const FAMILY_BOLD: &str = "nautaz-manrope-bold";

struct Viewer {
    engine: Engine,
    rx: mpsc::Receiver<Vec<u8>>,
    textures: BTreeMap<String, (u64, TextureHandle)>,
    logo: TextureHandle,
    logo_large: TextureHandle,
    closing: bool,
    close_deadline: Option<Instant>,
}

impl eframe::App for Viewer {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.engine.tick();
        // At most eight requests/frame so an agent cannot starve the native UI.
        for _ in 0..8 {
            match self.rx.try_recv() {
                Ok(line) => {
                    let start = Instant::now();
                    let reply = match serde_json::from_slice::<Request>(&line) {
                        Ok(r) => {
                            if matches!(r.command, Command::Shutdown) {
                                self.closing = true;
                            }
                            respond(r.id, start, self.engine.execute(r.command))
                        }
                        Err(e) => respond("invalid".into(), start, Err(e.to_string())),
                    };
                    if let Ok(line) = serde_json::to_string(&reply) {
                        println!("{line}");
                    }
                }
                Err(mpsc::TryRecvError::Empty) => break,
                // stdin EOF (desktop launcher, `< /dev/null`, controller gone): stop reading
                // and keep the window; it closes from the window or with `shutdown`.
                Err(mpsc::TryRecvError::Disconnected) => break,
            }
        }
        // SIGTERM/SIGINT/SIGHUP: close spaces and the window in order, like `serve`.
        if nautaz_cef::termination_requested() {
            self.closing = true;
        }
        // Once CEF has drained, our own Close comes back as close_requested: let it through.
        let drained = self.closing && self.engine.closing_done();
        if ctx.input(|i| i.viewport().close_requested()) && !drained {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.closing = true;
        }
        if self.closing {
            if self.close_deadline.is_none() {
                self.engine.close_all();
                self.close_deadline = Some(Instant::now() + Duration::from_secs(5));
            }
            if self.engine.closing_done() {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            } else if Instant::now() > self.close_deadline.unwrap() {
                eprintln!("CEF close timeout");
                std::process::exit(1)
            }
        }

        let palette = active_palette(ctx);
        let surfaces = self.engine.surfaces();
        let ids: Vec<String> = surfaces
            .iter()
            .map(|s| s.lock().unwrap().state.id.clone())
            .collect();
        self.textures.retain(|id, _| ids.contains(id));

        egui::TopBottomPanel::top("identity")
            .frame(
                Frame::new()
                    .fill(fill(theme::ABISAL))
                    .inner_margin(Margin::symmetric(24, 0)),
            )
            .show(ctx, |ui| {
                ui.set_min_height(64.0);
                ui.horizontal_centered(|ui| {
                    ui.add(egui::Image::new((self.logo.id(), egui::vec2(32.0, 32.0))));
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new("Nautaz")
                            .size(24.0)
                            .family(family(FAMILY_BOLD))
                            .color(fill(theme::SAL)),
                    );
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new("Browser")
                            .size(14.0)
                            .family(family(FAMILY_REGULAR))
                            .color(Color32::from_rgba_unmultiplied(246, 248, 247, 190)),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new("Navega con propósito")
                                .size(14.0)
                                .family(family(FAMILY_REGULAR))
                                .color(fill(theme::SAL)),
                        );
                    });
                });
            });

        egui::TopBottomPanel::bottom("status")
            .frame(
                Frame::new()
                    .fill(fill(palette.surface))
                    .inner_margin(Margin::symmetric(24, 8)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("El navegador que tus agentes pueden controlar")
                            .size(12.0)
                            .family(family(FAMILY_REGULAR))
                            .color(fill(palette.text_muted)),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new("S2 / EXPERIMENTAL")
                                .size(12.0)
                                .family(family(FAMILY_SEMIBOLD))
                                .color(fill(palette.text_muted)),
                        );
                    });
                });
            });

        egui::CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(fill(palette.background))
                    .inner_margin(Margin::symmetric(24, 24)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new("Espacios de trabajo")
                                .size(28.0)
                                .family(family(FAMILY_BOLD))
                                .color(fill(palette.text)),
                        );
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(format!(
                                "{} espacios activos",
                                surfaces.len()
                            ))
                            .size(14.0)
                            .family(family(FAMILY_REGULAR))
                            .color(fill(palette.text_muted)),
                        );
                    });
                });
                ui.add_space(24.0);

                if surfaces.is_empty() {
                    ui.add_space(48.0);
                    ui.vertical_centered(|ui| {
                        ui.add(egui::Image::new((
                            self.logo_large.id(),
                            egui::vec2(64.0, 64.0),
                        )));
                        ui.add_space(16.0);
                        ui.label(
                            RichText::new("El siguiente movimiento es de tu agente.")
                                .size(20.0)
                                .family(family(FAMILY_BOLD))
                                .color(fill(palette.text)),
                        );
                        ui.add_space(8.0);
                        ui.label(
                            RichText::new(
                                "Crea un espacio mediante el protocolo JSONL para observar su página.",
                            )
                            .size(14.0)
                            .family(family(FAMILY_REGULAR))
                            .color(fill(palette.text_muted)),
                        );
                    });
                    ctx.request_repaint_after(Duration::from_millis(16));
                    return;
                }

                let gap = 16.0;
                let available = ui.available_width();
                let columns = if available >= 860.0 { 2 } else { 1 };
                let tile_width =
                    (available - gap * (columns as f32 - 1.0)) / columns as f32;
                egui::ScrollArea::vertical().show(ui, |ui| {
                    egui::Grid::new("mosaic")
                        .num_columns(columns)
                        .spacing([gap, gap])
                        .show(ui, |ui| {
                            for (index, shared) in surfaces.iter().enumerate() {
                                let s = shared.lock().unwrap();
                                // A fresh CEF browser paints about:blank and may report
                                // loaded before any navigation. Show "Creado" until there
                                // is a requested URL; the protocol phase is unchanged.
                                let display_phase = if s.state.url.is_empty()
                                    && s.state.phase == Phase::Loaded
                                {
                                    Phase::Created
                                } else {
                                    s.state.phase.clone()
                                };
                                let (label, status_color) =
                                    phase_display(&display_phase, &palette);
                                let content_width = tile_width - 34.0;
                                Frame::new()
                                    .fill(fill(palette.surface))
                                    .stroke(Stroke::new(1.0_f32, fill(palette.border)))
                                    .corner_radius(theme::RADIUS_PANEL)
                                    .inner_margin(Margin::symmetric(16, 16))
                                    .show(ui, |ui| {
                                        ui.set_width(content_width);
                                        ui.vertical(|ui| {
                                            ui.horizontal(|ui| {
                                                ui.label(
                                                    RichText::new(format!(
                                                        "Espacio {}",
                                                        index + 1
                                                    ))
                                                    .size(14.0)
                                                    .family(family(FAMILY_SEMIBOLD))
                                                    .color(fill(palette.text)),
                                                );
                                                ui.add_space(6.0);
                                                ui.label(
                                                    RichText::new(short_id(
                                                        &s.state.id,
                                                    ))
                                                    .size(12.0)
                                                    .family(FontFamily::Monospace)
                                                    .color(fill(
                                                        palette.text_muted,
                                                    )),
                                                );
                                                ui.with_layout(
                                                    Layout::right_to_left(
                                                        Align::Center,
                                                    ),
                                                    |ui| {
                                                        status_chip(
                                                            ui,
                                                            &display_phase,
                                                            label,
                                                            status_color,
                                                            &palette,
                                                        );
                                                    },
                                                );
                                            });
                                            ui.add_space(8.0);
                                            if s.frame.generation > 0 {
                                                let entry = self
                                                    .textures
                                                    .entry(
                                                        s.state.id.clone(),
                                                    )
                                                    .or_insert_with(|| {
                                                        (
                                                            0,
                                                            ctx.load_texture(
                                                                s.state.id
                                                                    .clone(),
                                                                egui::ColorImage::new(
                                                                    [1, 1],
                                                                    vec![
                                                                        Color32::WHITE,
                                                                    ],
                                                                ),
                                                                TextureOptions::LINEAR,
                                                            ),
                                                        )
                                                    });
                                                if entry.0 != s.frame.generation {
                                                    entry.1.set(
                                                        egui::ColorImage::from_rgba_unmultiplied(
                                                            [
                                                                s.frame.width
                                                                    as usize,
                                                                s.frame.height
                                                                    as usize,
                                                            ],
                                                            &s.frame.rgba(),
                                                        ),
                                                        TextureOptions::LINEAR,
                                                    );
                                                    entry.0 =
                                                        s.frame.generation;
                                                }
                                                let image_size = egui::vec2(
                                                    content_width,
                                                    content_width
                                                        * s.state
                                                            .viewport
                                                            .height
                                                            as f32
                                                        / s.state
                                                            .viewport
                                                            .width
                                                            as f32,
                                                );
                                                let response = ui.add(
                                                    egui::Image::new((
                                                        entry.1.id(),
                                                        image_size,
                                                    )),
                                                );
                                                if let Some((x, y)) =
                                                    s.state.cursor
                                                {
                                                    paint_agent_cursor(
                                                        ui,
                                                        response.rect,
                                                        x,
                                                        y,
                                                        s.state.viewport.width,
                                                        s.state.viewport.height,
                                                        &palette,
                                                    );
                                                }
                                            } else {
                                                let (rect, _) = ui
                                                    .allocate_exact_size(
                                                        egui::vec2(
                                                            content_width,
                                                            180.0,
                                                        ),
                                                        egui::Sense::hover(),
                                                    );
                                                ui.painter().rect_filled(
                                                    rect,
                                                    egui::CornerRadius::same(
                                                        theme::RADIUS_CONTROL,
                                                    ),
                                                    fill(
                                                        palette
                                                            .surface_muted,
                                                    ),
                                                );
                                                ui.painter().text(
                                                    rect.center(),
                                                    Align2::CENTER_CENTER,
                                                    "Sin frame todavía",
                                                    FontId::new(
                                                        12.0,
                                                        family(
                                                            FAMILY_REGULAR,
                                                        ),
                                                    ),
                                                    fill(
                                                        palette.text_muted,
                                                    ),
                                                );
                                            }
                                            ui.add_space(8.0);
                                            let url = if s.state.url.is_empty()
                                            {
                                                "Sin URL"
                                            } else {
                                                s.state.url.as_str()
                                            };
                                            let dimensions = format!(
                                                "{} × {}",
                                                s.state.viewport.width,
                                                s.state.viewport.height
                                            );
                                            let scale = content_width
                                                / s.state.viewport.width as f32
                                                * 100.0;
                                            let meta = if s.frame.generation > 0 {
                                                format!(
                                                    "{dimensions} · escala {scale:.0} % · {url}"
                                                )
                                            } else {
                                                format!("{dimensions} · {url}")
                                            };
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(meta)
                                                        .size(12.0)
                                                        .family(
                                                            FontFamily::Monospace,
                                                        )
                                                        .color(fill(
                                                            palette.text_muted,
                                                        )),
                                                )
                                                .truncate(),
                                            );
                                            if let Some(error) =
                                                &s.state.error
                                            {
                                                ui.add_space(4.0);
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(error)
                                                            .size(11.0)
                                                            .family(
                                                                FontFamily::Monospace,
                                                            )
                                                            .color(fill(
                                                                palette
                                                                    .danger,
                                                            )),
                                                    )
                                                    .truncate(),
                                                );
                                            }
                                        });
                                    });
                                if (index + 1) % columns == 0 {
                                    ui.end_row();
                                }
                            }
                        });
                });
            });
        ctx.request_repaint_after(Duration::from_millis(16));
    }
}

fn active_palette(ctx: &egui::Context) -> theme::Theme {
    if ctx.theme() == egui::Theme::Dark {
        theme::DARK
    } else {
        theme::LIGHT
    }
}

fn fill(color: Rgb) -> Color32 {
    Color32::from_rgb(color.r, color.g, color.b)
}

fn family(name: &'static str) -> FontFamily {
    FontFamily::Name(name.into())
}

fn short_id(id: &str) -> &str {
    id.get(..8).unwrap_or(id)
}

fn phase_display(phase: &Phase, palette: &theme::Theme) -> (&'static str, Color32) {
    match phase {
        Phase::Created => ("Creado", fill(palette.text_muted)),
        Phase::Loading => ("Cargando", fill(palette.action)),
        Phase::Loaded => ("Carga completa", fill(palette.action)),
        Phase::Failed => ("Error", fill(palette.danger)),
        Phase::Crashed => ("Renderer caído", fill(palette.danger)),
        Phase::Closing => ("Cerrando", fill(palette.text_muted)),
        Phase::Closed => ("Cerrado", fill(palette.text_muted)),
    }
}

fn status_chip(
    ui: &mut egui::Ui,
    phase: &Phase,
    label: &str,
    color: Color32,
    palette: &theme::Theme,
) {
    let font = FontId::new(12.0, family(FAMILY_SEMIBOLD));
    let galley = ui.painter().layout_no_wrap(label.to_owned(), font, color);
    let height = 24.0;
    let width = 8.0 + 12.0 + 4.0 + galley.size().x + 8.0;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(
        rect,
        egui::CornerRadius::same(theme::RADIUS_CONTROL),
        fill(palette.surface_muted),
    );
    let icon_rect = egui::Rect::from_min_size(
        rect.min + egui::vec2(8.0, (height - 12.0) / 2.0),
        egui::vec2(12.0, 12.0),
    );
    paint_status_icon(painter, icon_rect, phase, color);
    painter.galley(
        rect.min + egui::vec2(24.0, (height - galley.size().y) / 2.0),
        galley,
        color,
    );
}

/// One line-icon family for every state: circle + a distinct interior mark.
/// The label always carries the state too, so color is never the only signal.
fn paint_status_icon(painter: &egui::Painter, rect: egui::Rect, phase: &Phase, color: Color32) {
    let center = rect.center();
    let radius = 4.5;
    let stroke = Stroke::new(1.5_f32, color);
    match phase {
        Phase::Created => {
            painter.circle_stroke(center, radius, stroke);
        }
        Phase::Loading => {
            painter.circle_stroke(center, radius, stroke);
            painter.circle_filled(center, 1.5, color);
        }
        Phase::Loaded => {
            painter.circle_filled(center, radius, color);
        }
        Phase::Failed | Phase::Crashed => {
            painter.circle_stroke(center, radius, stroke);
            painter.line_segment(
                [
                    center + egui::vec2(-2.5, -2.5),
                    center + egui::vec2(2.5, 2.5),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    center + egui::vec2(-2.5, 2.5),
                    center + egui::vec2(2.5, -2.5),
                ],
                stroke,
            );
        }
        Phase::Closing => {
            painter.circle_stroke(center, radius, stroke);
            painter.line_segment(
                [
                    center + egui::vec2(-2.0, -2.5),
                    center + egui::vec2(1.5, 0.0),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    center + egui::vec2(-2.0, 2.5),
                    center + egui::vec2(1.5, 0.0),
                ],
                stroke,
            );
        }
        Phase::Closed => {
            painter.circle_stroke(center, radius, stroke);
            painter.line_segment(
                [
                    center + egui::vec2(-3.0, 0.0),
                    center + egui::vec2(3.0, 0.0),
                ],
                stroke,
            );
        }
    }
}

fn paint_agent_cursor(
    ui: &egui::Ui,
    rect: egui::Rect,
    x: i32,
    y: i32,
    viewport_width: u32,
    viewport_height: u32,
    palette: &theme::Theme,
) {
    let painter = ui.painter().with_clip_rect(rect);
    let point = rect.min
        + egui::vec2(
            x as f32 / viewport_width as f32 * rect.width(),
            y as f32 / viewport_height as f32 * rect.height(),
        );
    painter.add(egui::Shape::convex_polygon(
        vec![
            point,
            point + egui::vec2(0.0, 18.0),
            point + egui::vec2(5.0, 12.0),
            point + egui::vec2(13.0, 11.0),
        ],
        fill(palette.action),
        Stroke::new(1.0_f32, fill(palette.on_action)),
    ));
    let label_rect =
        egui::Rect::from_min_size(point + egui::vec2(14.0, 12.0), egui::vec2(52.0, 18.0));
    painter.rect_filled(label_rect, egui::CornerRadius::same(4), fill(theme::ABISAL));
    painter.text(
        label_rect.center(),
        Align2::CENTER_CENTER,
        "Agente",
        FontId::new(10.0, family(FAMILY_SEMIBOLD)),
        fill(theme::SAL),
    );
}

fn install_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    // Keep the default proportional fallbacks for glyphs Manrope does not cover
    // (state icons, emoji, punctuation). Named families need them explicitly.
    let fallbacks = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    fonts.font_data.insert(
        FAMILY_REGULAR.to_owned(),
        Arc::new(FontData::from_static(MANROPE_REGULAR)),
    );
    fonts.font_data.insert(
        FAMILY_SEMIBOLD.to_owned(),
        Arc::new(FontData::from_static(MANROPE_SEMIBOLD)),
    );
    fonts.font_data.insert(
        FAMILY_BOLD.to_owned(),
        Arc::new(FontData::from_static(MANROPE_BOLD)),
    );
    fonts
        .families
        .entry(FontFamily::Proportional)
        .or_default()
        .insert(0, FAMILY_REGULAR.to_owned());
    for name in [FAMILY_REGULAR, FAMILY_SEMIBOLD, FAMILY_BOLD] {
        let mut chain = vec![name.to_owned()];
        chain.extend(fallbacks.iter().cloned());
        fonts.families.insert(FontFamily::Name(name.into()), chain);
    }
    ctx.set_fonts(fonts);
}

fn configure_context(ctx: &egui::Context) {
    install_fonts(ctx);
    for (kind, palette) in [
        (egui::Theme::Light, theme::LIGHT),
        (egui::Theme::Dark, theme::DARK),
    ] {
        let mut style = (*ctx.style_of(kind)).clone();
        style.animation_time = 0.15;
        style.spacing.item_spacing = egui::vec2(8.0, 8.0);
        style.spacing.button_padding = egui::vec2(12.0, 6.0);
        style.spacing.interact_size = egui::vec2(32.0, 32.0);
        style.text_styles = [
            (
                egui::TextStyle::Heading,
                FontId::new(28.0, family(FAMILY_BOLD)),
            ),
            (
                egui::TextStyle::Body,
                FontId::new(14.0, family(FAMILY_REGULAR)),
            ),
            (
                egui::TextStyle::Button,
                FontId::new(14.0, family(FAMILY_SEMIBOLD)),
            ),
            (
                egui::TextStyle::Small,
                FontId::new(12.0, family(FAMILY_REGULAR)),
            ),
            (
                egui::TextStyle::Monospace,
                FontId::new(12.0, FontFamily::Monospace),
            ),
        ]
        .into();
        style.visuals = visuals(palette, kind == egui::Theme::Dark);
        ctx.set_style_of(kind, style);
    }
}

fn visuals(palette: theme::Theme, dark: bool) -> egui::Visuals {
    let mut visuals = if dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    let background = fill(palette.background);
    let surface = fill(palette.surface);
    let surface_muted = fill(palette.surface_muted);
    let text = fill(palette.text);
    let text_muted = fill(palette.text_muted);
    let action = fill(palette.action);
    let border = fill(palette.border);
    let focus = fill(palette.focus);
    let danger = fill(palette.danger);

    visuals.panel_fill = background;
    visuals.window_fill = surface;
    visuals.extreme_bg_color = surface_muted;
    visuals.faint_bg_color = surface_muted;
    visuals.text_edit_bg_color = Some(surface_muted);
    visuals.code_bg_color = surface_muted;
    visuals.override_text_color = Some(text);
    visuals.window_stroke = Stroke::new(1.0_f32, border);
    visuals.window_corner_radius = egui::CornerRadius::same(theme::RADIUS_PANEL);
    visuals.menu_corner_radius = egui::CornerRadius::same(theme::RADIUS_PANEL);
    visuals.hyperlink_color = action;
    visuals.warn_fg_color = fill(theme::AVISO);
    visuals.error_fg_color = danger;
    visuals.selection.bg_fill =
        Color32::from_rgba_unmultiplied(palette.action.r, palette.action.g, palette.action.b, 64);
    visuals.selection.stroke = Stroke::new(2.0_f32, focus);
    visuals.text_cursor.stroke = Stroke::new(2.0_f32, focus);

    let widgets = &mut visuals.widgets;
    widgets.noninteractive.bg_fill = surface;
    widgets.noninteractive.weak_bg_fill = surface;
    widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, border);
    widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, text_muted);
    widgets.noninteractive.corner_radius = egui::CornerRadius::same(theme::RADIUS_CONTROL);

    widgets.inactive.bg_fill = surface_muted;
    widgets.inactive.weak_bg_fill = surface_muted;
    widgets.inactive.bg_stroke = Stroke::new(1.0_f32, border);
    widgets.inactive.fg_stroke = Stroke::new(1.0_f32, text);
    widgets.inactive.corner_radius = egui::CornerRadius::same(theme::RADIUS_CONTROL);

    widgets.hovered.bg_fill = surface_muted;
    widgets.hovered.weak_bg_fill = surface_muted;
    widgets.hovered.bg_stroke = Stroke::new(1.0_f32, focus);
    widgets.hovered.fg_stroke = Stroke::new(1.0_f32, text);
    widgets.hovered.corner_radius = egui::CornerRadius::same(theme::RADIUS_CONTROL);

    widgets.active.bg_fill = surface_muted;
    widgets.active.weak_bg_fill = surface_muted;
    widgets.active.bg_stroke = Stroke::new(2.0_f32, focus);
    widgets.active.fg_stroke = Stroke::new(1.0_f32, text);
    widgets.active.corner_radius = egui::CornerRadius::same(theme::RADIUS_CONTROL);

    widgets.open.bg_fill = surface_muted;
    widgets.open.weak_bg_fill = surface_muted;
    widgets.open.bg_stroke = Stroke::new(1.0_f32, focus);
    widgets.open.fg_stroke = Stroke::new(1.0_f32, text);
    widgets.open.corner_radius = egui::CornerRadius::same(theme::RADIUS_CONTROL);

    visuals
}

fn decode_png(bytes: &'static [u8]) -> egui::ColorImage {
    let decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    let mut reader = decoder.read_info().expect("embedded Nautaz PNG is valid");
    let mut buffer = vec![0; reader.output_buffer_size().expect("PNG buffer size")];
    let info = reader.next_frame(&mut buffer).expect("PNG frame decodes");
    assert_eq!(info.color_type, png::ColorType::Rgba);
    egui::ColorImage::from_rgba_unmultiplied(
        [info.width as usize, info.height as usize],
        &buffer[..info.buffer_size()],
    )
}

fn app_icon() -> egui::IconData {
    let image = decode_png(ICON_256);
    egui::IconData {
        rgba: image.as_raw().to_vec(),
        width: image.size[0] as u32,
        height: image.size[1] as u32,
    }
}

fn load_texture(ctx: &egui::Context, name: &str, bytes: &'static [u8]) -> TextureHandle {
    ctx.load_texture(name, decode_png(bytes), TextureOptions::LINEAR)
}

/// Development aid for reviewing both brand themes: `NAUTAZ_THEME=light|dark`.
fn theme_override() -> Option<egui::Theme> {
    match std::env::var("NAUTAZ_THEME").ok()?.as_str() {
        "light" => Some(egui::Theme::Light),
        "dark" => Some(egui::Theme::Dark),
        _ => None,
    }
}

pub fn run(engine: Engine, rx: mpsc::Receiver<Vec<u8>>) -> Result<(), String> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1400., 900.])
            .with_min_inner_size([720., 480.])
            .with_title("Nautaz Browser")
            .with_app_id("nautaz")
            .with_icon(app_icon()),
        ..Default::default()
    };
    let result = eframe::run_native(
        "Nautaz Browser",
        options,
        Box::new(move |cc| {
            configure_context(&cc.egui_ctx);
            if let Some(theme) = theme_override() {
                cc.egui_ctx.set_theme(theme);
            }
            let logo = load_texture(&cc.egui_ctx, "nautaz-logo", ICON_128);
            let logo_large = load_texture(&cc.egui_ctx, "nautaz-logo-large", ICON_256);
            Ok(Box::new(Viewer {
                engine,
                rx,
                textures: BTreeMap::new(),
                logo,
                logo_large,
                closing: false,
                close_deadline: None,
            }))
        }),
    );
    // The CEF host calls shutdown after this function returns.
    result.map_err(|e| e.to_string())
}
