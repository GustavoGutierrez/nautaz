//! Spec 042-A: the «Conectar mi agente» / «Connect my agent» assistant of the window.
//!
//! An `egui::Modal` with three steps (Elegir agente → Configurar → Verificar), opened from
//! the empty workspace and from Settings › Agentes, plus the per-host summary of that
//! section and the `ui.connect` stdin hook. Decisions live in
//! [`crate::connect_wizard_model`] (TDD); the work (`nautaz connect`/`nautaz doctor` as a
//! library, through [`crate::connect_port`]: files, the `claude`/`codex` CLIs, an MCP
//! child) always runs on a worker thread that hands its answer back through a channel and
//! wakes the window, so the UI never waits. Writes only happen on «Aplicar»/«Revertir»;
//! closing (Esc, ✕, «Listo») writes nothing.

use crate::connect_port::{self, ConnectMode};
use crate::connect_wizard_model::{
    self as model, Availability, Busy, DiffKind, Host, Level, Method, Notice, Plan, Scope,
    StageState, Step, Wizard,
};
use crate::file_chooser::Chooser;
use crate::file_chooser_model::{self as chooser_model, Outcome};
use crate::i18n::{ConnectKey as K, Locale, tr_connect, tr_connect_n};
use crate::shell::{Icon, icon_button, paint_icon, tool_button};
use crate::{FAMILY_BOLD, FAMILY_REGULAR, FAMILY_SEMIBOLD, Viewer, family, fill};
use eframe::egui::{
    self, Color32, CornerRadius, FontId, Rect, RichText, Sense, Stroke, Ui, pos2, vec2,
};
use nautaz_protocol::{CommandError, Response, respond};
use nautaz_theme as theme;
use serde_json::{Value, json};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

const MODAL_WIDTH: f32 = 760.0;
const MODAL_HEIGHT: f32 = 800.0;
const MODAL_MARGIN: f32 = 24.0;
const PAD: f32 = 24.0;
/// While waiting for «agente conectado», how often the observation files are read.
const OBSERVE_EVERY: Duration = Duration::from_secs(2);
/// The «Agentes» summary is read again when older than this.
const SUMMARY_TTL: Duration = Duration::from_secs(20);
const FIELD_ID: &str = "nautaz-connect-project";

/// A worker's answer, tagged with the wizard generation it was asked for.
enum Msg {
    List(Value),
    Preview(u64, Value),
    Apply(u64, Value),
    Revert(u64, Value),
    Stage(String, Value),
    Doctor(Value),
    Observed(Value),
}

/// State of the assistant in the window (memory only).
pub(crate) struct ConnectUi {
    pub wizard: Wizard,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    /// Project field as typed (committed with Enter, «Usar carpeta» or the chooser).
    field: String,
    chooser: Chooser,
    parent_xid: Option<u32>,
    chooser_note: Option<K>,
    /// Opened from Settings: closing goes back there.
    from_settings: bool,
    /// Give the focus to the first control after opening or changing step.
    take_focus: bool,
    listed_at: Option<Instant>,
    observed_at: Option<Instant>,
    /// Open request from the empty state (applied after drawing).
    pub request_open: bool,
    /// Text last put on the clipboard (reported to the hook).
    clipboard: Option<String>,
    rect: Option<Rect>,
}

impl ConnectUi {
    pub(crate) fn with_parent(parent_xid: Option<u32>) -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            wizard: Wizard::default(),
            tx,
            rx,
            field: String::new(),
            chooser: Chooser::default(),
            parent_xid,
            chooser_note: None,
            from_settings: false,
            take_focus: false,
            listed_at: None,
            observed_at: None,
            request_open: false,
            clipboard: None,
            rect: None,
        }
    }

    pub(crate) fn is_open(&self) -> bool {
        self.wizard.open
    }

    /// Runs `work` on a worker thread; its answer comes back through the channel.
    fn spawn(&self, ctx: &egui::Context, work: impl FnOnce(&Sender<Msg>) -> Msg + Send + 'static) {
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        let _ = std::thread::Builder::new()
            .name("nautaz-connect".into())
            .spawn(move || {
                let msg = work(&tx);
                let _ = tx.send(msg);
                ctx.request_repaint();
            });
    }

    fn unavailable() -> Value {
        json!({"ok": false, "error": {"code": "PORT_UNAVAILABLE"}})
    }

    fn list(&mut self, ctx: &egui::Context) {
        if self.wizard.listing {
            return;
        }
        self.wizard.listing = true;
        self.listed_at = Some(Instant::now());
        let project = (!self.wizard.project.trim().is_empty())
            .then(|| std::path::PathBuf::from(self.wizard.project.trim()))
            .filter(|p| p.is_dir());
        self.spawn(ctx, move |_| {
            Msg::List(match connect_port::port() {
                Some(port) => port.list(project.as_deref()),
                None => Self::unavailable(),
            })
        });
        self.observe(ctx);
    }

    fn observe(&mut self, ctx: &egui::Context) {
        self.observed_at = Some(Instant::now());
        self.spawn(ctx, |_| {
            Msg::Observed(
                connect_port::port()
                    .map(|port| port.observed())
                    .unwrap_or_else(|| json!({"clients": []})),
            )
        });
    }

    fn connect(&mut self, ctx: &egui::Context, busy: Busy, mode: ConnectMode) -> bool {
        if self.wizard.busy.is_some() {
            return false;
        }
        let Some(request) = self.wizard.request(mode) else {
            return false;
        };
        self.wizard.start(busy);
        let generation = self.wizard.generation;
        self.spawn(ctx, move |_| {
            let body = match connect_port::port() {
                Some(port) => port.connect(&request),
                None => Self::unavailable(),
            };
            match busy {
                Busy::Apply => Msg::Apply(generation, body),
                Busy::Revert => Msg::Revert(generation, body),
                _ => Msg::Preview(generation, body),
            }
        });
        true
    }

    fn doctor(&mut self, ctx: &egui::Context) -> bool {
        if self.wizard.busy.is_some() {
            return false;
        }
        self.wizard.start(Busy::Doctor);
        let project = (self.wizard.scope == Scope::Project)
            .then(|| std::path::PathBuf::from(self.wizard.project.trim()))
            .filter(|p| p.is_dir());
        let repaint = ctx.clone();
        self.spawn(ctx, move |tx| {
            let Some(port) = connect_port::port() else {
                return Msg::Doctor(json!({"ok": false, "stages": {
                    "executable": {"status": "fail", "code": "PORT_UNAVAILABLE"},
                }}));
            };
            let report = port.doctor(project.as_deref(), &mut |stage, value| {
                let _ = tx.send(Msg::Stage(stage.to_owned(), value.clone()));
                repaint.request_repaint();
            });
            Msg::Doctor(report)
        });
        true
    }

    /// Answers of the workers, previews to fetch and polling (once per frame).
    pub(crate) fn tick(&mut self, ctx: &egui::Context, locale: Locale) {
        while let Ok(msg) = self.rx.try_recv() {
            let generation = self.wizard.generation;
            match msg {
                Msg::List(body) => self.wizard.on_list(&body),
                Msg::Observed(body) => self.wizard.on_observed(&body),
                Msg::Preview(g, body) if g == generation => self.wizard.on_preview(&body),
                Msg::Apply(g, body) if g == generation => {
                    self.wizard.on_apply(&body, nautaz_protocol::unix_time_ms());
                    // A new write: the summary and the observations are read again.
                    self.listed_at = None;
                    self.observe(ctx);
                }
                Msg::Revert(g, body) if g == generation => {
                    self.wizard.on_revert(&body);
                    self.listed_at = None;
                }
                Msg::Stage(stage, value) => self.wizard.on_stage(locale, &stage, &value),
                Msg::Doctor(report) => self.wizard.on_doctor(locale, &report),
                // An answer for inputs that changed since: dropped, and its job is over.
                Msg::Preview(..) | Msg::Apply(..) | Msg::Revert(..) => self.wizard.busy = None,
            }
        }
        if let Some(answer) = self.chooser.poll() {
            self.chooser_answer(answer.outcome);
        }
        if !self.wizard.open {
            return;
        }
        if self.wizard.wants_preview() {
            self.connect(ctx, Busy::Preview, ConnectMode::Preview);
        }
        // Waiting for the host's first call: read the observations every few seconds.
        let waiting = self.wizard.step == Step::Verify
            && self
                .wizard
                .levels()
                .is_some_and(|l| l.agent == Level::Waiting);
        if waiting {
            if self
                .observed_at
                .is_none_or(|at| at.elapsed() >= OBSERVE_EVERY)
            {
                self.observe(ctx);
            }
            ctx.request_repaint_after(OBSERVE_EVERY);
        }
    }

    fn chooser_answer(&mut self, outcome: Outcome) {
        match outcome {
            Outcome::Picked(path) => {
                self.field = path.clone();
                self.wizard.set_project(&path);
                self.chooser_note = None;
            }
            Outcome::Cancelled => {}
            Outcome::NotLocal(_) => self.chooser_note = Some(K::ChooserNotLocal),
            Outcome::NotUtf8 | Outcome::Failed(_) => self.chooser_note = Some(K::ChooserFailed),
        }
    }

    fn browse(&mut self, ctx: &egui::Context, locale: Locale) -> bool {
        let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
        let request = chooser_model::Request {
            title: tr_connect(locale, K::ProjectChooserTitle).to_owned(),
            accept: tr_connect(locale, K::ProjectChooserAccept).to_owned(),
            wanted: String::new(),
            all: String::new(),
            start: chooser_model::folder_start(&self.field, home, |p| p.is_dir()),
            parent_xid: self.parent_xid,
            pick: chooser_model::Pick::Folder,
        };
        let opened = self.chooser.open(ctx, "project", None, request);
        if opened {
            self.chooser_note = None;
        }
        opened
    }

    fn commit_field(&mut self) {
        let field = self.field.clone();
        self.wizard.set_project(&field);
    }

    fn open(&mut self, ctx: &egui::Context, from_settings: bool) {
        self.wizard.open();
        self.from_settings = from_settings;
        self.take_focus = true;
        self.field = self.wizard.project.clone();
        self.chooser.probe(ctx);
        self.list(ctx);
    }

    fn go_next(&mut self, ctx: &egui::Context) -> bool {
        let moved = self.wizard.advance();
        if moved {
            self.take_focus = true;
            if self.wizard.step == Step::Verify && self.wizard.stages.is_none() {
                self.doctor(ctx);
            }
            if self.wizard.step == Step::Verify {
                self.observe(ctx);
            }
        }
        moved
    }

    fn go_back(&mut self) -> bool {
        let moved = self.wizard.back();
        if moved {
            self.take_focus = true;
        }
        moved
    }

    fn copy(&mut self, ctx: &egui::Context) -> bool {
        let Some(text) = self.wizard.clipboard() else {
            return false;
        };
        ctx.copy_text(text.clone());
        self.clipboard = Some(text);
        self.wizard.copied = true;
        true
    }
}

fn label(ui: &mut Ui, text: &str, size: f32, font: &'static str, color: Color32) -> egui::Response {
    ui.add(
        egui::Label::new(
            RichText::new(text)
                .size(size)
                .family(family(font))
                .color(color),
        )
        .wrap(),
    )
}

/// Spec 042: a host's mark and product name (the name is the accessible text).
fn host_label(
    ui: &mut Ui,
    host: Host,
    locale: Locale,
    size: f32,
    font: &'static str,
    color: Color32,
) -> egui::Response {
    crate::agent_icons::icon_label(
        ui,
        host.agent_kind(),
        host.name(locale),
        FontId::new(size, family(font)),
        color,
        None,
    )
}

fn mono(ui: &mut Ui, text: &str, color: Color32) {
    ui.add(
        egui::Label::new(
            RichText::new(text)
                .font(FontId::monospace(12.0))
                .color(color),
        )
        .wrap()
        .selectable(true),
    );
}

/// The status glyphs of the assistant (always next to a text: never color alone).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mark {
    Check,
    Cross,
    Dash,
    Warning,
    Info,
    Clock,
}

fn paint_mark(painter: &egui::Painter, rect: Rect, mark: Mark, ink: Color32) {
    let c = rect.center();
    let stroke = Stroke::new(1.6_f32, ink);
    match mark {
        Mark::Check => paint_icon(painter, c, Icon::Check, ink),
        Mark::Cross => {
            painter.line_segment([c + vec2(-4.0, -4.0), c + vec2(4.0, 4.0)], stroke);
            painter.line_segment([c + vec2(4.0, -4.0), c + vec2(-4.0, 4.0)], stroke);
        }
        Mark::Dash => {
            painter.line_segment([c + vec2(-4.0, 0.0), c + vec2(4.0, 0.0)], stroke);
        }
        Mark::Warning => crate::session_ui::paint_warning_glyph(painter, rect, ink),
        Mark::Info => paint_icon(painter, c, Icon::Info, ink),
        Mark::Clock => {
            painter.circle_stroke(c, 5.5, stroke);
            painter.line_segment([c, c + vec2(0.0, -3.5)], stroke);
            painter.line_segment([c, c + vec2(2.5, 1.5)], stroke);
        }
    }
}

/// A glyph and a wrapped text on one line.
fn marked(ui: &mut Ui, mark: Mark, ink: Color32, text: &str, text_color: Color32, strong: bool) {
    ui.horizontal_top(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(16.0, 18.0), Sense::hover());
        paint_mark(ui.painter(), rect, mark, ink);
        label(
            ui,
            text,
            13.0,
            if strong {
                FAMILY_SEMIBOLD
            } else {
                FAMILY_REGULAR
            },
            text_color,
        );
    });
}

fn level_mark(level: Level, palette: &theme::Theme) -> (Mark, Color32) {
    match level {
        Level::Yes => (Mark::Check, fill(palette.action)),
        Level::No => (Mark::Cross, fill(palette.danger)),
        Level::Waiting => (Mark::Clock, fill(palette.info)),
        Level::NotChecked | Level::NotApplicable => (Mark::Dash, fill(palette.text_muted)),
    }
}

/// Primary (filled) or secondary button with its disabled reason as hover text.
fn action_button(
    ui: &mut Ui,
    text: &str,
    availability: Availability,
    primary: bool,
    locale: Locale,
    palette: &theme::Theme,
) -> egui::Response {
    let enabled = availability.enabled();
    let response = tool_button(
        ui,
        None,
        text,
        primary && enabled,
        enabled,
        text,
        palette,
        primary,
    );
    match availability {
        Availability::Disabled(why) => response.on_hover_text(tr_connect(locale, why)),
        _ => response,
    }
}

impl Viewer {
    /// The empty workspace's «Conectar mi agente».
    pub(crate) fn open_connect_from_empty(&mut self, ctx: &egui::Context) {
        self.connect.open(ctx, false);
    }

    /// Settings › Agentes «Conectar mi agente»: the settings modal closes underneath (one
    /// modal at a time, so Esc has one owner) and comes back when the assistant closes.
    pub(crate) fn open_connect_from_settings(&mut self, ctx: &egui::Context) {
        self.view.prefs_open = false;
        self.connect.open(ctx, true);
    }

    fn close_connect(&mut self) {
        self.connect.wizard.close();
        self.connect.chooser.close();
        if std::mem::take(&mut self.connect.from_settings) {
            self.view.prefs_open = true;
            self.view.prefs_section = crate::settings_nav::Section::Agents;
        } else {
            self.view.prefs_focus_gear = false;
        }
    }

    /// Worker answers and the empty state's request (before drawing).
    pub(crate) fn connect_tick(&mut self, ctx: &egui::Context, locale: Locale) {
        if std::mem::take(&mut self.connect.request_open) && !self.connect.is_open() {
            self.open_connect_from_empty(ctx);
        }
        self.connect.tick(ctx, locale);
    }

    pub(crate) fn connect_modal(&mut self, ctx: &egui::Context, locale: Locale) {
        if !self.connect.is_open() {
            self.connect.rect = None;
            return;
        }
        let palette = crate::active_palette(ctx);
        let screen = ctx.content_rect();
        let width = MODAL_WIDTH
            .min(screen.width() - 2.0 * MODAL_MARGIN)
            .max(360.0);
        let height = MODAL_HEIGHT
            .min(screen.height() - 2.0 * MODAL_MARGIN)
            .max(320.0);
        // Esc closes (the text field gives up its focus first, as egui does).
        let mut close = self.connect.chooser.open_field().is_none()
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        let modal = egui::Modal::new(egui::Id::new("nautaz-connect"))
            .backdrop_color(crate::prefs_ui::veil(fill(palette.background)))
            .frame(
                egui::Frame::new()
                    .fill(fill(palette.surface))
                    .stroke(Stroke::new(1.0_f32, fill(palette.border)))
                    .corner_radius(CornerRadius::same(theme::RADIUS_PANEL)),
            )
            .show(ctx, |ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
                self.connect_layout(ctx, ui, rect, locale, &palette)
            });
        self.connect.rect = Some(modal.response.rect);
        close |= modal.inner;
        if close {
            self.close_connect();
        }
    }

    /// Header (title, step, ✕), stepper, body and footer. Returns `true` to close.
    fn connect_layout(
        &mut self,
        ctx: &egui::Context,
        ui: &mut Ui,
        rect: Rect,
        locale: Locale,
        palette: &theme::Theme,
    ) -> bool {
        let text = fill(palette.text);
        let muted = fill(palette.text_muted);
        let border = fill(palette.border);
        let header = Rect::from_min_size(rect.min, vec2(rect.width(), 56.0));
        ui.painter().text(
            pos2(header.left() + PAD, header.center().y),
            egui::Align2::LEFT_CENTER,
            tr_connect(locale, K::Title),
            FontId::new(18.0, family(FAMILY_BOLD)),
            text,
        );
        let step = self.connect.wizard.step;
        ui.painter().text(
            pos2(header.right() - 64.0, header.center().y),
            egui::Align2::RIGHT_CENTER,
            tr_connect_n(locale, K::StepOf, step.number()),
            FontId::new(12.0, family(FAMILY_REGULAR)),
            muted,
        );
        ui.painter().line_segment(
            [
                pos2(rect.left(), header.bottom() - 0.5),
                pos2(rect.right(), header.bottom() - 0.5),
            ],
            Stroke::new(1.0_f32, border),
        );
        // Stepper: number + title, the current one filled, done ones with a check.
        let stepper =
            Rect::from_min_size(pos2(rect.left(), header.bottom()), vec2(rect.width(), 52.0));
        let slot = (stepper.width() - 2.0 * PAD) / 3.0;
        for (i, s) in Step::ALL.iter().enumerate() {
            let x = stepper.left() + PAD + slot * i as f32;
            let center = pos2(x + 12.0, stepper.center().y);
            let current = *s == step;
            let done = s.number() < step.number();
            let painter = ui.painter();
            if current {
                painter.circle_filled(center, 11.0, fill(palette.action));
            } else {
                painter.circle_stroke(
                    center,
                    10.5,
                    Stroke::new(1.0_f32, if done { fill(palette.action) } else { border }),
                );
            }
            if done {
                paint_icon(painter, center, Icon::Check, fill(palette.action));
            } else {
                painter.text(
                    center,
                    egui::Align2::CENTER_CENTER,
                    s.number().to_string(),
                    FontId::new(12.0, family(FAMILY_SEMIBOLD)),
                    if current {
                        fill(palette.on_action)
                    } else {
                        muted
                    },
                );
            }
            painter.text(
                pos2(x + 30.0, stepper.center().y),
                egui::Align2::LEFT_CENTER,
                tr_connect(locale, s.title()),
                FontId::new(
                    13.0,
                    family(if current {
                        FAMILY_SEMIBOLD
                    } else {
                        FAMILY_REGULAR
                    }),
                ),
                if current { text } else { muted },
            );
        }
        ui.painter().line_segment(
            [
                pos2(rect.left(), stepper.bottom() - 0.5),
                pos2(rect.right(), stepper.bottom() - 0.5),
            ],
            Stroke::new(1.0_f32, border),
        );
        let footer = Rect::from_min_max(pos2(rect.left(), rect.bottom() - 60.0), rect.max);
        ui.painter().line_segment(
            [
                pos2(rect.left(), footer.top() + 0.5),
                pos2(rect.right(), footer.top() + 0.5),
            ],
            Stroke::new(1.0_f32, border),
        );
        let body = Rect::from_min_max(
            pos2(rect.left(), stepper.bottom()),
            pos2(rect.right(), footer.top()),
        );
        let mut body_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(body)
                .layout(egui::Layout::top_down(egui::Align::Min))
                .id_salt("connect-body"),
        );
        body_ui.set_clip_rect(body.shrink(1.0));
        egui::ScrollArea::vertical()
            .id_salt(("connect-scroll", step.id()))
            .auto_shrink([false, false])
            .show(&mut body_ui, |ui| {
                egui::Frame::new()
                    .inner_margin(egui::Margin {
                        left: PAD as i8,
                        right: PAD as i8,
                        top: 16,
                        bottom: 20,
                    })
                    .show(ui, |ui| {
                        ui.set_width(body.width() - 2.0 * PAD - 12.0);
                        ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
                        match step {
                            Step::Choose => self.connect_choose(ctx, ui, locale, palette),
                            Step::Configure => self.connect_configure(ctx, ui, locale, palette),
                            Step::Verify => self.connect_verify(ctx, ui, locale, palette),
                        }
                    });
            });
        // Footer: note left; Back and Next/Done right.
        let mut footer_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(footer.shrink2(vec2(PAD, 14.0)))
                .layout(egui::Layout::right_to_left(egui::Align::Center))
                .id_salt("connect-footer"),
        );
        let actions = self.connect.wizard.actions();
        let mut close = false;
        if step == Step::Verify {
            if tool_button(
                &mut footer_ui,
                None,
                tr_connect(locale, K::Done),
                true,
                true,
                tr_connect(locale, K::Done),
                palette,
                true,
            )
            .clicked()
            {
                close = true;
            }
        } else if tool_button(
            &mut footer_ui,
            None,
            tr_connect(locale, K::Next),
            actions.next,
            actions.next,
            tr_connect(locale, K::Next),
            palette,
            true,
        )
        .clicked()
        {
            self.connect.go_next(ctx);
        }
        if step != Step::Choose
            && tool_button(
                &mut footer_ui,
                None,
                tr_connect(locale, K::Back),
                false,
                actions.back,
                tr_connect(locale, K::Back),
                palette,
                false,
            )
            .clicked()
        {
            self.connect.go_back();
        }
        footer_ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.set_max_width((ui.available_width() - 8.0).max(80.0));
            label(
                ui,
                tr_connect(locale, K::CloseNote),
                12.0,
                FAMILY_REGULAR,
                muted,
            );
        });
        // ✕ last in Tab order.
        let close_rect = Rect::from_center_size(
            pos2(header.right() - 32.0, header.center().y),
            vec2(32.0, 32.0),
        );
        if icon_button(
            ui,
            close_rect,
            egui::Id::new("nautaz-connect-close"),
            Icon::Close,
            tr_connect(locale, K::Close),
            text,
            fill(palette.surface_muted),
            fill(palette.focus),
        )
        .clicked()
        {
            close = true;
        }
        close
    }

    fn connect_choose(
        &mut self,
        ctx: &egui::Context,
        ui: &mut Ui,
        locale: Locale,
        palette: &theme::Theme,
    ) {
        let muted = fill(palette.text_muted);
        label(
            ui,
            tr_connect(locale, K::ChooseIntro),
            13.0,
            FAMILY_REGULAR,
            muted,
        );
        ui.add_space(10.0);
        let gap = 12.0;
        let width = ui.available_width();
        let card_w = ((width - gap) / 2.0).floor();
        let card_h = 112.0;
        let mut chosen = None;
        let take_focus = std::mem::take(&mut self.connect.take_focus);
        for row in Host::ALL.chunks(2) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for host in row {
                    let selected = self.connect.wizard.host == Some(*host);
                    let detected = self.connect.wizard.detected(*host).cloned();
                    let (rect, response) =
                        ui.allocate_exact_size(vec2(card_w, card_h), Sense::click());
                    let detection = match &detected {
                        Some(d) => d.label(locale),
                        None => tr_connect(locale, K::DetectChecking).to_owned(),
                    };
                    response.widget_info(|| {
                        egui::WidgetInfo::selected(
                            egui::WidgetType::RadioButton,
                            true,
                            selected,
                            format!("{} — {detection}", host.name(locale)),
                        )
                    });
                    if take_focus
                        && (selected
                            || (self.connect.wizard.host.is_none() && *host == Host::ClaudeCode))
                    {
                        response.request_focus();
                    }
                    let painter = ui.painter();
                    let radius = CornerRadius::same(theme::RADIUS_PANEL);
                    painter.rect_filled(
                        rect,
                        radius,
                        fill(if response.hovered() {
                            palette.surface_muted
                        } else {
                            palette.surface
                        }),
                    );
                    painter.rect_stroke(
                        rect,
                        radius,
                        if selected {
                            Stroke::new(2.0_f32, fill(palette.action))
                        } else {
                            Stroke::new(1.0_f32, fill(palette.border))
                        },
                        egui::StrokeKind::Inside,
                    );
                    if response.has_focus() {
                        painter.rect_stroke(
                            rect.expand(2.0),
                            radius,
                            Stroke::new(2.0_f32, fill(palette.focus)),
                            egui::StrokeKind::Outside,
                        );
                    }
                    let inner = rect.shrink2(vec2(16.0, 14.0));
                    let mut card = ui.new_child(
                        egui::UiBuilder::new()
                            .max_rect(inner)
                            .layout(egui::Layout::top_down(egui::Align::Min)),
                    );
                    card.spacing_mut().item_spacing.y = 4.0;
                    card.horizontal(|ui| {
                        host_label(ui, *host, locale, 15.0, FAMILY_BOLD, fill(palette.text));
                        if selected {
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    label(
                                        ui,
                                        tr_connect(locale, K::Selected),
                                        12.0,
                                        FAMILY_SEMIBOLD,
                                        fill(palette.action),
                                    );
                                    let (r, _) =
                                        ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                                    paint_mark(ui.painter(), r, Mark::Check, fill(palette.action));
                                },
                            );
                        }
                    });
                    let (mark, ink) = match &detected {
                        Some(model::Detected::Cli { .. } | model::Detected::ConfigDir) => {
                            (Mark::Check, fill(palette.action))
                        }
                        Some(model::Detected::Manual) => (Mark::Info, fill(palette.info)),
                        Some(model::Detected::NotDetected) => (Mark::Dash, muted),
                        None => (Mark::Clock, muted),
                    };
                    marked(&mut card, mark, ink, &detection, fill(palette.text), false);
                    let hint = match (&detected, host) {
                        (_, Host::Generic) => Some(K::GenericHint),
                        (Some(model::Detected::NotDetected), _) => Some(K::DetectNoneHint),
                        _ => None,
                    };
                    if let Some(hint) = hint {
                        card.add(
                            egui::Label::new(
                                RichText::new(tr_connect(locale, hint))
                                    .size(12.0)
                                    .family(family(FAMILY_REGULAR))
                                    .color(muted),
                            )
                            .wrap(),
                        );
                    }
                    if response.clicked() {
                        chosen = Some(*host);
                    }
                    if response.double_clicked() {
                        chosen = Some(*host);
                    }
                }
            });
            ui.add_space(gap - 6.0);
        }
        if let Some(host) = chosen {
            self.connect.wizard.choose(host);
            self.connect.field = self.connect.wizard.project.clone();
        }
        if self.connect.wizard.listing && self.connect.wizard.clients.is_none() {
            ui.horizontal(|ui| {
                ui.add(egui::Spinner::new().size(14.0));
                label(
                    ui,
                    tr_connect(locale, K::DetectChecking),
                    12.0,
                    FAMILY_REGULAR,
                    muted,
                );
            });
        }
        let _ = ctx;
    }

    fn connect_configure(
        &mut self,
        ctx: &egui::Context,
        ui: &mut Ui,
        locale: Locale,
        palette: &theme::Theme,
    ) {
        let text = fill(palette.text);
        let muted = fill(palette.text_muted);
        let Some(host) = self.connect.wizard.host else {
            return;
        };
        label(
            ui,
            tr_connect(locale, K::ConfigureIntro),
            13.0,
            FAMILY_REGULAR,
            muted,
        );
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            host_label(ui, host, locale, 15.0, FAMILY_BOLD, text);
            if let Some(detected) = self.connect.wizard.detected(host) {
                label(
                    ui,
                    &format!("· {}", detected.label(locale)),
                    12.0,
                    FAMILY_REGULAR,
                    muted,
                );
            }
        });
        ui.add_space(6.0);
        let take_focus = std::mem::take(&mut self.connect.take_focus);
        // Scope (none for the generic client: it is only a manual copy).
        let idle = self.connect.wizard.editable();
        let scoped = host != Host::Generic;
        if scoped {
            ui.horizontal(|ui| {
                label(
                    ui,
                    tr_connect(locale, K::ScopeLabel),
                    13.0,
                    FAMILY_SEMIBOLD,
                    text,
                );
                ui.add_space(8.0);
                for scope in host.scopes() {
                    let selected = self.connect.wizard.scope == *scope;
                    let response = tool_button(
                        ui,
                        None,
                        tr_connect(locale, scope.label()),
                        selected,
                        idle,
                        tr_connect(locale, scope.label()),
                        palette,
                        true,
                    );
                    if take_focus && selected {
                        response.request_focus();
                    }
                    if response.clicked() {
                        self.connect.wizard.set_scope(*scope);
                    }
                }
            });
        }
        if self.connect.wizard.scope == Scope::Project {
            ui.add_space(6.0);
            label(
                ui,
                tr_connect(locale, K::ProjectLabel),
                13.0,
                FAMILY_SEMIBOLD,
                text,
            );
            ui.horizontal(|ui| {
                let browse_w = 190.0;
                let field = egui::TextEdit::singleline(&mut self.connect.field)
                    .id(egui::Id::new(FIELD_ID))
                    .desired_width((ui.available_width() - browse_w).max(160.0))
                    .font(FontId::monospace(12.0));
                let response = ui.add_enabled(idle, field);
                if response.lost_focus() && self.connect.field != self.connect.wizard.project {
                    self.connect.commit_field();
                }
                let can_browse = idle
                    && matches!(self.connect.chooser.backend(), Some(Some(_)))
                    && self.connect.chooser.open_field().is_none();
                if tool_button(
                    ui,
                    Some(Icon::Folder),
                    tr_connect(locale, K::ProjectBrowse),
                    false,
                    can_browse,
                    tr_connect(locale, K::ProjectBrowse),
                    palette,
                    false,
                )
                .clicked()
                {
                    self.connect.browse(ctx, locale);
                }
                if tool_button(
                    ui,
                    None,
                    tr_connect(locale, K::ProjectUse),
                    false,
                    idle,
                    tr_connect(locale, K::ProjectUse),
                    palette,
                    false,
                )
                .clicked()
                {
                    self.connect.commit_field();
                }
            });
            let note = self
                .connect
                .chooser_note
                .or(match self.connect.chooser.backend() {
                    Some(None) => Some(K::ChooserUnavailable),
                    _ => None,
                });
            if let Some(note) = note {
                label(ui, tr_connect(locale, note), 12.0, FAMILY_REGULAR, muted);
            }
        }
        // Proposed change.
        crate::prefs_ui::subheading(ui, tr_connect(locale, K::PreviewHeading), palette);
        if self.connect.wizard.needs_project() {
            marked(
                ui,
                Mark::Info,
                fill(palette.info),
                tr_connect(locale, K::ProjectHint),
                text,
                false,
            );
        } else if self.connect.wizard.busy == Some(Busy::Preview)
            || self.connect.wizard.preview.is_none()
        {
            ui.horizontal(|ui| {
                ui.add(egui::Spinner::new().size(14.0));
                label(
                    ui,
                    tr_connect(locale, K::PreviewLoading),
                    13.0,
                    FAMILY_REGULAR,
                    muted,
                );
            });
        }
        if let Some(preview) = self.connect.wizard.preview.clone() {
            self.connect_preview(ctx, ui, host, &preview, locale, palette);
        } else {
            self.connect_actions(ctx, ui, host, locale, palette);
        }
    }

    /// Apply / Copy / Revert and the outcome of the last one.
    fn connect_actions(
        &mut self,
        ctx: &egui::Context,
        ui: &mut Ui,
        host: Host,
        locale: Locale,
        palette: &theme::Theme,
    ) {
        let text = fill(palette.text);
        ui.add_space(6.0);
        let actions = self.connect.wizard.actions();
        ui.horizontal_wrapped(|ui| {
            if actions.apply != Availability::Hidden {
                let text = if self.connect.wizard.busy == Some(Busy::Apply) {
                    K::Applying
                } else {
                    K::Apply
                };
                if action_button(
                    ui,
                    tr_connect(locale, text),
                    actions.apply,
                    true,
                    locale,
                    palette,
                )
                .clicked()
                {
                    self.connect
                        .connect(ctx, Busy::Apply, ConnectMode::Apply { expect: None });
                }
            }
            if action_button(
                ui,
                tr_connect(locale, K::Copy),
                actions.copy,
                host == Host::Generic,
                locale,
                palette,
            )
            .clicked()
            {
                self.connect.copy(ctx);
            }
            if actions.revert != Availability::Hidden {
                let text = if self.connect.wizard.busy == Some(Busy::Revert) {
                    K::Reverting
                } else {
                    K::Revert
                };
                if action_button(
                    ui,
                    tr_connect(locale, text),
                    actions.revert,
                    false,
                    locale,
                    palette,
                )
                .clicked()
                {
                    self.connect
                        .connect(ctx, Busy::Revert, ConnectMode::Revert { expect: None });
                }
            }
            if matches!(self.connect.wizard.busy, Some(Busy::Apply | Busy::Revert)) {
                ui.add(egui::Spinner::new().size(14.0));
            }
        });
        if self.connect.wizard.copied {
            marked(
                ui,
                Mark::Check,
                fill(palette.action),
                tr_connect(locale, K::Copied),
                text,
                false,
            );
        }
        match &self.connect.wizard.notice {
            Some(Notice::Done(key)) => marked(
                ui,
                Mark::Check,
                fill(palette.action),
                tr_connect(locale, *key),
                text,
                true,
            ),
            Some(Notice::Failed(failure)) => {
                let (message, action) = model::failure_text(locale, Some(host), failure);
                marked(
                    ui,
                    Mark::Warning,
                    fill(palette.warning),
                    &format!("{message} {action}"),
                    text,
                    false,
                );
            }
            None => {}
        }
        ui.add_space(6.0);
    }

    fn connect_preview(
        &mut self,
        ctx: &egui::Context,
        ui: &mut Ui,
        host: Host,
        preview: &model::Preview,
        locale: Locale,
        palette: &theme::Theme,
    ) {
        let text = fill(palette.text);
        let muted = fill(palette.text_muted);
        if let Some(failure) = &preview.error {
            let (message, action) = model::failure_text(locale, Some(host), failure);
            marked(
                ui,
                Mark::Warning,
                fill(palette.warning),
                &format!("{message} {action}"),
                text,
                false,
            );
        } else if let Some(plan) = preview.plan {
            let (mark, ink) = match plan {
                Plan::Unchanged => (Mark::Check, fill(palette.action)),
                Plan::Conflict => (Mark::Warning, fill(palette.warning)),
                _ => (Mark::Info, fill(palette.info)),
            };
            marked(
                ui,
                mark,
                ink,
                tr_connect(locale, plan.state_key()),
                text,
                true,
            );
        }
        ui.add_space(4.0);
        match preview.method {
            Some(Method::File) => {
                label(
                    ui,
                    tr_connect(locale, K::TargetFile),
                    12.0,
                    FAMILY_REGULAR,
                    muted,
                );
                if let Some(target) = &preview.target {
                    mono(ui, target, text);
                }
            }
            Some(Method::Cli) => {
                let intro = match &preview.target {
                    Some(target) => tr_connect_n(locale, K::TargetCli, target),
                    None => tr_connect(locale, K::TargetCliNoFile).to_owned(),
                };
                label(ui, &intro, 12.0, FAMILY_REGULAR, muted);
                if let Some(command) = preview.manual.as_ref().and_then(|m| m.command.as_ref()) {
                    mono(ui, command, text);
                }
            }
            Some(Method::Manual) => {
                label(
                    ui,
                    tr_connect(locale, K::TargetManual),
                    12.0,
                    FAMILY_REGULAR,
                    muted,
                );
            }
            None => {}
        }
        // The buttons right under the state, before the (possibly long) entry.
        self.connect_actions(ctx, ui, host, locale, palette);
        let diff = preview.diff();
        // A conflict shows no diff: Nautaz will not write; the manual block follows.
        if host != Host::Generic && !diff.is_empty() && preview.plan != Some(Plan::Conflict) {
            ui.add_space(4.0);
            egui::Frame::new()
                .fill(fill(palette.surface_muted))
                .corner_radius(CornerRadius::same(theme::RADIUS_CONTROL))
                .inner_margin(egui::Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.spacing_mut().item_spacing.y = 0.0;
                    for (kind, line) in &diff {
                        let color = match kind {
                            DiffKind::Same => text,
                            DiffKind::Added => fill(palette.action),
                            DiffKind::Removed => fill(palette.danger),
                        };
                        mono(ui, &format!("{} {line}", kind.sign()), color);
                    }
                });
        }
        if preview.plan == Some(Plan::Conflict) {
            label(
                ui,
                tr_connect(locale, K::ForeignHidden),
                12.0,
                FAMILY_REGULAR,
                muted,
            );
        }
        if let Some(n) = preview.other_servers.filter(|n| *n > 0) {
            label(
                ui,
                &tr_connect_n(locale, K::OtherServers, n),
                12.0,
                FAMILY_REGULAR,
                muted,
            );
        }
        if let Some(manual) = &preview.manual {
            let show_open = host == Host::Generic
                || preview.error.is_some()
                || preview.plan == Some(Plan::Conflict);
            let body = |ui: &mut Ui| {
                egui::Frame::new()
                    .fill(fill(palette.surface_muted))
                    .corner_radius(CornerRadius::same(theme::RADIUS_CONTROL))
                    .inner_margin(egui::Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        mono(ui, &manual.clipboard(), text);
                    });
            };
            ui.add_space(6.0);
            if show_open {
                label(
                    ui,
                    tr_connect(locale, K::ManualHeading),
                    13.0,
                    FAMILY_SEMIBOLD,
                    text,
                );
                body(ui);
            } else {
                egui::CollapsingHeader::new(
                    RichText::new(tr_connect(locale, K::ManualHeading))
                        .size(13.0)
                        .family(family(FAMILY_SEMIBOLD))
                        .color(text),
                )
                .id_salt("connect-manual")
                .show(ui, body);
            }
        }
    }

    fn connect_verify(
        &mut self,
        ctx: &egui::Context,
        ui: &mut Ui,
        locale: Locale,
        palette: &theme::Theme,
    ) {
        let text = fill(palette.text);
        let muted = fill(palette.text_muted);
        let Some(host) = self.connect.wizard.host else {
            return;
        };
        label(
            ui,
            tr_connect(locale, K::VerifyIntro),
            13.0,
            FAMILY_REGULAR,
            muted,
        );
        ui.add_space(4.0);
        crate::prefs_ui::subheading(ui, tr_connect(locale, K::LevelsHeading), palette);
        if let Some(levels) = self.connect.wizard.levels() {
            for (title, level) in [
                (K::LevelConfigured, levels.configured),
                (K::LevelServer, levels.server),
                (K::LevelAgent, levels.agent),
            ] {
                ui.horizontal(|ui| {
                    let (mark, ink) = level_mark(level, palette);
                    let (rect, _) = ui.allocate_exact_size(vec2(18.0, 20.0), Sense::hover());
                    paint_mark(ui.painter(), rect, mark, ink);
                    ui.allocate_ui_with_layout(
                        vec2(190.0, 20.0),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.set_min_width(190.0);
                            label(ui, tr_connect(locale, title), 14.0, FAMILY_SEMIBOLD, text);
                        },
                    );
                    label(
                        ui,
                        tr_connect(locale, level.label()),
                        13.0,
                        FAMILY_REGULAR,
                        text,
                    );
                });
            }
            ui.add_space(6.0);
            match levels.agent {
                Level::Waiting => {
                    marked(
                        ui,
                        Mark::Info,
                        fill(palette.info),
                        &tr_connect_n(locale, K::AgentHint, host.name(locale)),
                        text,
                        false,
                    );
                    if tool_button(
                        ui,
                        Some(Icon::Refresh),
                        tr_connect(locale, K::Recheck),
                        false,
                        true,
                        tr_connect(locale, K::Recheck),
                        palette,
                        false,
                    )
                    .clicked()
                    {
                        self.connect.observe(ctx);
                    }
                }
                Level::Yes => {
                    if let Some(seen) = self.connect.wizard.seen() {
                        marked(
                            ui,
                            Mark::Check,
                            fill(palette.action),
                            &tr_connect_n(locale, K::AgentSeen, seen),
                            text,
                            false,
                        );
                    }
                }
                Level::NotApplicable => {
                    label(
                        ui,
                        tr_connect(locale, K::GenericAgentNote),
                        12.0,
                        FAMILY_REGULAR,
                        muted,
                    );
                }
                _ => {}
            }
        }
        ui.add_space(12.0);
        let take_focus = std::mem::take(&mut self.connect.take_focus);
        let running = self.connect.wizard.busy == Some(Busy::Doctor);
        let first = self.connect.wizard.stages.is_none();
        let response = tool_button(
            ui,
            Some(Icon::Refresh),
            tr_connect(locale, if first { K::RunChecks } else { K::RunAgain }),
            first,
            !running,
            tr_connect(locale, K::RunAgain),
            palette,
            first,
        );
        if take_focus {
            response.request_focus();
        }
        if response.clicked() {
            self.connect.doctor(ctx);
        }
        ui.add_space(6.0);
        if let Some(stages) = self.connect.wizard.stages.clone() {
            for ((_, title), state) in model::STAGES.iter().zip(&stages) {
                crate::prefs_ui::row_divider(ui, palette);
                ui.add_space(6.0);
                ui.horizontal_top(|ui| {
                    let (rect, _) = ui.allocate_exact_size(vec2(18.0, 20.0), Sense::hover());
                    match state {
                        StageState::Running => {
                            ui.put(rect, egui::Spinner::new().size(14.0));
                        }
                        StageState::Pass(_) => {
                            paint_mark(ui.painter(), rect, Mark::Check, fill(palette.action))
                        }
                        StageState::Fail(_) => {
                            paint_mark(ui.painter(), rect, Mark::Cross, fill(palette.danger))
                        }
                        StageState::Skip(_) | StageState::Waiting => {
                            paint_mark(ui.painter(), rect, Mark::Dash, muted)
                        }
                    }
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.horizontal(|ui| {
                            label(ui, tr_connect(locale, *title), 14.0, FAMILY_SEMIBOLD, text);
                            label(
                                ui,
                                &format!("· {}", tr_connect(locale, state.label())),
                                13.0,
                                FAMILY_REGULAR,
                                muted,
                            );
                        });
                        match state {
                            StageState::Pass(Some(detail)) => mono(ui, detail, muted),
                            StageState::Fail(failure) => {
                                let (message, action) =
                                    model::failure_text(locale, Some(host), failure);
                                label(
                                    ui,
                                    &format!("{message} {action}"),
                                    12.0,
                                    FAMILY_REGULAR,
                                    fill(palette.danger),
                                );
                            }
                            StageState::Skip(why) => {
                                label(ui, tr_connect(locale, *why), 12.0, FAMILY_REGULAR, muted);
                            }
                            _ => {}
                        }
                    });
                });
                ui.add_space(4.0);
            }
        }
    }

    /// Settings › Agentes: «Conectar mi agente» and the per-host summary.
    pub(crate) fn agents_connect_block(
        &mut self,
        ui: &mut Ui,
        locale: Locale,
        palette: &theme::Theme,
    ) {
        let text = fill(palette.text);
        let muted = fill(palette.text_muted);
        if self
            .connect
            .listed_at
            .is_none_or(|at| at.elapsed() > SUMMARY_TTL)
            && !self.connect.wizard.listing
        {
            let ctx = ui.ctx().clone();
            self.connect.list(&ctx);
        }
        label(
            ui,
            tr_connect(locale, K::AgentsConnectHint),
            12.0,
            FAMILY_REGULAR,
            muted,
        );
        ui.add_space(4.0);
        let response = tool_button(
            ui,
            None,
            tr_connect(locale, K::Title),
            true,
            true,
            tr_connect(locale, K::Title),
            palette,
            true,
        );
        if response.clicked() {
            let ctx = ui.ctx().clone();
            self.open_connect_from_settings(&ctx);
        }
        crate::prefs_ui::subheading(ui, tr_connect(locale, K::SummaryHeading), palette);
        let Some(clients) = self.connect.wizard.clients.clone() else {
            ui.horizontal(|ui| {
                ui.add(egui::Spinner::new().size(14.0));
                label(
                    ui,
                    tr_connect(locale, K::SummaryChecking),
                    12.0,
                    FAMILY_REGULAR,
                    muted,
                );
            });
            return;
        };
        for row in model::summary(
            &clients,
            self.connect.wizard.mcp_passed,
            &self.connect.wizard.observed,
        ) {
            crate::prefs_ui::row_divider(ui, palette);
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                host_label(ui, row.host, locale, 14.0, FAMILY_SEMIBOLD, text);
                label(
                    ui,
                    &format!("· {}", row.detected.label(locale)),
                    12.0,
                    FAMILY_REGULAR,
                    muted,
                );
            });
            ui.horizontal_wrapped(|ui| {
                for (title, level) in [
                    (K::LevelConfigured, row.levels.configured),
                    (K::LevelServer, row.levels.server),
                    (K::LevelAgent, row.levels.agent),
                ] {
                    let (mark, ink) = level_mark(level, palette);
                    let (rect, _) = ui.allocate_exact_size(vec2(16.0, 18.0), Sense::hover());
                    paint_mark(ui.painter(), rect, mark, ink);
                    label(
                        ui,
                        &format!(
                            "{}: {}",
                            tr_connect(locale, title),
                            tr_connect(locale, level.label())
                        ),
                        12.0,
                        FAMILY_REGULAR,
                        text,
                    );
                    ui.add_space(10.0);
                }
            });
            if let Some(seen) = &row.seen {
                label(
                    ui,
                    &tr_connect_n(locale, K::AgentSeen, seen),
                    12.0,
                    FAMILY_REGULAR,
                    muted,
                );
            }
            ui.add_space(6.0);
        }
        crate::prefs_ui::row_divider(ui, palette);
        ui.add_space(8.0);
    }

    /// State for the `ui.connect` hook.
    pub(crate) fn connect_report(&self, locale: Locale) -> Value {
        let mut report = self.connect.wizard.report(locale);
        report["clipboard"] = json!(self.connect.clipboard);
        report["chooser"] = json!(self.connect.chooser.backend().flatten().map(|b| b.as_str()));
        report["browsing"] = json!(self.connect.chooser.open_field().is_some());
        report["fromSettings"] = json!(self.connect.from_settings);
        report["modal"] =
            json!(
                self.connect
                    .rect
                    .map(|r| [r.left(), r.top(), r.width(), r.height()])
            );
        report["summary"] = json!(self.connect.wizard.clients.as_ref().map(|clients| {
            model::summary(clients, self.connect.wizard.mcp_passed, &self.connect.wizard.observed)
                .into_iter()
                .map(|row| json!({"client": row.host.id(), "levels": row.levels.to_json(), "seen": row.seen}))
                .collect::<Vec<_>>()
        }));
        report
    }

    /// Desktop-only stdin hook (tests and demos; not protocol). `{"method":"ui.connect",
    /// "params":{...}}` runs the same paths as the assistant's controls, at most one of:
    /// `open: true|false` (`from: "settings"` opens it as Settings › Agentes does),
    /// `choose: host`, `next`, `back`, `scope: user|project`, `project: path` (as typed and
    /// committed), `preview` (read again), `apply`, `revert`, `copy`, `doctor`, `recheck`,
    /// `summary` (read the clients again), `browse: {result: path|"cancel"}` (a simulated
    /// chooser answer) or `browse: {real: true}`. Without params it reports. Work runs on a
    /// worker thread: the reply is the state at submission; poll for the result.
    pub(crate) fn ui_connect_command(
        &mut self,
        ctx: &egui::Context,
        line: &[u8],
        start: Instant,
    ) -> Option<Response> {
        let value: Value = serde_json::from_slice(line).ok()?;
        if value.get("method")?.as_str()? != "ui.connect" {
            return None;
        }
        let id = value["id"].as_str().unwrap_or("invalid").to_owned();
        let params = value.get("params").cloned().unwrap_or_default();
        let locale = self.prefs.locale();
        let invalid = |message: &str| CommandError::invalid_argument(message.to_owned());
        let result: Result<Value, CommandError> = (|| {
            if params.as_object().is_none_or(|p| p.is_empty()) {
                return Ok(Value::Null);
            }
            if let Some(open) = params.get("open").and_then(Value::as_bool) {
                if open {
                    if params["from"] == "settings" {
                        self.open_connect_from_settings(ctx);
                    } else {
                        self.open_connect_from_empty(ctx);
                    }
                } else if self.connect.is_open() {
                    self.close_connect();
                }
                return Ok(Value::Null);
            }
            if params.get("summary").is_some() {
                self.connect.listed_at = None;
                self.connect.list(ctx);
                return Ok(Value::Null);
            }
            if !self.connect.is_open() {
                return Err(invalid("the assistant is closed (open it first)"));
            }
            let busy = |viewer: &Viewer| !viewer.connect.wizard.editable();
            if let Some(host) = params["choose"].as_str() {
                let host = Host::parse(host)
                    .ok_or_else(|| invalid("choose: claude-code|codex|cursor|generic"))?;
                if busy(self) {
                    return Err(invalid("busy"));
                }
                self.connect.wizard.choose(host);
                self.connect.field = self.connect.wizard.project.clone();
                return Ok(Value::Null);
            }
            if params.get("next").is_some() {
                return Ok(json!(self.connect.go_next(ctx)));
            }
            if params.get("back").is_some() {
                return Ok(json!(self.connect.go_back()));
            }
            if let Some(scope) = params["scope"].as_str() {
                let scope = Scope::parse(scope).ok_or_else(|| invalid("scope: user|project"))?;
                return Ok(json!(self.connect.wizard.set_scope(scope)));
            }
            if let Some(project) = params["project"].as_str() {
                if busy(self) {
                    return Err(invalid("busy"));
                }
                self.connect.field = project.to_owned();
                self.connect.commit_field();
                return Ok(Value::Null);
            }
            if params.get("preview").is_some() {
                if self.connect.wizard.busy.is_some() {
                    return Err(invalid("busy"));
                }
                self.connect.wizard.stale = true;
                return Ok(Value::Null);
            }
            if params.get("apply").is_some() {
                if !self.connect.wizard.actions().apply.enabled() {
                    return Err(invalid("apply is not available in this state"));
                }
                return Ok(json!(self.connect.connect(
                    ctx,
                    Busy::Apply,
                    ConnectMode::Apply { expect: None }
                )));
            }
            if params.get("revert").is_some() {
                if !self.connect.wizard.actions().revert.enabled() {
                    return Err(invalid("revert is not available in this state"));
                }
                return Ok(json!(self.connect.connect(
                    ctx,
                    Busy::Revert,
                    ConnectMode::Revert { expect: None }
                )));
            }
            if params.get("copy").is_some() {
                return if self.connect.copy(ctx) {
                    Ok(json!(self.connect.clipboard))
                } else {
                    Err(invalid("nothing to copy yet"))
                };
            }
            if params.get("doctor").is_some() {
                return Ok(json!(self.connect.doctor(ctx)));
            }
            if params.get("recheck").is_some() {
                self.connect.observe(ctx);
                return Ok(Value::Null);
            }
            if let Some(browse) = params.get("browse") {
                if let Some(result) = browse["result"].as_str() {
                    self.connect
                        .chooser_answer(chooser_model::simulated_outcome(result));
                    return Ok(Value::Null);
                }
                if browse["real"] == json!(true) {
                    return Ok(json!(self.connect.browse(ctx, locale)));
                }
                return Err(invalid("browse: {result} or {real:true}"));
            }
            Err(invalid("unknown ui.connect params"))
        })();
        let reply = result.map(|extra| {
            let mut report = self.connect_report(locale);
            if !extra.is_null() {
                report["result"] = extra;
            }
            report
        });
        Some(respond(id, start, reply))
    }
}
