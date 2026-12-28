//! Spec 044-A: «Informes» / «Reports» settings section — the saved report brands.
//!
//! Top: the brand list (the built-in, read-only «Nautaz» first, then the saved ones with a
//! logo thumbnail and the «Por defecto» chip) and its actions (add, duplicate, delete with
//! a confirmation, use as default, back to Nautaz). Below: the editor of the selected
//! brand (names, website as text, logos by absolute path, footer, report language and the
//! six colors), a preview card of a report header with the resolved brand, and the
//! contrast check. Every change is an `artifacts` brand action run through the host as a
//! cooperative task with `source:"ui"` (spec 016), the same path an agent's command
//! takes; the window never writes the brands file or the logo folder itself (it only
//! reads stored logos to show their thumbnails). Colors and logos are checked live with
//! `previewReportBrand` (debounced) and an adjusted color shows «Se verá como #…» with
//! both swatches, an icon and text.
//!
//! The color popup is a saturation/value square, a hue bar, the hex field with the
//! current swatch and an eyedropper; there is no alpha (brand colors are opaque so the
//! contrast can be guaranteed). egui cannot read the screen, so the eyedropper takes the
//! color of a space: armed, the settings modal steps aside and the next click on a page
//! in the mosaic reads that pixel of the space's OSR frame (what the panel shows); Esc
//! or «Cancelar» gives up. Pure decisions live in [`crate::report_brands_model`] (TDD).

use crate::file_chooser::{self, Chooser};
use crate::file_chooser_model::{self as chooser_model, Outcome};
use crate::i18n::{BrandKey, Locale, tr_brand, tr_brand_n};
use crate::prefs_ui::{row_divider, subheading};
use crate::report_brands_model::{
    self as model, BrandForm, BrandList, Debounce, Field, FormLocale, LogoField, PartyForm,
};
use crate::shell::{Icon, focus_ring, paint_icon, tool_button};
use crate::{FAMILY_BOLD, FAMILY_REGULAR, FAMILY_SEMIBOLD, Viewer, family, fill};
use eframe::egui::{
    self, Color32, CornerRadius, FontId, Rect, Response, RichText, Sense, Stroke, TextureHandle,
    Ui, pos2, vec2,
};
use nautaz_protocol::{
    ArtifactsAction, ArtifactsQuery, BRAND_COLOR_KEYS, BUILTIN_BRAND_ID, CommandError,
    ReportLocale, Response as ProtocolResponse,
};
use nautaz_runtime::window::SharedSurface;
use nautaz_theme as theme;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// The list is read again when the section is shown after this long.
const LIST_TTL: Duration = Duration::from_secs(30);
const THUMB_MAX: usize = 96;
const SWATCH: f32 = 28.0;
const PICKER_WIDTH: f32 = 232.0;

/// A logo thumbnail: the decoded texture (PNG only) and a short description.
struct Thumb {
    texture: Option<TextureHandle>,
    label: String,
    error: bool,
}

/// Window state of the section (the brands themselves live in the host).
#[derive(Default)]
pub(crate) struct BrandsUi {
    list: Option<Result<BrandList, String>>,
    list_at: Option<Instant>,
    list_pending: bool,
    /// Brand shown in the editor.
    selected: Option<String>,
    /// Last `reportBrand` view of `selected`.
    view: Option<Value>,
    view_pending: bool,
    /// What is saved (`None` while creating) and what the person typed.
    baseline: Option<BrandForm>,
    form: Option<BrandForm>,
    /// Edits so far; a preview answers for one generation.
    generation: u64,
    debounce: Debounce,
    preview: Option<(u64, Result<Value, String>)>,
    preview_sent: Option<u64>,
    /// Changes running (buttons wait).
    busy: usize,
    error: Option<String>,
    note: Option<String>,
    /// Brand waiting for the delete confirmation: (id, name).
    confirm_delete: Option<(String, String)>,
    /// Color key the eyedropper is armed for, and its last message.
    eyedropper: Option<String>,
    eyedropper_note: Option<String>,
    /// Hue/saturation/value of each color while its popup is used (keeps the hue of grays).
    hsv: HashMap<usize, [f32; 3]>,
    /// Test hook: open this color's popup next frame.
    open_popup: Option<usize>,
    /// Color whose popup was drawn last frame.
    popup_shown: Option<usize>,
    /// Close the color popups next frame (eyedropper armed, test hook).
    close_popups: bool,
    /// Test hook: scroll this part (`preview`, `colors`, `contrast`) to the top once.
    reveal: Option<String>,
    thumbs: HashMap<String, Thumb>,
    /// «Buscar…»: the system file chooser of the logo fields, the Nautaz window it is
    /// attached to (X11 id) and the last problem: (field, message key, detail).
    chooser: Chooser,
    parent_xid: Option<u32>,
    browse_note: Option<(String, BrandKey, String)>,
}

impl std::fmt::Debug for BrandsUi {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BrandsUi")
            .field("selected", &self.selected)
            .field("busy", &self.busy)
            .finish_non_exhaustive()
    }
}

impl BrandsUi {
    pub(crate) fn with_parent(parent_xid: Option<u32>) -> Self {
        Self {
            parent_xid,
            ..Self::default()
        }
    }

    fn loaded(&self) -> Option<&BrandList> {
        self.list.as_ref().and_then(|l| l.as_ref().ok())
    }

    fn taken(&self) -> Vec<String> {
        self.loaded().map(BrandList::ids).unwrap_or_default()
    }

    fn creating(&self) -> bool {
        self.form.as_ref().is_some_and(|f| f.create)
    }

    fn dirty(&self) -> bool {
        self.form
            .as_ref()
            .is_some_and(|f| f.dirty(self.baseline.as_ref()))
    }

    fn problems(&self) -> Vec<(Field, BrandKey)> {
        match &self.form {
            Some(form) => model::validate(form, &self.taken()),
            None => Vec::new(),
        }
    }

    fn actions(&self) -> model::Actions {
        let empty = BrandList::default();
        let list = self.loaded().unwrap_or(&empty);
        model::actions(
            list,
            self.selected.as_deref(),
            self.creating(),
            self.dirty(),
            self.problems().is_empty(),
            self.busy > 0,
        )
    }

    /// Whether the eyedropper waits for a click on a space.
    pub(crate) fn armed(&self) -> bool {
        self.eyedropper.is_some()
    }

    /// Esc belongs to the delete confirmation or an open color popup, not the settings.
    pub(crate) fn captures_escape(&self, ctx: &egui::Context) -> bool {
        self.confirm_delete.is_some() || egui::Popup::is_any_open(ctx)
    }

    /// A form edit: the preview waits for the debounce.
    fn edited(&mut self) {
        self.generation += 1;
        self.debounce.touch(Instant::now());
        self.note = None;
    }

    /// The form becomes what is saved (and the view answers for its preview).
    fn load_view(&mut self, view: Value) {
        let form = BrandForm::from_view(&view);
        self.generation += 1;
        self.preview = Some((self.generation, Ok(view.clone())));
        self.baseline = Some(form.clone());
        self.form = Some(form);
        self.view = Some(view);
        self.hsv.clear();
    }
}

/// What the `ui.reportBrands` hook does with the engine.
pub(crate) enum BrandsHook {
    Reply(ProtocolResponse),
    Run(Box<ArtifactsQuery>, String),
}

fn query(action: ArtifactsAction, id: Option<&str>) -> Box<ArtifactsQuery> {
    let mut query = ArtifactsQuery::new(action);
    query.id = id.map(str::to_owned);
    Box::new(query)
}

fn rgb(c: [u8; 3]) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}

fn small(ui: &mut Ui, text: &str, color: Color32) {
    ui.add(
        egui::Label::new(
            RichText::new(text)
                .size(12.0)
                .family(family(FAMILY_REGULAR))
                .color(color),
        )
        .wrap(),
    );
}

/// Icon + text line (a state is never color alone).
fn icon_line(ui: &mut Ui, icon: Icon, text: &str, color: Color32) {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
        paint_icon(ui.painter(), rect.center(), icon, color);
        ui.add(
            egui::Label::new(
                RichText::new(text)
                    .size(12.0)
                    .family(family(FAMILY_SEMIBOLD))
                    .color(color),
            )
            .wrap(),
        );
    });
}

fn label(ui: &mut Ui, text: &str, palette: &theme::Theme) {
    ui.label(
        RichText::new(text)
            .size(13.0)
            .family(family(FAMILY_SEMIBOLD))
            .color(fill(palette.text)),
    );
}

/// Labeled single-line field (full width) with its hint and error.
#[allow(clippy::too_many_arguments)]
fn text_field(
    ui: &mut Ui,
    id: (&str, &str),
    title: &str,
    hint: Option<&str>,
    text: &mut String,
    enabled: bool,
    error: Option<&str>,
    palette: &theme::Theme,
) -> Response {
    ui.add_space(6.0);
    label(ui, title, palette);
    let response = ui.add_enabled(
        enabled,
        egui::TextEdit::singleline(text)
            .id_salt(id)
            .desired_width(f32::INFINITY)
            .margin(egui::Margin::symmetric(8, 6)),
    );
    let name = title.to_owned();
    let value = text.clone();
    response
        .widget_info(|| egui::WidgetInfo::text_edit(enabled, String::new(), value.clone(), &name));
    if let Some(hint) = hint {
        small(ui, hint, fill(palette.text_muted));
    }
    if let Some(error) = error {
        icon_line(ui, Icon::Warning, error, fill(palette.danger));
    }
    response
}

fn kb(bytes: u64) -> String {
    if bytes >= 1024 {
        format!("{} KB", bytes.div_ceil(1024))
    } else {
        format!("{bytes} B")
    }
}

/// PNG (any color type) to an RGBA image no larger than `THUMB_MAX` on a side.
fn decode_png(bytes: &[u8]) -> Option<egui::ColorImage> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().ok()?;
    let mut buffer = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buffer).ok()?;
    let (w, h) = (info.width as usize, info.height as usize);
    let data = &buffer[..info.buffer_size()];
    let rgba: Vec<u8> = match info.color_type {
        png::ColorType::Rgba => data.to_vec(),
        png::ColorType::Rgb => data
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[1], p[2], 255])
            .collect(),
        png::ColorType::GrayscaleAlpha => data
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[0], p[0], p[1]])
            .collect(),
        png::ColorType::Grayscale => data.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        png::ColorType::Indexed => return None,
    };
    if w == 0 || h == 0 || rgba.len() < w * h * 4 {
        return None;
    }
    let scale = (w.max(h) as f32 / THUMB_MAX as f32).max(1.0);
    let (tw, th) = (
        ((w as f32 / scale) as usize).max(1),
        ((h as f32 / scale) as usize).max(1),
    );
    let mut out = Vec::with_capacity(tw * th * 4);
    for y in 0..th {
        for x in 0..tw {
            let sx = ((x as f32 * scale) as usize).min(w - 1);
            let sy = ((y as f32 * scale) as usize).min(h - 1);
            let i = (sy * w + sx) * 4;
            out.extend_from_slice(&rgba[i..i + 4]);
        }
    }
    Some(egui::ColorImage::from_rgba_unmultiplied([tw, th], &out))
}

fn load_thumb(ctx: &egui::Context, key: &str, path: &Path, locale: Locale) -> Thumb {
    let unreadable = || Thumb {
        texture: None,
        label: tr_brand(locale, BrandKey::LogoUnreadable).to_owned(),
        error: true,
    };
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return unreadable();
    };
    if !meta.is_file() || meta.len() > nautaz_protocol::MAX_BRAND_LOGO_BYTES {
        return Thumb {
            texture: None,
            label: tr_brand(locale, BrandKey::ErrLogoInvalid).to_owned(),
            error: true,
        };
    }
    let Ok(bytes) = std::fs::read(path) else {
        return unreadable();
    };
    let Ok(mime) = nautaz_protocol::sniff_brand_logo(&bytes) else {
        return Thumb {
            texture: None,
            label: tr_brand(locale, BrandKey::ErrLogoInvalid).to_owned(),
            error: true,
        };
    };
    let format = mime
        .trim_start_matches("image/")
        .trim_end_matches("+xml")
        .to_ascii_uppercase();
    let label = format!("{format} · {}", kb(bytes.len() as u64));
    let texture = (mime == "image/png")
        .then(|| decode_png(&bytes))
        .flatten()
        .map(|image| ctx.load_texture(format!("brand-logo-{key}"), image, Default::default()));
    let label = if texture.is_none() {
        tr_brand_n(locale, BrandKey::LogoNoPreview, label)
    } else {
        label
    };
    Thumb {
        texture,
        label,
        error: false,
    }
}

/// Swatch button of a color (28 × 28, opaque, 1 px border, focus ring).
fn swatch_button(
    ui: &mut Ui,
    id: egui::Id,
    color: Color32,
    name: &str,
    palette: &theme::Theme,
) -> Response {
    let (rect, _) = ui.allocate_exact_size(vec2(SWATCH, SWATCH), Sense::hover());
    let response = ui.interact(rect, id, Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, name));
    let radius = CornerRadius::same(theme::RADIUS_CONTROL);
    ui.painter().rect_filled(rect, radius, color);
    let border = if response.hovered() {
        palette.focus
    } else {
        palette.border
    };
    ui.painter().rect_stroke(
        rect,
        radius,
        Stroke::new(1.0_f32, fill(border)),
        egui::StrokeKind::Inside,
    );
    focus_ring(ui, &response, fill(palette.focus));
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    response.on_hover_text(name)
}

/// Small static swatch (16 × 16) with a border.
fn swatch(ui: &mut Ui, color: Color32, palette: &theme::Theme) {
    let (rect, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(3), color);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(3),
        Stroke::new(1.0_f32, fill(palette.border)),
        egui::StrokeKind::Inside,
    );
}

/// 32 × 32 icon-only button with an accessible name.
fn square_icon_button(
    ui: &mut Ui,
    id: egui::Id,
    icon: Icon,
    name: &str,
    enabled: bool,
    palette: &theme::Theme,
) -> Response {
    let (rect, _) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::hover());
    if !enabled {
        paint_icon(ui.painter(), rect.center(), icon, fill(palette.text_muted));
        let response = ui.interact(rect, id, Sense::hover());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, false, name));
        return response.on_hover_text(name);
    }
    crate::shell::icon_button(
        ui,
        rect,
        id,
        icon,
        name,
        fill(palette.text),
        fill(palette.surface_muted),
        fill(palette.focus),
    )
}

/// What the color popup asks for.
#[derive(Default)]
struct PickerOut {
    color: Option<[u8; 3]>,
    eyedropper: bool,
}

/// Saturation/value square, hue bar, hex field with the current swatch and eyedropper.
fn color_picker(
    ui: &mut Ui,
    key: usize,
    hsv: &mut [f32; 3],
    hex: &mut String,
    locale: Locale,
    palette: &theme::Theme,
) -> PickerOut {
    let mut out = PickerOut::default();
    ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
    let width = PICKER_WIDTH;
    // Saturation (x) and value (y) square of the current hue.
    let (square, _) = ui.allocate_exact_size(vec2(width, 150.0), Sense::hover());
    let id = ui.id().with(("brand-sv", key));
    let response = ui.interact(square, id, Sense::click_and_drag());
    let sv_name = tr_brand(locale, BrandKey::PickerSv);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Slider, true, sv_name));
    let n = 16;
    let mut mesh = egui::Mesh::default();
    for i in 0..=n {
        for j in 0..=n {
            let (s, t) = (i as f32 / n as f32, j as f32 / n as f32);
            let color = rgb(model::hsv_to_rgb([hsv[0], s, 1.0 - t]));
            mesh.colored_vertex(
                square.min + vec2(s * square.width(), t * square.height()),
                color,
            );
        }
    }
    for i in 0..n {
        for j in 0..n {
            let a = (i * (n + 1) + j) as u32;
            let b = a + 1;
            let c = a + n as u32 + 1;
            let d = c + 1;
            mesh.add_triangle(a, b, c);
            mesh.add_triangle(b, d, c);
        }
    }
    ui.painter().add(egui::Shape::mesh(mesh));
    ui.painter().rect_stroke(
        square,
        CornerRadius::ZERO,
        Stroke::new(1.0_f32, fill(palette.border)),
        egui::StrokeKind::Outside,
    );
    let mut changed = false;
    if let Some(p) = response.interact_pointer_pos() {
        hsv[1] = ((p.x - square.left()) / square.width()).clamp(0.0, 1.0);
        hsv[2] = 1.0 - ((p.y - square.top()) / square.height()).clamp(0.0, 1.0);
        changed = true;
    }
    if response.has_focus() {
        let (dx, dy) = ui.input(|i| {
            let x = i.key_pressed(egui::Key::ArrowRight) as i32
                - i.key_pressed(egui::Key::ArrowLeft) as i32;
            let y = i.key_pressed(egui::Key::ArrowUp) as i32
                - i.key_pressed(egui::Key::ArrowDown) as i32;
            (x, y)
        });
        if dx != 0 || dy != 0 {
            hsv[1] = (hsv[1] + dx as f32 * 0.02).clamp(0.0, 1.0);
            hsv[2] = (hsv[2] + dy as f32 * 0.02).clamp(0.0, 1.0);
            changed = true;
        }
    }
    let marker = pos2(
        square.left() + hsv[1] * square.width(),
        square.top() + (1.0 - hsv[2]) * square.height(),
    );
    ui.painter()
        .circle_stroke(marker, 6.0, Stroke::new(2.0_f32, Color32::WHITE));
    ui.painter()
        .circle_stroke(marker, 7.5, Stroke::new(1.0_f32, Color32::BLACK));
    focus_ring(ui, &response, fill(palette.focus));
    // Hue bar.
    let (bar, _) = ui.allocate_exact_size(vec2(width, 14.0), Sense::hover());
    let hue_id = ui.id().with(("brand-hue", key));
    let hue = ui.interact(bar, hue_id, Sense::click_and_drag());
    let hue_name = tr_brand(locale, BrandKey::PickerHue);
    hue.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Slider, true, hue_name));
    let mut mesh = egui::Mesh::default();
    let steps = 36;
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let color = rgb(model::hsv_to_rgb([t, 1.0, 1.0]));
        mesh.colored_vertex(pos2(bar.left() + t * bar.width(), bar.top()), color);
        mesh.colored_vertex(pos2(bar.left() + t * bar.width(), bar.bottom()), color);
    }
    for i in 0..steps {
        let a = (i * 2) as u32;
        mesh.add_triangle(a, a + 1, a + 2);
        mesh.add_triangle(a + 1, a + 3, a + 2);
    }
    ui.painter().add(egui::Shape::mesh(mesh));
    if let Some(p) = hue.interact_pointer_pos() {
        hsv[0] = ((p.x - bar.left()) / bar.width()).clamp(0.0, 0.9999);
        changed = true;
    }
    if hue.has_focus() {
        let dx = ui.input(|i| {
            i.key_pressed(egui::Key::ArrowRight) as i32 - i.key_pressed(egui::Key::ArrowLeft) as i32
        });
        if dx != 0 {
            hsv[0] = (hsv[0] + dx as f32 / 72.0).rem_euclid(1.0);
            changed = true;
        }
    }
    let x = bar.left() + hsv[0] * bar.width();
    let knob = Rect::from_center_size(pos2(x, bar.center().y), vec2(6.0, 18.0));
    ui.painter().rect(
        knob,
        CornerRadius::same(2),
        Color32::WHITE,
        Stroke::new(1.0_f32, Color32::BLACK),
        egui::StrokeKind::Outside,
    );
    focus_ring(ui, &hue, fill(palette.focus));
    if changed {
        let color = model::hsv_to_rgb(*hsv);
        *hex = model::to_hex(color);
        out.color = Some(color);
    }
    // Current swatch, hex field and eyedropper.
    ui.horizontal(|ui| {
        let current = model::parse_hex(hex).unwrap_or(model::hsv_to_rgb(*hsv));
        let (rect, _) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::hover());
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(theme::RADIUS_CONTROL),
            rgb(current),
        );
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(theme::RADIUS_CONTROL),
            Stroke::new(1.0_f32, fill(palette.border)),
            egui::StrokeKind::Inside,
        );
        let field = ui.add(
            egui::TextEdit::singleline(hex)
                .id_salt(("brand-picker-hex", key))
                .desired_width(width - 32.0 - 32.0 - 16.0)
                .margin(egui::Margin::symmetric(8, 8))
                .font(FontId::monospace(13.0)),
        );
        let hex_name = tr_brand(locale, BrandKey::PickerHex);
        let value = hex.clone();
        field.widget_info(|| {
            egui::WidgetInfo::text_edit(true, String::new(), value.clone(), hex_name)
        });
        if field.changed()
            && let Some(color) = model::parse_hex(hex)
        {
            *hsv = model::rgb_to_hsv(color);
            out.color = Some(color);
        }
        if square_icon_button(
            ui,
            ui.id().with(("brand-picker-eyedropper", key)),
            Icon::Eyedropper,
            tr_brand(locale, BrandKey::Eyedropper),
            true,
            palette,
        )
        .clicked()
        {
            out.eyedropper = true;
        }
    });
    out
}

/// Report locale of the form (English unless Spanish).
fn report_locale(form: &BrandForm) -> ReportLocale {
    if form.locale.is_spanish() {
        ReportLocale::Es
    } else {
        ReportLocale::En
    }
}

/// The report palette the form resolves to (the same pure function the host uses; logos
/// are not needed for colors).
fn card_palette(form: &BrandForm, dark: bool) -> nautaz_protocol::ReportPalette {
    let light = theme::report_palette(&theme::LIGHT);
    let dark_palette = theme::report_palette(&theme::DARK);
    let mut request = nautaz_protocol::ReportBrandRequest::default();
    for (i, key) in BRAND_COLOR_KEYS.iter().enumerate() {
        if let Some(c) = model::parse_hex(&form.colors[i]) {
            request.colors.insert(
                (*key).to_owned(),
                nautaz_protocol::Rgb::new(c[0], c[1], c[2]),
            );
        }
    }
    match nautaz_protocol::resolve_report_brand(&request, &light, Some(&dark_palette), |_| {
        Err(CommandError::new("NO_LOGO", "colors only"))
    }) {
        Ok(resolved) => match (dark, resolved.dark) {
            (true, Some(dark)) => dark,
            _ => resolved.light,
        },
        Err(_) => light,
    }
}

impl Viewer {
    fn submit_brands(&mut self, query: Box<ArtifactsQuery>, reply: Option<String>) {
        self.mark_brands_pending(&query);
        self.submit_ui(crate::commands::UiJob::Brands { query, reply });
    }

    fn mark_brands_pending(&mut self, query: &ArtifactsQuery) {
        let data = &mut self.brands;
        match query.action {
            ArtifactsAction::ReportBrands => data.list_pending = true,
            ArtifactsAction::ReportBrand => data.view_pending = true,
            ArtifactsAction::PreviewReportBrand => data.preview_sent = Some(data.generation),
            _ => data.busy += 1,
        }
    }

    /// Reads the list when the section is shown (stale or never read) and the selected
    /// brand when the editor has nothing yet.
    pub(crate) fn refresh_brands(&mut self) {
        let data = &self.brands;
        let stale = data.list_at.is_none_or(|at| at.elapsed() > LIST_TTL);
        if stale && !data.list_pending {
            self.submit_brands(query(ArtifactsAction::ReportBrands, None), None);
        }
        let data = &self.brands;
        if data.form.is_none()
            && !data.view_pending
            && let Some(id) = data.selected.clone()
        {
            self.submit_brands(query(ArtifactsAction::ReportBrand, Some(&id)), None);
        }
    }

    fn select_brand(&mut self, id: &str) {
        let data = &mut self.brands;
        data.selected = Some(id.to_owned());
        data.form = None;
        data.baseline = None;
        data.view = None;
        data.preview = None;
        data.error = None;
        data.note = None;
        self.submit_brands(query(ArtifactsAction::ReportBrand, Some(id)), None);
    }

    fn start_form(&mut self, form: BrandForm) {
        let data = &mut self.brands;
        data.selected = Some(form.id.clone());
        data.baseline = None;
        data.view = None;
        data.preview = None;
        data.form = Some(form);
        data.error = None;
        data.edited();
    }

    fn add_brand(&mut self) {
        let locale = self.prefs.locale();
        let form = BrandForm::new_brand(locale, &self.brands.taken());
        self.start_form(form);
    }

    fn duplicate_brand(&mut self) {
        let locale = self.prefs.locale();
        let data = &self.brands;
        let Some(source) = data.form.clone() else {
            return;
        };
        let dir = data.loaded().and_then(BrandList::logo_dir);
        let mut copy = source.duplicate(locale, &data.taken(), dir.as_deref());
        if source.id == BUILTIN_BRAND_ID {
            copy.name = model::duplicate_name(locale, "Nautaz");
            copy.id = model::unique_id(&model::slug_from_name(&copy.name), &data.taken());
        }
        self.start_form(copy);
    }

    /// «Guardar»: `setReportBrand` with what changed.
    fn save_brand(&mut self) -> Option<Box<ArtifactsQuery>> {
        let data = &self.brands;
        let form = data.form.as_ref()?;
        if !data.problems().is_empty() {
            return None;
        }
        let patch = form.patch(data.baseline.as_ref())?;
        let mut q = query(ArtifactsAction::SetReportBrand, Some(&form.id));
        q.brand = Some(patch);
        Some(q)
    }

    fn discard_brand(&mut self) {
        let data = &mut self.brands;
        if data.creating() {
            let fallback = data
                .loaded()
                .map(|l| l.default.clone())
                .unwrap_or_else(|| BUILTIN_BRAND_ID.to_owned());
            self.select_brand(&fallback);
        } else if let Some(view) = data.view.clone() {
            data.load_view(view);
        }
    }

    /// «Restablecer» of one field: `resetReportBrand` on a saved brand, local on a new one.
    fn reset_brand_field(&mut self, field: &str) -> Option<Box<ArtifactsQuery>> {
        let data = &mut self.brands;
        let form = data.form.clone()?;
        if form.create {
            data.form = Some(model::apply_reset(&form, &BrandForm::default(), field));
            data.edited();
            return None;
        }
        let mut q = query(ArtifactsAction::ResetReportBrand, Some(&form.id));
        q.fields = Some(vec![field.to_owned()]);
        Some(q)
    }

    /// Arms the eyedropper for `key`: the settings step aside until a pick or Esc.
    fn arm_eyedropper(&mut self, key: &str) -> bool {
        let locale = self.prefs.locale();
        if self.engine_view.surfaces.is_empty() {
            self.brands.eyedropper_note =
                Some(tr_brand(locale, BrandKey::EyedropperNoSpace).to_owned());
            return false;
        }
        self.brands.eyedropper = Some(key.to_owned());
        self.brands.eyedropper_note = None;
        self.brands.close_popups = true;
        self.view.prefs_open = false;
        true
    }

    fn finish_eyedropper(&mut self, picked: Option<[u8; 3]>) {
        let locale = self.prefs.locale();
        let Some(key) = self.brands.eyedropper.take() else {
            return;
        };
        if let Some(color) = picked {
            let hex = model::to_hex(color);
            if let Some(form) = self.brands.form.as_mut() {
                form.set_color(&key, &hex);
            }
            if let Some(i) = model::color_index(&key) {
                self.brands.hsv.insert(i, model::rgb_to_hsv(color));
            }
            self.brands.edited();
            self.brands.eyedropper_note = Some(tr_brand_n(locale, BrandKey::Picked, hex));
        }
        self.view.prefs_section = crate::settings_nav::Section::Reports;
        self.view.prefs_search.clear();
        self.view.prefs_request = Some(true);
    }

    /// Spec 044-A eyedropper: called for each drawn page image. While armed, a primary
    /// click on the image (with nothing above it) reads that pixel of the frame.
    pub(crate) fn eyedropper_probe(
        &mut self,
        ui: &Ui,
        visible: Rect,
        image: Rect,
        shared: &SharedSurface,
    ) {
        if !self.brands.armed() {
            return;
        }
        let Some(pos) = ui.ctx().pointer_hover_pos() else {
            return;
        };
        if !visible.contains(pos) || !ui.clip_rect().contains(pos) {
            return;
        }
        if ui.ctx().layer_id_at(pos) != Some(ui.layer_id()) {
            return;
        }
        ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
        if !ui.input(|i| i.pointer.primary_clicked()) {
            return;
        }
        let picked = {
            let surface = shared.lock().unwrap();
            let frame = surface.frame();
            model::pixel_at(
                [image.left(), image.top(), image.width(), image.height()],
                (frame.width, frame.height),
                (pos.x, pos.y),
            )
            .and_then(|(x, y)| sample(frame.width, &frame.bgra, x, y))
        };
        match picked {
            Some(color) => self.finish_eyedropper(Some(color)),
            None => {
                self.brands.eyedropper_note =
                    Some(tr_brand(self.prefs.locale(), BrandKey::EyedropperMissed).to_owned());
            }
        }
    }

    /// The eyedropper bar, the delete confirmation and the preview debounce. Call once
    /// per frame after the settings modal.
    pub(crate) fn report_brands_overlays(&mut self, ctx: &egui::Context, locale: Locale) {
        let palette = crate::active_palette(ctx);
        if std::mem::take(&mut self.brands.close_popups) {
            egui::Popup::close_all(ctx);
        }
        self.tick_brand_preview(ctx);
        if let Some(answer) = self.brands.chooser.poll() {
            self.apply_browse(&answer.field, answer.brand.as_deref(), answer.outcome);
        }
        if let Some(key) = self.brands.eyedropper.clone() {
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
                self.finish_eyedropper(None);
            } else {
                self.eyedropper_bar(ctx, &key, locale, &palette);
            }
        }
        self.delete_confirmation(ctx, locale, &palette);
    }

    /// «Buscar…»: opens the system file chooser for a logo field (`issuer`/`recipient`)
    /// on a worker thread; the answer arrives in [`Self::report_brands_overlays`].
    fn browse_logo(&mut self, ctx: &egui::Context, field: &str) -> bool {
        let locale = self.prefs.locale();
        let data = &mut self.brands;
        let Some(form) = &data.form else {
            return false;
        };
        let current = if field == "recipient" {
            form.recipient.logo.text()
        } else {
            form.issuer.logo.text()
        };
        let request = chooser_model::Request {
            title: tr_brand(
                locale,
                if field == "recipient" {
                    BrandKey::BrowseTitleRecipient
                } else {
                    BrandKey::BrowseTitleIssuer
                },
            )
            .to_owned(),
            accept: tr_brand(locale, BrandKey::BrowseAccept).to_owned(),
            wanted: tr_brand(locale, BrandKey::BrowseFilterImages).to_owned(),
            all: tr_brand(locale, BrandKey::BrowseFilterAll).to_owned(),
            start: file_chooser::start_folder(&current),
            parent_xid: data.parent_xid,
            pick: crate::file_chooser_model::Pick::Image,
        };
        let brand = data.selected.clone();
        let opened = data.chooser.open(ctx, field, brand, request);
        if opened {
            data.browse_note = None;
        }
        opened
    }

    /// A chooser answer: a local path fills the field as if typed (the preview and the
    /// checks follow); a cancel leaves it; anything else is a note under the field.
    fn apply_browse(&mut self, field: &str, brand: Option<&str>, outcome: Outcome) {
        let data = &mut self.brands;
        let selected = data.selected.clone();
        let Some(form) = data.form.as_mut() else {
            return;
        };
        if !chooser_model::applies_to(brand, selected.as_deref(), form.id == BUILTIN_BRAND_ID) {
            return;
        }
        let note = |key: BrandKey, detail: String| Some((field.to_owned(), key, detail));
        match outcome {
            Outcome::Picked(path) => {
                let party = if field == "recipient" {
                    &mut form.recipient
                } else {
                    &mut form.issuer
                };
                party.logo = LogoField::Path(path);
                data.browse_note = None;
                data.edited();
            }
            Outcome::Cancelled => {}
            Outcome::NotLocal(scheme) => data.browse_note = note(BrandKey::BrowseNotLocal, scheme),
            Outcome::NotUtf8 => data.browse_note = note(BrandKey::BrowseNotUtf8, String::new()),
            Outcome::Failed(reason) => data.browse_note = note(BrandKey::BrowseFailed, reason),
        }
    }

    fn tick_brand_preview(&mut self, ctx: &egui::Context) {
        let data = &mut self.brands;
        if data.preview_sent.is_some() || data.busy > 0 {
            return;
        }
        match data.debounce.take(Instant::now()) {
            Err(Some(wait)) => ctx.request_repaint_after(wait),
            Err(None) => {}
            Ok(()) => {
                let Some(form) = data.form.clone() else {
                    return;
                };
                if form.id == BUILTIN_BRAND_ID || !data.problems().is_empty() {
                    return;
                }
                let Some(patch) = form.patch(data.baseline.as_ref()) else {
                    return;
                };
                let id = nautaz_protocol::validate_brand_id(&form.id)
                    .is_ok()
                    .then_some(form.id.as_str());
                let mut q = query(ArtifactsAction::PreviewReportBrand, id);
                q.brand = Some(patch);
                self.submit_brands(q, None);
            }
        }
    }

    fn eyedropper_bar(
        &mut self,
        ctx: &egui::Context,
        key: &str,
        locale: Locale,
        palette: &theme::Theme,
    ) {
        let screen = ctx.content_rect();
        let mut cancel = false;
        egui::Area::new(egui::Id::new("nautaz-brand-eyedropper"))
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::CENTER_BOTTOM, vec2(0.0, -56.0))
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(fill(palette.surface))
                    .stroke(Stroke::new(1.0_f32, fill(palette.action)))
                    .corner_radius(CornerRadius::same(theme::RADIUS_PANEL))
                    .inner_margin(egui::Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        ui.set_max_width((screen.width() - 48.0).clamp(200.0, 560.0));
                        ui.horizontal(|ui| {
                            let (rect, _) =
                                ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
                            paint_icon(
                                ui.painter(),
                                rect.center(),
                                Icon::Eyedropper,
                                fill(palette.action),
                            );
                            let name = model::color_label(locale, key);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(tr_brand_n(
                                        locale,
                                        BrandKey::EyedropperStatus,
                                        name,
                                    ))
                                    .size(13.0)
                                    .family(family(FAMILY_SEMIBOLD))
                                    .color(fill(palette.text)),
                                )
                                .wrap(),
                            );
                            cancel = tool_button(
                                ui,
                                None,
                                tr_brand(locale, BrandKey::EyedropperCancel),
                                false,
                                true,
                                tr_brand(locale, BrandKey::EyedropperCancel),
                                palette,
                                false,
                            )
                            .clicked();
                        });
                        if let Some(note) = self.brands.eyedropper_note.clone() {
                            icon_line(ui, Icon::Warning, &note, fill(palette.danger));
                        }
                    });
            });
        if cancel {
            self.finish_eyedropper(None);
        }
    }

    fn delete_confirmation(&mut self, ctx: &egui::Context, locale: Locale, palette: &theme::Theme) {
        let Some((id, name)) = self.brands.confirm_delete.clone() else {
            return;
        };
        let mut confirm = false;
        let mut cancel = false;
        let modal = egui::Modal::new(egui::Id::new("nautaz-brand-delete"))
            .frame(
                egui::Frame::new()
                    .fill(fill(palette.surface))
                    .stroke(Stroke::new(1.0_f32, fill(palette.border)))
                    .corner_radius(CornerRadius::same(theme::RADIUS_PANEL))
                    .inner_margin(egui::Margin::same(24)),
            )
            .show(ctx, |ui| {
                ui.set_max_width(400.0);
                ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                ui.add(
                    egui::Label::new(
                        RichText::new(tr_brand_n(locale, BrandKey::DeleteTitle, &name))
                            .size(18.0)
                            .family(family(FAMILY_BOLD))
                            .color(fill(palette.text)),
                    )
                    .wrap(),
                );
                small(
                    ui,
                    tr_brand(locale, BrandKey::DeleteBody),
                    fill(palette.text_muted),
                );
                ui.add_space(8.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    // Right to left: the destructive action is the rightmost.
                    let delete = tool_button(
                        ui,
                        None,
                        tr_brand(locale, BrandKey::DeleteConfirm),
                        true,
                        true,
                        tr_brand(locale, BrandKey::DeleteTooltip),
                        palette,
                        true,
                    );
                    confirm = delete.clicked();
                    cancel = tool_button(
                        ui,
                        None,
                        tr_brand(locale, BrandKey::Cancel),
                        false,
                        true,
                        tr_brand(locale, BrandKey::Cancel),
                        palette,
                        false,
                    )
                    .clicked();
                    if ui.memory(|m| m.focused().is_none()) {
                        delete.request_focus();
                    }
                });
            });
        if modal.should_close() {
            cancel = true;
        }
        if confirm {
            self.brands.confirm_delete = None;
            self.submit_brands(query(ArtifactsAction::DeleteReportBrand, Some(&id)), None);
        } else if cancel {
            self.brands.confirm_delete = None;
        }
    }

    /// A finished brand task: update the section and, for the hook, print its reply.
    pub(crate) fn finish_brands(
        &mut self,
        query: Box<ArtifactsQuery>,
        reply: Option<String>,
        result: Result<Value, CommandError>,
        took_ms: f64,
    ) {
        let locale = self.prefs.locale();
        let data = &mut self.brands;
        let error_text = |e: &CommandError| model::error_text(locale, &e.code, &e.message);
        let mut reload_view: Option<String> = None;
        match query.action {
            ArtifactsAction::ReportBrands => {
                data.list_pending = false;
                data.list_at = Some(Instant::now());
                data.list = Some(match &result {
                    Ok(value) => model::parse_list(value).ok_or_else(|| "bad list".to_owned()),
                    Err(e) => Err(error_text(e)),
                });
                if let Some(list) = data.loaded() {
                    let keep = data
                        .selected
                        .as_ref()
                        .is_some_and(|id| list.row(id).is_some() || data.creating());
                    if !keep {
                        reload_view = Some(list.default.clone());
                    }
                }
            }
            ArtifactsAction::ReportBrand => {
                data.view_pending = false;
                match &result {
                    Ok(view) if view["id"].as_str() == data.selected.as_deref() => {
                        data.load_view(view.clone());
                    }
                    Ok(_) => {}
                    Err(e) => {
                        data.error = Some(error_text(e));
                        if e.code == "BRAND_NOT_FOUND" {
                            data.list_at = None;
                            reload_view = Some(BUILTIN_BRAND_ID.to_owned());
                        }
                    }
                }
            }
            ArtifactsAction::PreviewReportBrand => {
                let sent = data.preview_sent.take().unwrap_or(0);
                data.preview = Some((sent, result.clone().map_err(|e| error_text(&e))));
            }
            action => {
                data.busy = data.busy.saturating_sub(1);
                match &result {
                    Ok(value) => {
                        data.error = None;
                        if let Some(list) = model::parse_list(&value["brands"]) {
                            data.list = Some(Ok(list));
                            data.list_at = Some(Instant::now());
                        }
                        match action {
                            ArtifactsAction::SetReportBrand => {
                                let name = value["brand"]["name"].as_str().unwrap_or("").to_owned();
                                data.selected = query.id.clone();
                                data.load_view(value["brand"].clone());
                                data.note = Some(tr_brand_n(locale, BrandKey::SavedNote, name));
                            }
                            ArtifactsAction::ResetReportBrand => {
                                let view = value["brand"].clone();
                                let host = BrandForm::from_view(&view);
                                let field = query
                                    .fields
                                    .as_ref()
                                    .and_then(|f| f.first().cloned())
                                    .unwrap_or_default();
                                let current = data.form.clone().unwrap_or_else(|| host.clone());
                                data.load_view(view);
                                data.form = Some(model::apply_reset(&current, &host, &field));
                                data.edited();
                            }
                            ArtifactsAction::DeleteReportBrand => {
                                let name = data
                                    .form
                                    .as_ref()
                                    .map(|f| f.name.clone())
                                    .unwrap_or_default();
                                data.note = Some(tr_brand_n(locale, BrandKey::DeletedNote, name));
                                let next = data
                                    .loaded()
                                    .map(|l| l.default.clone())
                                    .unwrap_or_else(|| BUILTIN_BRAND_ID.to_owned());
                                reload_view = Some(next);
                            }
                            _ => {}
                        }
                    }
                    Err(e) => {
                        data.error = Some(error_text(e));
                        if e.code == "BRAND_NOT_FOUND" {
                            data.list_at = None;
                        }
                    }
                }
            }
        }
        if let Some(id) = reload_view {
            let note = self.brands.note.clone();
            self.select_brand(&id);
            self.brands.note = note;
        }
        match reply {
            Some(id) => {
                let section = self.brands_report();
                let result = match result {
                    Ok(mut value) => {
                        if let Some(object) = value.as_object_mut() {
                            object.insert("section".into(), section);
                        }
                        Ok(value)
                    }
                    Err(error) => {
                        let mut details = error.details.clone().unwrap_or_else(|| json!({}));
                        if details.is_object() {
                            details["section"] = section;
                        }
                        Err(error.with_details(details))
                    }
                };
                let mut response = nautaz_protocol::respond(id, Instant::now(), result);
                response.duration_ms = took_ms;
                if let Ok(line) = serde_json::to_string(&response) {
                    println!("{line}");
                }
            }
            None => {
                if let Err(error) = &result {
                    eprintln!("nautaz desktop: report brands: {}", error.code);
                }
            }
        }
    }

    /// Scrolls the settings content so `part` starts at the top (test hook `reveal`).
    fn reveal_here(&mut self, ui: &mut Ui, part: &str) {
        if self.brands.reveal.as_deref() == Some(part) {
            self.brands.reveal = None;
            ui.scroll_to_cursor(Some(egui::Align::TOP));
        }
    }

    fn thumb(&mut self, ctx: &egui::Context, key: &str, path: Option<PathBuf>) -> Option<&Thumb> {
        if !self.brands.thumbs.contains_key(key) {
            let path = path?;
            let thumb = load_thumb(ctx, key, &path, self.prefs.locale());
            self.brands.thumbs.insert(key.to_owned(), thumb);
        }
        self.brands.thumbs.get(key)
    }

    fn stored_thumb(&mut self, ctx: &egui::Context, sha256: &str) -> Option<&Thumb> {
        let dir = self.brands.loaded().and_then(BrandList::logo_dir);
        let path = dir.and_then(|d| model::stored_logo_path(&d, sha256));
        self.thumb(ctx, &format!("sha:{sha256}"), path)
    }

    /// Settings «Informes»: the brand list, the editor, the preview and the contrast.
    pub(crate) fn reports_section(&mut self, ui: &mut Ui, locale: Locale, palette: &theme::Theme) {
        self.refresh_brands();
        self.brands.chooser.probe(ui.ctx());
        let muted = fill(palette.text_muted);
        small(ui, tr_brand(locale, BrandKey::Intro), muted);
        let list = match &self.brands.list {
            None => {
                ui.add_space(8.0);
                small(ui, tr_brand(locale, BrandKey::Loading), muted);
                return;
            }
            Some(Err(error)) => {
                let text = tr_brand_n(locale, BrandKey::LoadError, error);
                icon_line(ui, Icon::Warning, &text, fill(palette.danger));
                return;
            }
            Some(Ok(list)) => list.clone(),
        };
        subheading(ui, tr_brand(locale, BrandKey::ListHeading), palette);
        let actions = self.brands.actions();
        let mut submit: Vec<Box<ArtifactsQuery>> = Vec::new();
        // Toolbar (wraps on narrow modals).
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
            let add_tip = if actions.add {
                tr_brand(locale, BrandKey::AddTooltip).to_owned()
            } else {
                tr_brand_n(
                    locale,
                    BrandKey::LimitReached,
                    nautaz_protocol::MAX_SAVED_BRANDS,
                )
            };
            if tool_button(
                ui,
                None,
                tr_brand(locale, BrandKey::Add),
                false,
                actions.add,
                &add_tip,
                palette,
                false,
            )
            .clicked()
                && actions.add
            {
                self.add_brand();
            }
            if tool_button(
                ui,
                None,
                tr_brand(locale, BrandKey::Duplicate),
                false,
                actions.duplicate,
                tr_brand(locale, BrandKey::DuplicateTooltip),
                palette,
                false,
            )
            .clicked()
                && actions.duplicate
            {
                self.duplicate_brand();
            }
            if tool_button(
                ui,
                None,
                tr_brand(locale, BrandKey::Delete),
                false,
                actions.delete,
                tr_brand(locale, BrandKey::DeleteTooltip),
                palette,
                false,
            )
            .clicked()
                && actions.delete
                && let Some(form) = &self.brands.form
            {
                self.brands.confirm_delete = Some((form.id.clone(), form.name.clone()));
            }
            if tool_button(
                ui,
                None,
                tr_brand(locale, BrandKey::MakeDefault),
                false,
                actions.make_default,
                tr_brand(locale, BrandKey::MakeDefaultTooltip),
                palette,
                false,
            )
            .clicked()
                && actions.make_default
                && let Some(id) = self.brands.selected.clone()
            {
                submit.push(query(ArtifactsAction::SetDefaultReportBrand, Some(&id)));
            }
            if list.default != BUILTIN_BRAND_ID {
                let enabled = self.brands.busy == 0;
                if tool_button(
                    ui,
                    Some(Icon::Restore),
                    tr_brand(locale, BrandKey::UseNautaz),
                    false,
                    enabled,
                    tr_brand(locale, BrandKey::UseNautazTooltip),
                    palette,
                    false,
                )
                .clicked()
                    && enabled
                {
                    submit.push(query(
                        ArtifactsAction::SetDefaultReportBrand,
                        Some(BUILTIN_BRAND_ID),
                    ));
                }
            }
        });
        ui.add_space(6.0);
        // Rows.
        let creating = self.brands.creating();
        let mut chosen = None;
        for row in &list.rows {
            let selected = !creating && self.brands.selected.as_deref() == Some(row.id.as_str());
            if self.brand_row(ui, row, selected, locale, palette).clicked() {
                chosen = Some(row.id.clone());
            }
        }
        if creating && let Some(form) = self.brands.form.clone() {
            let row = model::BrandRow {
                id: form.id.clone(),
                name: format!("{} · {}", form.name, tr_brand(locale, BrandKey::EditorNew)),
                read_only: false,
                default: false,
                logos: Vec::new(),
                warnings: 0,
                error: None,
            };
            self.brand_row(ui, &row, true, locale, palette);
        }
        if let Some(id) = chosen {
            self.select_brand(&id);
        }
        if list.saved_count() == 0 && !creating {
            ui.add_space(8.0);
            label(ui, tr_brand(locale, BrandKey::EmptyTitle), palette);
            small(ui, tr_brand(locale, BrandKey::EmptyBody), muted);
            ui.add_space(4.0);
            if tool_button(
                ui,
                None,
                tr_brand(locale, BrandKey::Add),
                actions.add,
                actions.add,
                tr_brand(locale, BrandKey::AddTooltip),
                palette,
                true,
            )
            .clicked()
                && actions.add
            {
                self.add_brand();
            }
        }
        if let Some(note) = self
            .brands
            .eyedropper_note
            .clone()
            .filter(|_| !self.brands.armed())
        {
            ui.add_space(4.0);
            icon_line(ui, Icon::Eyedropper, &note, fill(palette.text));
        }
        if let Some(error) = self.brands.error.clone() {
            ui.add_space(4.0);
            icon_line(ui, Icon::Warning, &error, fill(palette.danger));
        }
        if let Some(note) = self.brands.note.clone() {
            ui.add_space(4.0);
            icon_line(ui, Icon::Check, &note, fill(palette.text));
        }
        ui.add_space(12.0);
        row_divider(ui, palette);
        match self.brands.form.clone() {
            None => {
                ui.add_space(8.0);
                small(ui, tr_brand(locale, BrandKey::NothingSelected), muted);
            }
            Some(form) if form.id == BUILTIN_BRAND_ID => self.builtin_editor(ui, locale, palette),
            Some(form) => self.brand_editor(ui, form, locale, palette, &mut submit),
        }
        for q in submit {
            self.submit_brands(q, None);
        }
    }

    /// One 44 px row: thumbnail (or the lock of the built-in brand), name, id, chips.
    fn brand_row(
        &mut self,
        ui: &mut Ui,
        row: &model::BrandRow,
        selected: bool,
        locale: Locale,
        palette: &theme::Theme,
    ) -> Response {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::hover());
        let id = egui::Id::new(("nautaz-brand-row", row.id.as_str()));
        let response = ui.interact(rect, id, Sense::click());
        let mut name = row.name.clone();
        if row.default {
            name = format!("{name}, {}", tr_brand(locale, BrandKey::DefaultChip));
        }
        if row.read_only {
            name = format!("{name}, {}", tr_brand(locale, BrandKey::ReadOnly));
        }
        response.widget_info(|| {
            egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, selected, &name)
        });
        let radius = CornerRadius::same(theme::RADIUS_CONTROL);
        if selected {
            ui.painter().rect(
                rect,
                radius,
                fill(palette.surface_muted),
                Stroke::new(1.0_f32, fill(palette.action)),
                egui::StrokeKind::Inside,
            );
        } else if response.hovered() {
            ui.painter()
                .rect_filled(rect, radius, fill(palette.surface_muted));
        }
        let thumb_rect =
            Rect::from_center_size(pos2(rect.left() + 22.0, rect.center().y), vec2(28.0, 28.0));
        ui.painter()
            .rect_filled(thumb_rect, CornerRadius::same(4), fill(palette.background));
        ui.painter().rect_stroke(
            thumb_rect,
            CornerRadius::same(4),
            Stroke::new(1.0_f32, fill(palette.border)),
            egui::StrokeKind::Inside,
        );
        if row.read_only {
            paint_icon(
                ui.painter(),
                thumb_rect.center(),
                Icon::Lock,
                fill(palette.text),
            );
        } else if let Some(sha) = row.logos.first().cloned() {
            let ctx = ui.ctx().clone();
            match self
                .stored_thumb(&ctx, &sha)
                .and_then(|t| t.texture.as_ref())
            {
                Some(texture) => paint_texture(ui, texture, thumb_rect.shrink(2.0)),
                None => paint_icon(
                    ui.painter(),
                    thumb_rect.center(),
                    Icon::Report,
                    fill(palette.text_muted),
                ),
            }
        } else {
            paint_icon(
                ui.painter(),
                thumb_rect.center(),
                Icon::Report,
                fill(palette.text_muted),
            );
        }
        // Chips from the right.
        let mut right = rect.right() - 8.0;
        let chip = |ui: &mut Ui, right: &mut f32, icon: Icon, text: &str, ink: Color32| {
            let galley = ui.painter().layout_no_wrap(
                text.to_owned(),
                FontId::new(12.0, family(FAMILY_SEMIBOLD)),
                ink,
            );
            let width = galley.size().x + 30.0;
            let chip = Rect::from_min_max(
                pos2(*right - width, rect.center().y - 11.0),
                pos2(*right, rect.center().y + 11.0),
            );
            ui.painter().rect(
                chip,
                CornerRadius::same(theme::RADIUS_CONTROL),
                fill(palette.surface),
                Stroke::new(1.0_f32, ink),
                egui::StrokeKind::Inside,
            );
            paint_icon(
                ui.painter(),
                pos2(chip.left() + 13.0, chip.center().y),
                icon,
                ink,
            );
            ui.painter().galley(
                pos2(chip.left() + 23.0, chip.center().y - galley.size().y / 2.0),
                galley,
                ink,
            );
            *right = chip.left() - 6.0;
        };
        if row.default {
            chip(
                ui,
                &mut right,
                Icon::Check,
                tr_brand(locale, BrandKey::DefaultChip),
                fill(palette.action),
            );
        }
        if row.read_only {
            chip(
                ui,
                &mut right,
                Icon::Lock,
                tr_brand(locale, BrandKey::ReadOnly),
                fill(palette.text_muted),
            );
        }
        if let Some(code) = &row.error {
            let text = tr_brand_n(locale, BrandKey::RowError, code);
            chip(ui, &mut right, Icon::Warning, &text, fill(palette.danger));
        } else if row.warnings > 0 {
            let text = tr_brand_n(locale, BrandKey::RowWarnings, row.warnings);
            chip(ui, &mut right, Icon::Warning, &text, fill(palette.warning));
        }
        let text_left = thumb_rect.right() + 10.0;
        let width = (right - text_left).max(24.0);
        let title = crate::shell::elided(
            ui,
            &row.name,
            FontId::new(14.0, family(FAMILY_SEMIBOLD)),
            fill(palette.text),
            width,
        );
        ui.painter()
            .galley(pos2(text_left, rect.top() + 6.0), title, fill(palette.text));
        let id_text = crate::shell::elided(
            ui,
            &row.id,
            FontId::new(12.0, family(FAMILY_REGULAR)),
            fill(palette.text_muted),
            width,
        );
        ui.painter().galley(
            pos2(text_left, rect.top() + 25.0),
            id_text,
            fill(palette.text_muted),
        );
        focus_ring(ui, &response, fill(palette.focus));
        if response.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        self.claim_first_focus(&response);
        response
    }

    fn builtin_editor(&mut self, ui: &mut Ui, locale: Locale, palette: &theme::Theme) {
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Nautaz")
                    .size(16.0)
                    .family(family(FAMILY_BOLD))
                    .color(fill(palette.text)),
            );
            ui.add_space(8.0);
            icon_line(
                ui,
                Icon::Lock,
                tr_brand(locale, BrandKey::ReadOnly),
                fill(palette.text_muted),
            );
        });
        small(
            ui,
            tr_brand(locale, BrandKey::BuiltinNote),
            fill(palette.text_muted),
        );
        let form = self.brands.form.clone().unwrap_or_default();
        self.preview_card(ui, &form, locale, palette);
        self.contrast_block(ui, locale, palette);
    }

    #[allow(clippy::vec_box)]
    fn brand_editor(
        &mut self,
        ui: &mut Ui,
        mut form: BrandForm,
        locale: Locale,
        palette: &theme::Theme,
        submit: &mut Vec<Box<ArtifactsQuery>>,
    ) {
        let before = form.clone();
        let problems = self.brands.problems();
        let problem = |field: Field| {
            problems
                .iter()
                .find(|(f, _)| *f == field)
                .map(|(_, key)| tr_brand(locale, *key))
        };
        let actions = self.brands.actions();
        let busy = self.brands.busy > 0;
        // Heading, state and the two buttons (kept at the top: the form is long).
        ui.add_space(12.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new(&form.name)
                    .size(16.0)
                    .family(family(FAMILY_BOLD))
                    .color(fill(palette.text)),
            );
            ui.add_space(8.0);
            let (icon, key, color) = if busy {
                (Icon::Refresh, BrandKey::Working, palette.text_muted)
            } else if form.create {
                (Icon::Info, BrandKey::EditorNew, palette.warning)
            } else if actions.discard {
                (Icon::Info, BrandKey::Unsaved, palette.warning)
            } else {
                (Icon::Check, BrandKey::SavedState, palette.text_muted)
            };
            icon_line(ui, icon, tr_brand(locale, key), fill(color));
        });
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
            let tip = if actions.save {
                tr_brand(locale, BrandKey::SaveTooltip)
            } else if !problems.is_empty() {
                tr_brand(locale, BrandKey::SaveInvalid)
            } else {
                tr_brand(locale, BrandKey::SaveNothing)
            };
            if tool_button(
                ui,
                Some(Icon::Check),
                tr_brand(locale, BrandKey::Save),
                actions.save,
                actions.save,
                tip,
                palette,
                true,
            )
            .clicked()
                && actions.save
                && let Some(q) = self.save_brand()
            {
                submit.push(q);
            }
            if tool_button(
                ui,
                None,
                tr_brand(locale, BrandKey::Discard),
                false,
                actions.discard,
                tr_brand(locale, BrandKey::DiscardTooltip),
                palette,
                false,
            )
            .clicked()
                && actions.discard
            {
                self.discard_brand();
            }
        });
        if !problems.is_empty() {
            icon_line(
                ui,
                Icon::Warning,
                tr_brand(locale, BrandKey::SaveInvalid),
                fill(palette.danger),
            );
        }
        self.preview_card(ui, &form, locale, palette);
        // Names.
        let mut reset: Option<String> = None;
        text_field(
            ui,
            ("brand", "name"),
            tr_brand(locale, BrandKey::FieldName),
            None,
            &mut form.name,
            !busy,
            problem(Field::Name),
            palette,
        );
        let id_hint = tr_brand_n(locale, BrandKey::FieldIdHint, &form.id);
        text_field(
            ui,
            ("brand", "id"),
            tr_brand(locale, BrandKey::FieldId),
            Some(&id_hint),
            &mut form.id,
            form.create && !busy,
            problem(Field::Id),
            palette,
        );
        // Issuer and recipient.
        for (recipient, heading, hint, field_name, field_url, field_logo) in [
            (
                false,
                BrandKey::IssuerHeading,
                BrandKey::IssuerHint,
                Field::IssuerName,
                Field::IssuerUrl,
                Field::IssuerLogo,
            ),
            (
                true,
                BrandKey::RecipientHeading,
                BrandKey::RecipientHint,
                Field::RecipientName,
                Field::RecipientUrl,
                Field::RecipientLogo,
            ),
        ] {
            let field = if recipient { "recipient" } else { "issuer" };
            if !recipient {
                self.reveal_here(ui, "logos");
            }
            subheading(ui, tr_brand(locale, heading), palette);
            small(ui, tr_brand(locale, hint), fill(palette.text_muted));
            let mut party = if recipient {
                form.recipient.clone()
            } else {
                form.issuer.clone()
            };
            text_field(
                ui,
                (field, "name"),
                tr_brand(locale, BrandKey::PartyName),
                None,
                &mut party.name,
                !busy,
                problem(field_name),
                palette,
            );
            text_field(
                ui,
                (field, "url"),
                tr_brand(locale, BrandKey::PartyUrl),
                Some(tr_brand(locale, BrandKey::PartyUrlHint)),
                &mut party.url,
                !busy,
                problem(field_url),
                palette,
            );
            self.logo_field(
                ui,
                field,
                &mut party,
                !busy,
                problem(field_logo),
                locale,
                palette,
            );
            if !form.create || !party.is_empty() {
                let saved = self.brands.baseline.as_ref().is_some_and(|b| {
                    !(if recipient { &b.recipient } else { &b.issuer }).is_empty()
                });
                if (saved || !party.is_empty())
                    && reset_button(ui, ("reset", field), locale, palette, !busy).clicked()
                {
                    reset = Some(field.to_owned());
                }
            }
            if recipient {
                form.recipient = party;
            } else {
                form.issuer = party;
            }
        }
        // Footer and report language.
        subheading(ui, tr_brand(locale, BrandKey::FieldFooter), palette);
        text_field(
            ui,
            ("brand", "footer"),
            tr_brand(locale, BrandKey::FieldFooter),
            Some(tr_brand(locale, BrandKey::FooterHint)),
            &mut form.footer,
            !busy,
            problem(Field::Footer),
            palette,
        );
        ui.add_space(6.0);
        label(ui, tr_brand(locale, BrandKey::FieldLocale), palette);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
            for (value, key) in [
                (FormLocale::Default, BrandKey::LocaleEn),
                (FormLocale::Es, BrandKey::LocaleEs),
            ] {
                let selected = form.locale.is_spanish() == value.is_spanish();
                if tool_button(
                    ui,
                    None,
                    tr_brand(locale, key),
                    selected,
                    !busy,
                    tr_brand(locale, BrandKey::FieldLocale),
                    palette,
                    false,
                )
                .clicked()
                    && !busy
                    && !selected
                {
                    form.locale = value;
                }
            }
        });
        // Colors.
        self.reveal_here(ui, "colors");
        subheading(ui, tr_brand(locale, BrandKey::ColorsHeading), palette);
        small(
            ui,
            tr_brand(locale, BrandKey::ColorsHint),
            fill(palette.text_muted),
        );
        let adjustments = self
            .current_preview()
            .map(|v| model::parse_adjustments(&v))
            .unwrap_or_default();
        let used = self.current_preview();
        let mut arm: Option<String> = None;
        for (i, key) in BRAND_COLOR_KEYS.iter().enumerate() {
            ui.add_space(6.0);
            row_divider(ui, palette);
            ui.add_space(6.0);
            let shown = model::parse_hex(&form.colors[i]).or_else(|| {
                used.as_ref().and_then(|v| {
                    v["fields"]["colors"][key]["used"]
                        .as_str()
                        .and_then(model::parse_hex)
                })
            });
            let default_color = form.colors[i].trim().is_empty();
            let outcome = self.color_row(
                ui,
                i,
                key,
                &mut form.colors[i],
                shown,
                default_color,
                !busy,
                problem(Field::Color(i)),
                locale,
                palette,
            );
            if outcome.eyedropper {
                arm = Some((*key).to_owned());
            }
            if outcome.reset {
                reset = Some(format!("colors.{key}"));
            }
            if let Some(adjusted) = adjustments.iter().find(|a| a.color == *key) {
                adjustment_line(ui, adjusted, locale, palette);
            }
        }
        // Reserved status colors re-shaded by the brand (never repainted).
        for adjusted in adjustments
            .iter()
            .filter(|a| model::color_index(&a.color).is_none())
        {
            adjustment_line(ui, adjusted, locale, palette);
        }
        self.contrast_block(ui, locale, palette);
        if form != before {
            self.brands.form = Some(form);
            self.brands.edited();
        }
        if let Some(field) = reset
            && let Some(q) = self.reset_brand_field(&field)
        {
            submit.push(q);
        }
        if let Some(key) = arm {
            self.arm_eyedropper(&key);
        }
    }

    /// Preview of the current generation (or the saved view when nothing changed).
    fn current_preview(&self) -> Option<Value> {
        match &self.brands.preview {
            Some((_, Ok(view))) => Some(view.clone()),
            _ => None,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn logo_field(
        &mut self,
        ui: &mut Ui,
        field: &str,
        party: &mut PartyForm,
        enabled: bool,
        error: Option<&str>,
        locale: Locale,
        palette: &theme::Theme,
    ) {
        ui.add_space(6.0);
        label(ui, tr_brand(locale, BrandKey::PartyLogo), palette);
        let ctx = ui.ctx().clone();
        let backend = self.brands.chooser.backend();
        let open_field = self.brands.chooser.open_field().map(str::to_owned);
        let open_field = open_field.as_deref();
        let note = self.brands.browse_note.clone();
        let mut browse = false;
        let mut typed = false;
        let (thumb_key, path) = match &party.logo {
            LogoField::Stored { sha256, .. } => {
                let dir = self.brands.loaded().and_then(BrandList::logo_dir);
                (
                    Some(format!("sha:{sha256}")),
                    dir.and_then(|d| model::stored_logo_path(&d, sha256)),
                )
            }
            LogoField::Path(p) if p.starts_with('/') => {
                let mtime = std::fs::metadata(p).and_then(|m| m.modified()).ok();
                (Some(format!("path:{p}:{mtime:?}")), Some(PathBuf::from(p)))
            }
            _ => (None, None),
        };
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(40.0, 40.0), Sense::hover());
            ui.painter()
                .rect_filled(rect, CornerRadius::same(4), fill(palette.background));
            ui.painter().rect_stroke(
                rect,
                CornerRadius::same(4),
                Stroke::new(1.0_f32, fill(palette.border)),
                egui::StrokeKind::Inside,
            );
            let mut caption = None;
            if let Some(key) = &thumb_key {
                if let Some(thumb) = self.thumb(&ctx, key, path.clone()) {
                    match &thumb.texture {
                        Some(texture) => paint_texture(ui, texture, rect.shrink(3.0)),
                        None => paint_icon(
                            ui.painter(),
                            rect.center(),
                            Icon::Report,
                            fill(palette.text_muted),
                        ),
                    }
                    caption = Some((thumb.label.clone(), thumb.error));
                }
            } else {
                paint_icon(
                    ui.painter(),
                    rect.center(),
                    Icon::Report,
                    fill(palette.text_muted),
                );
            }
            ui.vertical(|ui| {
                let mut text = party.logo.text();
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let browse_label = tr_brand(locale, BrandKey::Browse);
                    let browse_width = ui
                        .painter()
                        .layout_no_wrap(
                            browse_label.to_owned(),
                            FontId::new(13.0, family(FAMILY_SEMIBOLD)),
                            Color32::WHITE,
                        )
                        .size()
                        .x
                        + 42.0;
                    let response = ui.add_enabled(
                        enabled,
                        egui::TextEdit::singleline(&mut text)
                            .id_salt((field, "logo"))
                            .hint_text("/home/…/logo.png")
                            .desired_width((ui.available_width() - browse_width - 46.0).max(120.0))
                            .margin(egui::Margin::symmetric(8, 6)),
                    );
                    let name = format!("{} ({field})", tr_brand(locale, BrandKey::PartyLogo));
                    let value = text.clone();
                    response.widget_info(|| {
                        egui::WidgetInfo::text_edit(enabled, String::new(), value.clone(), &name)
                    });
                    if response.changed() {
                        typed = true;
                        party.logo = if text.trim().is_empty() {
                            LogoField::None
                        } else {
                            LogoField::Path(text.clone())
                        };
                    }
                    let (can_browse, tip) = match (backend, open_field) {
                        (None, _) => (false, BrandKey::BrowseChecking),
                        (Some(None), _) => (false, BrandKey::BrowseUnavailable),
                        (Some(Some(_)), Some(_)) => (false, BrandKey::BrowseOpen),
                        (Some(Some(_)), None) => (enabled, BrandKey::BrowseTooltip),
                    };
                    let clicked = ui
                        .push_id((field, "browse"), |ui| {
                            tool_button(
                                ui,
                                Some(Icon::Folder),
                                browse_label,
                                false,
                                can_browse,
                                tr_brand(locale, tip),
                                palette,
                                false,
                            )
                        })
                        .inner
                        .clicked();
                    if clicked && can_browse {
                        browse = true;
                    }
                });
                if open_field == Some(field) {
                    icon_line(
                        ui,
                        Icon::Info,
                        tr_brand(locale, BrandKey::BrowseOpen),
                        fill(palette.text_muted),
                    );
                } else if backend == Some(None) {
                    small(
                        ui,
                        tr_brand(locale, BrandKey::BrowseUnavailable),
                        fill(palette.text_muted),
                    );
                }
                if let Some((note_field, key, detail)) = &note
                    && note_field == field
                {
                    icon_line(
                        ui,
                        Icon::Warning,
                        &tr_brand_n(locale, *key, detail),
                        fill(palette.danger),
                    );
                }
                match (&party.logo, caption) {
                    (
                        LogoField::Stored {
                            mime,
                            bytes,
                            sha256,
                            ..
                        },
                        _,
                    ) => {
                        let format = mime
                            .trim_start_matches("image/")
                            .trim_end_matches("+xml")
                            .to_ascii_uppercase();
                        let short: String = sha256.chars().take(12).collect();
                        small(
                            ui,
                            &tr_brand_n(
                                locale,
                                BrandKey::LogoStored,
                                format!("{format} · {} · {short}", kb(*bytes)),
                            ),
                            fill(palette.text_muted),
                        );
                    }
                    (LogoField::Path(_), Some((text, true))) => {
                        icon_line(ui, Icon::Warning, &text, fill(palette.danger))
                    }
                    (LogoField::Path(_), Some((text, false))) => {
                        small(ui, &text, fill(palette.text_muted))
                    }
                    _ => small(
                        ui,
                        tr_brand(locale, BrandKey::LogoHint),
                        fill(palette.text_muted),
                    ),
                }
            });
        });
        if !party.logo.is_none()
            && tool_button(
                ui,
                None,
                tr_brand(locale, BrandKey::LogoRemove),
                false,
                enabled,
                tr_brand(locale, BrandKey::LogoRemove),
                palette,
                false,
            )
            .clicked()
            && enabled
        {
            party.logo = LogoField::None;
        }
        if let Some(error) = error {
            icon_line(ui, Icon::Warning, error, fill(palette.danger));
        }
        if typed
            && self
                .brands
                .browse_note
                .as_ref()
                .is_some_and(|(f, _, _)| f == field)
        {
            self.brands.browse_note = None;
        }
        if browse {
            self.browse_logo(&ctx, field);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn color_row(
        &mut self,
        ui: &mut Ui,
        index: usize,
        key: &str,
        text: &mut String,
        shown: Option<[u8; 3]>,
        default_color: bool,
        enabled: bool,
        error: Option<&str>,
        locale: Locale,
        palette: &theme::Theme,
    ) -> ColorRowOut {
        let mut out = ColorRowOut::default();
        let name = model::color_label(locale, key);
        let source = if default_color {
            tr_brand(locale, BrandKey::ColorDefault)
        } else {
            tr_brand(locale, BrandKey::ColorCustom)
        };
        let shown_hex = shown.map(model::to_hex).unwrap_or_default();
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
            let color = shown.map_or(fill(palette.surface), rgb);
            let popup_id = egui::Id::new(("nautaz-brand-color-popup", index));
            if self.brands.open_popup == Some(index) {
                self.brands.open_popup = None;
                egui::Popup::open_id(ui.ctx(), popup_id);
            }
            let swatch_name = format!(
                "{}: {name} {shown_hex}",
                tr_brand(locale, BrandKey::SwatchTooltip)
            );
            let swatch = swatch_button(
                ui,
                egui::Id::new(("nautaz-brand-swatch", index)),
                color,
                &swatch_name,
                palette,
            );
            let mut hsv = *self
                .brands
                .hsv
                .entry(index)
                .or_insert_with(|| model::rgb_to_hsv(shown.unwrap_or([0x23, 0x6F, 0x7A])));
            if let Some(current) = model::parse_hex(text)
                && model::hsv_to_rgb(hsv) != current
            {
                hsv = model::rgb_to_hsv(current);
            }
            let mut hex = if text.trim().is_empty() {
                shown_hex.clone()
            } else {
                text.clone()
            };
            let popup = egui::Popup::menu(&swatch)
                .id(popup_id)
                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                .frame(
                    egui::Frame::new()
                        .fill(fill(palette.surface))
                        .stroke(Stroke::new(1.0_f32, fill(palette.border)))
                        .corner_radius(CornerRadius::same(theme::RADIUS_PANEL))
                        .inner_margin(egui::Margin::same(12)),
                )
                .show(|ui| color_picker(ui, index, &mut hsv, &mut hex, locale, palette));
            self.brands.hsv.insert(index, hsv);
            if let Some(inner) = popup {
                self.brands.popup_shown = Some(index);
                if enabled && let Some(color) = inner.inner.color {
                    *text = model::to_hex(color);
                }
                if inner.inner.eyedropper {
                    out.eyedropper = true;
                }
            } else if self.brands.popup_shown == Some(index) {
                self.brands.popup_shown = None;
            }
            if square_icon_button(
                ui,
                egui::Id::new(("nautaz-brand-eyedropper", index)),
                Icon::Eyedropper,
                &format!("{}: {name}", tr_brand(locale, BrandKey::Eyedropper)),
                enabled,
                palette,
            )
            .clicked()
                && enabled
            {
                out.eyedropper = true;
            }
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.label(
                    RichText::new(&name)
                        .size(13.0)
                        .family(family(FAMILY_SEMIBOLD))
                        .color(fill(palette.text)),
                );
                ui.label(
                    RichText::new(format!("{source} · {shown_hex}"))
                        .size(12.0)
                        .family(family(FAMILY_REGULAR))
                        .color(fill(palette.text_muted)),
                );
            });
        });
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
            ui.add_space(SWATCH + 6.0 + 32.0 + 6.0);
            let response = ui.add_enabled(
                enabled,
                egui::TextEdit::singleline(text)
                    .id_salt(("brand-color", index))
                    .hint_text(&shown_hex)
                    .desired_width(96.0)
                    .margin(egui::Margin::symmetric(8, 6))
                    .font(FontId::monospace(13.0)),
            );
            let value = text.clone();
            let field_name = format!("{name} (hex)");
            response.widget_info(|| {
                egui::WidgetInfo::text_edit(enabled, String::new(), value.clone(), &field_name)
            });
            if !default_color
                && reset_button(ui, ("reset-color", key), locale, palette, enabled).clicked()
            {
                out.reset = true;
            }
        });
        if let Some(error) = error {
            icon_line(ui, Icon::Warning, error, fill(palette.danger));
        }
        out
    }

    fn contrast_block(&mut self, ui: &mut Ui, locale: Locale, palette: &theme::Theme) {
        self.reveal_here(ui, "contrast");
        subheading(ui, tr_brand(locale, BrandKey::ContrastHeading), palette);
        small(
            ui,
            tr_brand(locale, BrandKey::ContrastHint),
            fill(palette.text_muted),
        );
        let current = self
            .brands
            .preview
            .as_ref()
            .is_some_and(|(g, _)| *g == self.brands.generation);
        match &self.brands.preview {
            Some((_, Err(error))) => {
                let text = tr_brand_n(locale, BrandKey::PreviewError, error);
                icon_line(ui, Icon::Warning, &text, fill(palette.danger));
            }
            Some((_, Ok(view))) => {
                if !current {
                    small(
                        ui,
                        tr_brand(locale, BrandKey::ContrastPending),
                        fill(palette.text_muted),
                    );
                }
                for row in model::parse_contrast(view) {
                    ui.horizontal(|ui| {
                        let (icon, key, color) = if row.pass {
                            (Icon::Check, BrandKey::ContrastPass, palette.text)
                        } else {
                            (Icon::Warning, BrandKey::ContrastFail, palette.danger)
                        };
                        let (rect, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
                        paint_icon(ui.painter(), rect.center(), icon, fill(color));
                        let ratio = ratio_text(locale, row.ratio);
                        let min = ratio_text(locale, row.min);
                        ui.add(
                            egui::Label::new(
                                RichText::new(format!(
                                    "{} · {ratio} ({} {min}) · {}",
                                    model::pair_label(locale, &row.pair),
                                    "≥",
                                    tr_brand(locale, key)
                                ))
                                .size(12.0)
                                .family(family(FAMILY_REGULAR))
                                .color(fill(color)),
                            )
                            .wrap(),
                        );
                    });
                }
            }
            None => small(
                ui,
                tr_brand(locale, BrandKey::ContrastPending),
                fill(palette.text_muted),
            ),
        }
    }

    /// A report header drawn with the resolved brand: band, names, logos, status chips,
    /// footer and the Nautaz credit.
    fn preview_card(
        &mut self,
        ui: &mut Ui,
        form: &BrandForm,
        locale: Locale,
        palette: &theme::Theme,
    ) {
        self.reveal_here(ui, "preview");
        subheading(ui, tr_brand(locale, BrandKey::PreviewHeading), palette);
        let dark = ui.ctx().theme() == egui::Theme::Dark && form.id == BUILTIN_BRAND_ID;
        let p = card_palette(form, dark);
        let report = report_locale(form);
        let ui_locale = if report == ReportLocale::Es {
            Locale::Es
        } else {
            Locale::En
        };
        let width = ui.available_width();
        let (rect, _) = ui.allocate_exact_size(vec2(width, 150.0), Sense::hover());
        let response = ui.interact(rect, ui.id().with("brand-preview-card"), Sense::hover());
        let card_name = format!(
            "{}: {}",
            tr_brand(locale, BrandKey::PreviewHeading),
            if form.issuer.name.trim().is_empty() {
                "Nautaz"
            } else {
                form.issuer.name.trim()
            }
        );
        response
            .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, &card_name));
        let painter = ui.painter().with_clip_rect(rect);
        let radius = CornerRadius::same(theme::RADIUS_PANEL);
        painter.rect(
            rect,
            radius,
            fill(p.background),
            Stroke::new(1.0_f32, fill(palette.border)),
            egui::StrokeKind::Inside,
        );
        // Primary band and the accent mark.
        let band = Rect::from_min_size(rect.min, vec2(rect.width(), 6.0));
        painter.rect_filled(
            band,
            CornerRadius {
                nw: theme::RADIUS_PANEL,
                ne: theme::RADIUS_PANEL,
                sw: 0,
                se: 0,
            },
            fill(p.primary),
        );
        let inner = rect.shrink2(vec2(14.0, 12.0));
        let header = Rect::from_min_size(
            pos2(inner.left(), band.bottom() + 8.0),
            vec2(inner.width(), 44.0),
        );
        painter.rect(
            header,
            CornerRadius::same(theme::RADIUS_CONTROL),
            fill(p.surface),
            Stroke::new(1.0_f32, fill(p.border)),
            egui::StrokeKind::Inside,
        );
        let ctx = ui.ctx().clone();
        // Issuer (logo + name) on the left.
        let mut x = header.left() + 8.0;
        let logo_rect = Rect::from_min_size(pos2(x, header.center().y - 14.0), vec2(28.0, 28.0));
        let issuer_logo = self.form_logo_texture(&ctx, &form.issuer);
        if let Some(texture) = issuer_logo {
            paint_texture_on(&painter, &texture, logo_rect);
            x = logo_rect.right() + 8.0;
        }
        let issuer = if form.issuer.name.trim().is_empty() {
            "Nautaz".to_owned()
        } else {
            form.issuer.name.trim().to_owned()
        };
        let recipient_logo = self.form_logo_texture(&ctx, &form.recipient);
        let recipient = (!form.recipient.name.trim().is_empty())
            .then(|| tr_brand_n(ui_locale, BrandKey::PreviewFor, form.recipient.name.trim()));
        let right_reserved = if recipient.is_some() {
            header.width() * 0.45
        } else {
            0.0
        };
        let name = crate::shell::elided(
            ui,
            &issuer,
            FontId::new(14.0, family(FAMILY_BOLD)),
            fill(p.text),
            (header.right() - right_reserved - x - 8.0).max(24.0),
        );
        painter.galley(
            pos2(x, header.center().y - name.size().y / 2.0),
            name,
            fill(p.text),
        );
        if let Some(recipient) = recipient {
            let mut rx = header.right() - 8.0;
            if let Some(texture) = recipient_logo {
                let r = Rect::from_min_size(
                    pos2(rx - 28.0, header.center().y - 14.0),
                    vec2(28.0, 28.0),
                );
                paint_texture_on(&painter, &texture, r);
                rx = r.left() - 8.0;
            }
            let galley = crate::shell::elided(
                ui,
                &recipient,
                FontId::new(12.0, family(FAMILY_SEMIBOLD)),
                fill(p.text_muted),
                right_reserved - 44.0,
            );
            painter.galley(
                pos2(
                    rx - galley.size().x,
                    header.center().y - galley.size().y / 2.0,
                ),
                galley,
                fill(p.text_muted),
            );
        }
        // Title with the accent mark, then the status chips.
        let title_y = header.bottom() + 10.0;
        painter.rect_filled(
            Rect::from_min_size(pos2(inner.left(), title_y + 2.0), vec2(4.0, 16.0)),
            CornerRadius::same(2),
            fill(p.accent),
        );
        let title = crate::shell::elided(
            ui,
            tr_brand(ui_locale, BrandKey::PreviewTitle),
            FontId::new(15.0, family(FAMILY_BOLD)),
            fill(p.text),
            inner.width() * 0.45,
        );
        let title_w = title.size().x;
        painter.galley(pos2(inner.left() + 10.0, title_y), title, fill(p.text));
        let mut cx = inner.left() + 10.0 + title_w + 12.0;
        for (status, icon, color) in [
            ("pass", Icon::Check, p.pass),
            ("fail", Icon::Close, p.danger),
        ] {
            let text = nautaz_protocol::report_status_label(report, status);
            let galley = painter.layout_no_wrap(
                text.to_owned(),
                FontId::new(12.0, family(FAMILY_SEMIBOLD)),
                fill(color),
            );
            let chip = Rect::from_min_size(pos2(cx, title_y), vec2(galley.size().x + 28.0, 20.0));
            if chip.right() > inner.right() {
                break;
            }
            painter.rect(
                chip,
                CornerRadius::same(theme::RADIUS_CONTROL),
                fill(p.surface),
                Stroke::new(1.0_f32, fill(color)),
                egui::StrokeKind::Inside,
            );
            paint_icon(
                &painter,
                pos2(chip.left() + 11.0, chip.center().y),
                icon,
                fill(color),
            );
            painter.galley(
                pos2(chip.left() + 21.0, chip.center().y - galley.size().y / 2.0),
                galley,
                fill(color),
            );
            cx = chip.right() + 6.0;
        }
        // Primary sample (a link-like step reference) and the footer line.
        let link_y = title_y + 26.0;
        let link = painter.layout_no_wrap(
            "#3 ›".to_owned(),
            FontId::new(12.0, family(FAMILY_SEMIBOLD)),
            fill(p.primary),
        );
        painter.galley(pos2(inner.left() + 10.0, link_y), link, fill(p.primary));
        let footer_y = rect.bottom() - 22.0;
        painter.line_segment(
            [
                pos2(inner.left(), footer_y - 4.0),
                pos2(inner.right(), footer_y - 4.0),
            ],
            Stroke::new(1.0_f32, fill(p.border)),
        );
        let credit = painter.layout_no_wrap(
            tr_brand(ui_locale, BrandKey::PreviewCredit).to_owned(),
            FontId::new(11.0, family(FAMILY_REGULAR)),
            fill(p.text_muted),
        );
        let credit_w = credit.size().x;
        painter.galley(
            pos2(inner.right() - credit_w, footer_y),
            credit,
            fill(p.text_muted),
        );
        if !form.footer.trim().is_empty() {
            let footer = crate::shell::elided(
                ui,
                form.footer.trim(),
                FontId::new(11.0, family(FAMILY_REGULAR)),
                fill(p.text_muted),
                (inner.width() - credit_w - 12.0).max(24.0),
            );
            painter.galley(pos2(inner.left(), footer_y), footer, fill(p.text_muted));
        }
    }

    fn form_logo_texture(
        &mut self,
        ctx: &egui::Context,
        party: &PartyForm,
    ) -> Option<TextureHandle> {
        match &party.logo {
            LogoField::Stored { sha256, .. } => self
                .stored_thumb(ctx, sha256)
                .and_then(|t| t.texture.clone()),
            LogoField::Path(p) if p.starts_with('/') => {
                let mtime = std::fs::metadata(p).and_then(|m| m.modified()).ok();
                self.thumb(ctx, &format!("path:{p}:{mtime:?}"), Some(PathBuf::from(p)))
                    .and_then(|t| t.texture.clone())
            }
            _ => None,
        }
    }

    /// State reported by the `ui.reportBrands` hook.
    pub(crate) fn brands_report(&self) -> Value {
        let locale = self.prefs.locale();
        let data = &self.brands;
        let form = data.form.as_ref();
        let party = |p: &PartyForm| {
            json!({
                "name": p.name, "url": p.url,
                "logo": match &p.logo {
                    LogoField::None => Value::Null,
                    LogoField::Stored { sha256, mime, bytes, .. } => json!({"stored": sha256, "contentType": mime, "bytes": bytes}),
                    LogoField::Path(path) => {
                        // The thumbnail the field shows (absolute paths only).
                        let thumb = path.starts_with('/').then(|| {
                            let mtime = std::fs::metadata(path).and_then(|m| m.modified()).ok();
                            data.thumbs.get(&format!("path:{path}:{mtime:?}"))
                        }).flatten();
                        json!({
                            "path": path,
                            "thumbnail": thumb.is_some_and(|t| t.texture.is_some()),
                            "thumbError": thumb.filter(|t| t.error).map(|t| t.label.clone()),
                        })
                    }
                },
            })
        };
        let preview = data.preview.as_ref().map(|(generation, result)| match result {
            Ok(view) => json!({
                "current": *generation == data.generation,
                "contrast": model::parse_contrast(view).iter().map(|r| json!({"pair": r.pair, "ratio": r.ratio, "min": r.min, "pass": r.pass})).collect::<Vec<_>>(),
                "adjusted": model::parse_adjustments(view).iter().map(|a| json!({
                    "color": a.color, "given": a.given, "used": a.used, "ratio": a.ratio,
                    "adjustedRatio": a.adjusted_ratio, "min": a.min,
                    "text": tr_brand_n(locale, BrandKey::AdjustedAs, &a.used),
                })).collect::<Vec<_>>(),
                "colors": view["fields"]["colors"],
            }),
            Err(error) => json!({"current": *generation == data.generation, "error": error}),
        });
        let card = form.map(|f| {
            let p = card_palette(f, false);
            let hex = |c: nautaz_protocol::Rgb| model::to_hex([c.r, c.g, c.b]);
            json!({
                "primary": hex(p.primary), "accent": hex(p.accent), "text": hex(p.text),
                "background": hex(p.background), "surface": hex(p.surface), "border": hex(p.border),
                "pass": hex(p.pass), "danger": hex(p.danger),
                "issuer": if f.issuer.name.trim().is_empty() { "Nautaz" } else { f.issuer.name.trim() },
                "recipient": f.recipient.name.trim(),
                "credit": tr_brand(if f.locale.is_spanish() { Locale::Es } else { Locale::En }, BrandKey::PreviewCredit),
            })
        });
        let actions = data.actions();
        json!({
            "open": self.view.prefs_open && self.view.prefs_section == crate::settings_nav::Section::Reports,
            "loaded": data.loaded().is_some(),
            "default": data.loaded().map(|l| l.default.clone()),
            "file": data.loaded().and_then(|l| l.file.as_ref().map(|f| f.display().to_string())),
            "brands": data.loaded().map(|l| l.rows.iter().map(|r| json!({
                "id": r.id, "name": r.name, "readOnly": r.read_only, "default": r.default,
                "logos": r.logos, "warnings": r.warnings, "error": r.error,
                "thumbnail": r.logos.first().is_some_and(|sha| data.thumbs.get(&format!("sha:{sha}")).is_some_and(|t| t.texture.is_some())),
            })).collect::<Vec<_>>()),
            "selected": data.selected,
            "creating": data.creating(),
            "dirty": data.dirty(),
            "form": form.map(|f| json!({
                "id": f.id, "name": f.name, "issuer": party(&f.issuer), "recipient": party(&f.recipient),
                "footer": f.footer, "locale": f.locale.code(),
                "colors": BRAND_COLOR_KEYS.iter().enumerate().map(|(i, k)| ((*k).to_owned(), json!(f.colors[i]))).collect::<serde_json::Map<_, _>>(),
            })),
            "problems": data.problems().iter().map(|(f, key)| json!({"field": f.as_str(), "text": tr_brand(locale, *key)})).collect::<Vec<_>>(),
            "preview": preview,
            "previewPending": data.preview_sent.is_some() || data.debounce.pending(),
            "card": card,
            "actions": {
                "add": actions.add, "duplicate": actions.duplicate, "delete": actions.delete,
                "makeDefault": actions.make_default, "save": actions.save, "discard": actions.discard,
            },
            "busy": data.busy,
            "error": data.error,
            "note": data.note,
            "confirmDelete": data.confirm_delete.as_ref().map(|(_, name)| name),
            "eyedropper": data.eyedropper,
            "eyedropperNote": data.eyedropper_note,
            "popup": data.popup_shown.map(|i| BRAND_COLOR_KEYS[i]),
            "chooserAvailable": data.chooser.backend().map(|b| b.is_some()),
            "chooser": data.chooser.backend().flatten().map(|b| b.as_str()),
            "browsing": data.chooser.open_field(),
            "browseNote": data.browse_note.as_ref().map(|(field, key, detail)| json!({
                "field": field, "text": tr_brand_n(locale, *key, detail),
            })),
        })
    }

    /// Desktop-only stdin hook for tests (not protocol): `{"method":"ui.reportBrands",
    /// "params":{...}}`. `{}` reports the section; `{open:true}` opens Settings on
    /// «Informes»; `{select:id}` selects a brand; `{add:true}` / `{duplicate:true}` press
    /// those buttons; `{set:{name?, id?, issuer?:{name?,url?,logo?}, recipient?:…,
    /// footer?, locale?:"en"|"es"|null, colors?:{key:hex|""}}}` types into the editor
    /// (`""` clears a field); `{popup:key|null}` opens a color popup; `{reveal:"preview"|"colors"|"contrast"|"logos"}`
    /// scrolls that part to the top; `{eyedropper:key}`
    /// arms the eyedropper (`"cancel"` gives up), `{pick:{space,x,y}}` picks at page
    /// coordinates (CSS px) of a space as a click there would; `{save:true}`,
    /// `{discard:true}`, `{resetField:field}`, `{delete:true}` (opens the confirmation),
    /// `{confirmDelete:true|false}` and `{setDefault:id}` press those controls.
    /// `{browse:{field:"issuer"|"recipient", result:"/path"|"file://…"|"cancel"}}`
    /// answers as the system file chooser would (no dialog); `{browse:{field, real:true}}`
    /// really opens it and `{browseClose:true}` closes it (its answer is a cancel). Engine
    /// actions run as tasks with `source:"ui"`; their reply (the `artifacts` result plus
    /// `section`) is printed when they finish. Everything else replies at once with
    /// `section`.
    pub(crate) fn ui_report_brands_command(
        &mut self,
        ctx: &egui::Context,
        line: &[u8],
        start: Instant,
    ) -> Option<BrandsHook> {
        let value: Value = serde_json::from_slice(line).ok()?;
        if value.get("method")?.as_str()? != "ui.reportBrands" {
            return None;
        }
        let id = value
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or("invalid")
            .to_owned();
        let params = value.get("params").cloned().unwrap_or_default();
        self.flush_free();
        let reply = |this: &Viewer, id: String, result: Result<(), CommandError>| {
            let section = this.brands_report();
            Some(BrandsHook::Reply(nautaz_protocol::respond(
                id,
                start,
                result.map(|_| json!({"section": section})),
            )))
        };
        let invalid = |message: &str| Err(CommandError::invalid_argument(message.to_owned()));
        let run = |this: &mut Viewer, q: Box<ArtifactsQuery>, id: String| {
            this.mark_brands_pending(&q);
            Some(BrandsHook::Run(q, id))
        };
        if params.get("open").and_then(Value::as_bool) == Some(true) {
            self.view.prefs_request = Some(true);
            self.view.prefs_section = crate::settings_nav::Section::Reports;
            self.view.prefs_search.clear();
            self.brands.list_at = None;
            if !self.brands.list_pending {
                return run(self, query(ArtifactsAction::ReportBrands, None), id);
            }
        }
        if let Some(brand) = params.get("select").and_then(Value::as_str) {
            let brand = brand.to_owned();
            let data = &mut self.brands;
            data.selected = Some(brand.clone());
            data.form = None;
            data.baseline = None;
            data.view = None;
            data.preview = None;
            data.error = None;
            return run(self, query(ArtifactsAction::ReportBrand, Some(&brand)), id);
        }
        if params.get("add").and_then(Value::as_bool) == Some(true) {
            if !self.brands.actions().add {
                return reply(self, id, invalid("add is disabled"));
            }
            self.add_brand();
        }
        if params.get("duplicate").and_then(Value::as_bool) == Some(true) {
            if !self.brands.actions().duplicate {
                return reply(self, id, invalid("duplicate is disabled"));
            }
            self.duplicate_brand();
        }
        if let Some(set) = params.get("set") {
            let Some(mut form) = self.brands.form.clone() else {
                return reply(self, id, invalid("no brand in the editor"));
            };
            if form.id == BUILTIN_BRAND_ID {
                return reply(self, id, invalid("the built-in brand is read-only"));
            }
            let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
            if let Some(v) = set.get("name") {
                form.name = text(v);
            }
            if let Some(v) = set.get("id") {
                if !form.create {
                    return reply(self, id, invalid("the id is chosen only when creating"));
                }
                form.id = text(v);
            }
            for (key, recipient) in [("issuer", false), ("recipient", true)] {
                let Some(p) = set.get(key) else { continue };
                let party = if recipient {
                    &mut form.recipient
                } else {
                    &mut form.issuer
                };
                if p.is_null() {
                    *party = PartyForm::default();
                    continue;
                }
                if let Some(v) = p.get("name") {
                    party.name = text(v);
                }
                if let Some(v) = p.get("url") {
                    party.url = text(v);
                }
                if let Some(v) = p.get("logo") {
                    let path = text(v);
                    party.logo = if path.is_empty() {
                        LogoField::None
                    } else {
                        LogoField::Path(path)
                    };
                }
            }
            if let Some(v) = set.get("footer") {
                form.footer = text(v);
            }
            if let Some(v) = set.get("locale") {
                form.locale = match v.as_str() {
                    Some("es") => FormLocale::Es,
                    Some("en") => FormLocale::En,
                    _ => FormLocale::Default,
                };
            }
            if let Some(colors) = set.get("colors").and_then(Value::as_object) {
                for (key, v) in colors {
                    if model::color_index(key).is_none() {
                        return reply(self, id, invalid(&format!("unknown color {key}")));
                    }
                    form.set_color(key, &text(v));
                }
            }
            self.brands.form = Some(form);
            self.brands.edited();
        }
        if let Some(browse) = params.get("browse") {
            let field = browse
                .get("field")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if !matches!(field, "issuer" | "recipient") {
                return reply(
                    self,
                    id,
                    invalid("browse.field must be issuer or recipient"),
                );
            }
            let Some(form) = &self.brands.form else {
                return reply(self, id, invalid("no brand in the editor"));
            };
            if form.id == BUILTIN_BRAND_ID {
                return reply(self, id, invalid("the built-in brand is read-only"));
            }
            if let Some(result) = browse.get("result").and_then(Value::as_str) {
                // Simulated answer: the same path a real chooser's answer takes.
                let brand = self.brands.selected.clone();
                self.apply_browse(
                    field,
                    brand.as_deref(),
                    chooser_model::simulated_outcome(result),
                );
            } else if browse.get("real").and_then(Value::as_bool) == Some(true) {
                let error = match self.brands.chooser.backend() {
                    None => Some("the file chooser is still being checked"),
                    Some(None) => Some("no system file chooser"),
                    Some(Some(_)) if self.brands.chooser.open_field().is_some() => {
                        Some("a file chooser is already open")
                    }
                    Some(Some(_)) => None,
                };
                if let Some(message) = error {
                    return reply(
                        self,
                        id,
                        Err(CommandError::new("CHOOSER_UNAVAILABLE", message)),
                    );
                }
                if !self.browse_logo(ctx, field) {
                    return reply(
                        self,
                        id,
                        Err(CommandError::new(
                            "CHOOSER_UNAVAILABLE",
                            "the chooser did not start",
                        )),
                    );
                }
            } else {
                return reply(self, id, invalid("browse needs result or real:true"));
            }
        }
        if params.get("browseClose").and_then(Value::as_bool) == Some(true)
            && !self.brands.chooser.close()
        {
            return reply(self, id, invalid("no file chooser is open"));
        }
        if let Some(part) = params.get("reveal").and_then(Value::as_str) {
            if !matches!(part, "preview" | "colors" | "contrast" | "logos") {
                return reply(
                    self,
                    id,
                    invalid("reveal must be preview, colors, contrast or logos"),
                );
            }
            self.brands.reveal = Some(part.to_owned());
        }
        if let Some(popup) = params.get("popup") {
            match popup.as_str().and_then(model::color_index) {
                Some(i) => self.brands.open_popup = Some(i),
                None => self.brands.close_popups = true,
            }
        }
        if let Some(key) = params.get("eyedropper").and_then(Value::as_str) {
            if key == "cancel" {
                self.finish_eyedropper(None);
            } else if model::color_index(key).is_none() {
                return reply(
                    self,
                    id,
                    invalid("eyedropper must be a color key or cancel"),
                );
            } else if !self.arm_eyedropper(key) {
                return reply(
                    self,
                    id,
                    Err(CommandError::new(
                        "NO_SPACE",
                        tr_brand(self.prefs.locale(), BrandKey::EyedropperNoSpace),
                    )),
                );
            }
        }
        if let Some(pick) = params.get("pick") {
            if !self.brands.armed() {
                return reply(self, id, invalid("arm the eyedropper first"));
            }
            let (Some(space), Some(x), Some(y)) = (
                pick.get("space").and_then(Value::as_str),
                pick.get("x").and_then(Value::as_f64),
                pick.get("y").and_then(Value::as_f64),
            ) else {
                return reply(self, id, invalid("pick needs space, x and y"));
            };
            let picked = self
                .engine_view
                .surfaces
                .iter()
                .find(|s| s.lock().unwrap().state().id == space)
                .and_then(|shared| {
                    let surface = shared.lock().unwrap();
                    let frame = surface.frame();
                    let viewport = &surface.state().viewport;
                    nautaz_protocol::frame_pixel(
                        frame.width,
                        frame.height,
                        f64::from(viewport.width),
                        f64::from(viewport.height),
                        x,
                        y,
                    )
                    .and_then(|(px, py)| sample(frame.width, &frame.bgra, px, py))
                });
            match picked {
                Some(color) => self.finish_eyedropper(Some(color)),
                None => {
                    return reply(
                        self,
                        id,
                        Err(CommandError::new(
                            "OUT_OF_VIEWPORT",
                            tr_brand(self.prefs.locale(), BrandKey::EyedropperMissed),
                        )),
                    );
                }
            }
        }
        if params.get("save").and_then(Value::as_bool) == Some(true) {
            if !self.brands.actions().save {
                return reply(self, id, invalid("save is disabled (no valid changes)"));
            }
            if let Some(q) = self.save_brand() {
                return run(self, q, id);
            }
        }
        if params.get("discard").and_then(Value::as_bool) == Some(true) {
            self.discard_brand();
        }
        if let Some(field) = params.get("resetField").and_then(Value::as_str) {
            if !model::reset_field_ok(field) {
                return reply(
                    self,
                    id,
                    invalid(
                        "resetField must be issuer, recipient, footer, locale, colors or colors.<key>",
                    ),
                );
            }
            if let Some(q) = self.reset_brand_field(field) {
                return run(self, q, id);
            }
        }
        if params.get("delete").and_then(Value::as_bool) == Some(true) {
            if !self.brands.actions().delete {
                return reply(self, id, invalid("delete is disabled"));
            }
            if let Some(form) = &self.brands.form {
                self.brands.confirm_delete = Some((form.id.clone(), form.name.clone()));
            }
        }
        if let Some(confirm) = params.get("confirmDelete").and_then(Value::as_bool) {
            let Some((brand, _)) = self.brands.confirm_delete.take() else {
                return reply(self, id, invalid("no delete confirmation is open"));
            };
            if confirm {
                return run(
                    self,
                    query(ArtifactsAction::DeleteReportBrand, Some(&brand)),
                    id,
                );
            }
        }
        if let Some(brand) = params.get("setDefault").and_then(Value::as_str) {
            let brand = brand.to_owned();
            return run(
                self,
                query(ArtifactsAction::SetDefaultReportBrand, Some(&brand)),
                id,
            );
        }
        reply(self, id, Ok(()))
    }
}

#[derive(Default)]
struct ColorRowOut {
    eyedropper: bool,
    reset: bool,
}

fn reset_button(
    ui: &mut Ui,
    id: (&str, &str),
    locale: Locale,
    palette: &theme::Theme,
    enabled: bool,
) -> Response {
    ui.push_id(id, |ui| {
        tool_button(
            ui,
            Some(Icon::Restore),
            tr_brand(locale, BrandKey::ResetField),
            false,
            enabled,
            tr_brand(locale, BrandKey::ResetFieldTooltip),
            palette,
            false,
        )
    })
    .inner
}

/// «Se verá como #…»: icon, text, the given and the used swatches and the ratios.
fn adjustment_line(
    ui: &mut Ui,
    adjusted: &model::Adjustment,
    locale: Locale,
    palette: &theme::Theme,
) {
    ui.add_space(4.0);
    egui::Frame::new()
        .fill(fill(palette.surface_muted))
        .corner_radius(CornerRadius::same(theme::RADIUS_CONTROL))
        .inner_margin(egui::Margin::symmetric(8, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
                let (rect, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
                paint_icon(
                    ui.painter(),
                    rect.center(),
                    Icon::Warning,
                    fill(palette.warning),
                );
                let label = format!(
                    "{}: {}",
                    model::color_label(locale, &adjusted.color),
                    tr_brand_n(locale, BrandKey::AdjustedAs, &adjusted.used)
                );
                ui.label(
                    RichText::new(label)
                        .size(12.0)
                        .family(family(FAMILY_SEMIBOLD))
                        .color(fill(palette.text)),
                );
                if let Some(c) = model::parse_hex(&adjusted.given) {
                    swatch(ui, rgb(c), palette);
                }
                ui.label(
                    RichText::new("→")
                        .size(12.0)
                        .color(fill(palette.text_muted)),
                );
                if let Some(c) = model::parse_hex(&adjusted.used) {
                    swatch(ui, rgb(c), palette);
                }
            });
            let ratios = format!(
                "{} → {}",
                ratio_text(locale, adjusted.ratio),
                ratio_text(locale, adjusted.adjusted_ratio)
            );
            small(
                ui,
                &format!(
                    "{} ({ratios})",
                    tr_brand_n(
                        locale,
                        BrandKey::AdjustedNote,
                        ratio_text(locale, adjusted.min)
                    )
                ),
                fill(palette.text_muted),
            );
        });
}

/// `4,62:1` / `4.62:1`.
fn ratio_text(locale: Locale, ratio: f64) -> String {
    let text = format!("{ratio:.2}:1");
    if locale == Locale::Es {
        text.replace('.', ",")
    } else {
        text
    }
}

fn paint_texture(ui: &Ui, texture: &TextureHandle, rect: Rect) {
    paint_texture_on(ui.painter(), texture, rect);
}

/// The texture fitted (aspect kept) and centered in `rect`.
fn paint_texture_on(painter: &egui::Painter, texture: &TextureHandle, rect: Rect) {
    let size = texture.size_vec2();
    if size.x <= 0.0 || size.y <= 0.0 {
        return;
    }
    let scale = (rect.width() / size.x).min(rect.height() / size.y);
    let fitted = Rect::from_center_size(rect.center(), size * scale);
    painter.image(
        texture.id(),
        fitted,
        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
        Color32::WHITE,
    );
}

/// RGB a person sees at frame pixel (x, y) of a BGRA frame `width` pixels wide.
fn sample(width: u32, bgra: &[u8], x: u32, y: u32) -> Option<[u8; 3]> {
    let index = ((y as usize) * (width as usize) + x as usize) * 4;
    let px = bgra.get(index..index + 4)?;
    Some(model::visible_rgb([px[0], px[1], px[2], px[3]]))
}
