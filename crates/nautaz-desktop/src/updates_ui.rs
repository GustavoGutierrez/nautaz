//! Spec 059: the card of a new version, Settings › «Actualizaciones» and the `ui.updates`
//! stdin hook.
//!
//! Everything goes through [`crate::updates_port`] on one worker thread at a time. Only the
//! controls drawn here (and the test hook on the process's own stdin) start an install.

use crate::engines_port::{self, EngineRequest};
use crate::engines_ui::{small, strong};
use crate::i18n::Locale;
use crate::prefs_ui::note;
use crate::session_ui::warning_line;
use crate::shell::tool_button;
use crate::updates_i18n::{UpKey as K, tr_up, tr_up_n};
use crate::updates_model::{self as model, Failure, Offer, State, Step};
use crate::updates_port::{self as port, UpdateRequest};
use crate::{Viewer, fill};
use eframe::egui::{self, FontFamily, Margin, Response, RichText, Stroke, Ui, vec2};
use nautaz_protocol::{Response as Reply, respond};
use nautaz_theme as theme;
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

const DAY: Duration = Duration::from_secs(24 * 60 * 60);
const CARD_WIDTH: f32 = 380.0;

enum Msg {
    Step(Step),
    Done(Value),
}

#[derive(Default)]
pub(crate) struct UpdatesUi {
    state: State,
    /// The card is on screen (it also shows in its Settings section).
    open: bool,
    rx: Option<mpsc::Receiver<Msg>>,
    cancel: Arc<AtomicBool>,
    checked_at: Option<Instant>,
    /// `Status`: read at start and after each change.
    status: Value,
    link_error: Option<String>,
    copied: bool,
    rect: Option<egui::Rect>,
    /// Part of the card is out of sight.
    clipped: bool,
    /// The buttons drawn, for the test report.
    buttons: Vec<String>,
    announced: Option<String>,
}

/// What a button of the card asks for.
enum Next {
    Install,
    Cancel,
    Later,
    Skip,
    Restart,
    Page(String),
    Copy(String),
}

impl UpdatesUi {
    /// The new version is installed and this window still runs the old one.
    pub fn ready(&self) -> bool {
        matches!(self.state, State::Ready(_))
    }

    /// Settings, which are only a file: no worker.
    fn settings(&mut self, request: &UpdateRequest) {
        let Some(port) = port::port() else {
            return;
        };
        let answer = port.run(request, &mut |_, _, _| {}, &AtomicBool::new(false));
        if answer["ok"] != true {
            eprintln!(
                "nautaz desktop: warning: {}",
                Failure::parse(&answer["error"]).detail()
            );
        }
        let status = port.run(
            &UpdateRequest::Status,
            &mut |_, _, _| {},
            &AtomicBool::new(false),
        );
        self.status = status["result"].clone();
    }

    fn spawn(&mut self, ctx: &egui::Context, request: UpdateRequest) -> bool {
        let Some(port) = port::port() else {
            return false;
        };
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        self.cancel = Arc::default();
        let cancel = self.cancel.clone();
        let spawned = std::thread::Builder::new()
            .name("nautaz-updates".into())
            .spawn(move || {
                let mut shown: Option<Instant> = None;
                let mut progress = |name: &str, done, total| {
                    let Some(step) = Step::parse(name, done, total) else {
                        return;
                    };
                    // A download reports every block; the eye needs far less.
                    let soon = shown.is_some_and(|at| at.elapsed() < Duration::from_millis(100));
                    if step.fraction().is_some() && soon && done < total {
                        return;
                    }
                    shown = Some(Instant::now());
                    let _ = tx.send(Msg::Step(step));
                    ctx.request_repaint();
                };
                let answer = port.run(&request, &mut progress, &cancel);
                let _ = tx.send(Msg::Done(answer));
                ctx.request_repaint();
            });
        self.rx = spawned.is_ok().then_some(rx);
        spawned.is_ok()
    }

    fn check(&mut self, ctx: &egui::Context, manual: bool) {
        if self.rx.is_some() || !self.state.may_check(manual) {
            return;
        }
        self.checked_at = Some(Instant::now());
        self.link_error = None;
        if self.spawn(ctx, UpdateRequest::Check { manual }) && manual {
            self.state = State::Checking { manual };
        }
    }

    fn install(&mut self, ctx: &egui::Context) {
        let (State::Available(offer) | State::Failed(offer, _)) = &self.state else {
            return;
        };
        let offer = offer.clone();
        // A daily check in progress is dropped.
        self.rx = None;
        let version = offer.latest.clone();
        if offer.blocked.is_none() && self.spawn(ctx, UpdateRequest::Install { version }) {
            self.state = State::Installing {
                offer,
                step: Step::Verifying,
                cancelling: false,
            };
        }
    }

    fn cancel(&mut self) {
        if let State::Installing {
            step: Step::Downloading { .. },
            cancelling,
            ..
        } = &mut self.state
        {
            *cancelling = true;
            self.cancel.store(true, Ordering::Relaxed);
        }
    }

    fn finish(&mut self, answer: &Value) {
        match std::mem::take(&mut self.state) {
            State::Installing {
                offer, cancelling, ..
            } => {
                self.state = model::installed(offer, cancelling, answer);
                self.open = true;
            }
            before => {
                let manual = matches!(before, State::Checking { manual: true });
                let (state, opens) = model::checked(manual, before, answer);
                self.state = state;
                self.open |= opens;
            }
        }
    }
}

impl Viewer {
    /// Starts the checks and takes what the worker says (every frame).
    pub(crate) fn poll_updates(&mut self, ctx: &egui::Context) {
        if self.updates.checked_at.is_none() {
            self.updates.settings(&UpdateRequest::Status);
        }
        if self
            .updates
            .checked_at
            .is_none_or(|checked| checked.elapsed() >= DAY)
        {
            self.updates.checked_at = Some(Instant::now());
            self.updates.check(ctx, false);
        }
        while let Some(rx) = &self.updates.rx {
            let answer = match rx.try_recv() {
                Ok(Msg::Step(now)) => {
                    if let State::Installing { step, .. } = &mut self.updates.state {
                        *step = now;
                    }
                    continue;
                }
                Ok(Msg::Done(answer)) => answer,
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => json!({"ok": false, "error": {
                    "code": "UPDATE_IO", "message": "the update worker stopped",
                }}),
            };
            self.updates.rx = None;
            self.updates.finish(&answer);
        }
    }

    /// Why «Reiniciar» waits; tests that run are never cut.
    fn update_waits(&self) -> Option<K> {
        if self.runner.running() {
            Some(K::ReadyRunning)
        } else {
            self.engines.busy().then_some(K::WhyEngineWork)
        }
    }

    fn update_action(&mut self, ctx: &egui::Context, next: Next, locale: Locale) {
        match next {
            Next::Install => self.updates.install(ctx),
            Next::Cancel => self.updates.cancel(),
            Next::Later => self.updates.open = false,
            Next::Skip => {
                self.updates.open = false;
                if let Some(version) = self.updates.state.offer().map(|o| o.latest.clone()) {
                    self.updates.settings(&UpdateRequest::Skip { version });
                }
            }
            Next::Restart => {
                if self.closing || self.update_waits().is_some() {
                    return;
                }
                let check = EngineRequest::CheckRestart;
                let answer = engines_port::port().map(|port| port.run(&check, &mut |_| {}));
                match answer {
                    Some(answer) if answer["ok"] == true => {
                        engines_port::request_restart();
                        self.closing = true;
                    }
                    answer => {
                        let error = answer.unwrap_or_default()["error"].clone();
                        self.updates.link_error = Some(Failure::parse(&error).detail());
                    }
                }
            }
            Next::Page(page) => {
                self.updates.link_error = crate::about_ui::open_fixed_url(&page)
                    .err()
                    .map(|error| tr_up_n(locale, K::LinkFailed, error));
            }
            Next::Copy(command) => {
                ctx.copy_text(command);
                self.updates.copied = true;
            }
        }
    }

    /// The card, over the workspace and never over a modal.
    pub(crate) fn update_card(&mut self, ctx: &egui::Context, locale: Locale, modal: bool) {
        self.updates.rect = None;
        if !self.updates.open || modal || self.updates.state.offer().is_none() {
            return;
        }
        let palette = crate::active_palette(ctx);
        let screen = ctx.content_rect();
        let width = CARD_WIDTH.min(screen.width() - 32.0);
        let area = egui::Area::new(egui::Id::new("nautaz-update"))
            .order(egui::Order::Foreground)
            .anchor(
                egui::Align2::RIGHT_BOTTOM,
                vec2(-16.0, -16.0 - theme::density::STATUS_BAR_HEIGHT),
            )
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(fill(palette.surface))
                    .stroke(Stroke::new(1.0_f32, fill(palette.border)))
                    .corner_radius(theme::RADIUS_PANEL)
                    .inner_margin(Margin::same(16))
                    .show(ui, |ui| {
                        ui.set_width(width - 34.0);
                        // Whatever the height of the window, every button can be reached. The
                        // area remembers the height of the last state: `min_scrolled_height`
                        // lets a taller one grow.
                        let height = (screen.height() - 140.0).max(80.0);
                        let body = egui::ScrollArea::vertical()
                            .max_height(height)
                            .min_scrolled_height(height)
                            .show(ui, |ui| self.update_body(ui, locale, &palette));
                        self.updates.clipped = body.content_size.y > body.inner_rect.height() + 1.0;
                        body.inner
                    })
                    .inner
            });
        self.updates.rect = Some(area.response.rect);
        let next = area.inner.or_else(|| {
            // Escape closes it when the keyboard is in it.
            let inside = ctx
                .memory(|memory| memory.focused())
                .and_then(|id| ctx.read_response(id))
                .is_some_and(|focused| focused.layer_id == area.response.layer_id);
            let escape = inside
                && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
            escape.then_some(Next::Later)
        });
        if let Some(next) = next {
            self.update_action(ctx, next, locale);
        }
    }

    /// Title, what happens and the buttons of the current state.
    fn update_body(&mut self, ui: &mut Ui, locale: Locale, palette: &theme::Theme) -> Option<Next> {
        let state = self.updates.state.clone();
        let offer = state.offer()?;
        ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
        let mut row = Buttons {
            locale,
            palette,
            next: None,
            drawn: Vec::new(),
        };
        let title = match &state {
            State::Available(_) => K::TitleAvailable,
            State::Installing { .. } => K::TitleInstalling,
            State::Ready(_) => K::TitleReady,
            _ => K::TitleFailed,
        };
        let title = tr_up(locale, title);
        strong(ui, title, 16.0, palette);
        let versions = RichText::new(format!("{} → {}", offer.current, offer.latest));
        ui.label(
            versions
                .size(12.0)
                .family(FontFamily::Monospace)
                .color(fill(palette.text_muted)),
        );
        let text = fill(palette.text);
        let mut said = title.to_owned();
        match &state {
            State::Available(offer) => {
                for line in offer.lines(locale) {
                    small(ui, &line, text);
                }
                let command = offer.blocked.as_ref().and_then(|b| b.command.as_deref());
                if let Some(command) = command {
                    small(ui, tr_up(locale, K::ByCommand), fill(palette.text_muted));
                    let shown = RichText::new(command)
                        .size(12.0)
                        .family(FontFamily::Monospace);
                    ui.add(egui::Label::new(shown.color(text)).wrap());
                }
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    match (&offer.blocked, command) {
                        (None, _) => row.add(ui, K::Install, true, None, Next::Install),
                        (_, Some(command)) => {
                            let label = if self.updates.copied {
                                K::Copied
                            } else {
                                K::CopyCommand
                            };
                            row.add(ui, label, true, None, Next::Copy(command.into()));
                        }
                        _ => {
                            let page = Next::Page(offer.page.clone());
                            row.add(ui, K::OpenPage, true, None, page);
                        }
                    }
                    row.notes(ui, offer);
                    row.add(ui, K::Later, false, None, Next::Later);
                    row.add(ui, K::Skip, false, None, Next::Skip);
                });
            }
            State::Installing {
                step, cancelling, ..
            } => {
                let words = step.text(locale);
                small(ui, &words, text);
                match step.fraction() {
                    Some(share) => {
                        ui.add(
                            egui::ProgressBar::new(share)
                                .desired_height(8.0)
                                .corner_radius(4.0)
                                .fill(fill(palette.action)),
                        );
                    }
                    None => {
                        said = words;
                        ui.add(egui::Spinner::new().size(16.0).color(fill(palette.action)));
                    }
                }
                small(ui, tr_up(locale, K::KeepsWorking), fill(palette.text_muted));
                if matches!(step, Step::Downloading { .. }) {
                    ui.add_space(4.0);
                    if *cancelling {
                        small(ui, tr_up(locale, K::Cancelling), fill(palette.text_muted));
                    } else {
                        row.add(ui, K::Cancel, false, None, Next::Cancel);
                    }
                }
            }
            State::Ready(offer) => {
                small(ui, tr_up(locale, K::ReadyBody), text);
                let spaces = self.engine_view.surfaces.len();
                if spaces > 0 {
                    warning_line(ui, &tr_up_n(locale, K::ReadySpaces, spaces), palette);
                }
                let why = self.update_waits();
                if let Some(why) = why {
                    warning_line(ui, tr_up(locale, why), palette);
                }
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    row.add(ui, K::Restart, true, why, Next::Restart);
                    row.notes(ui, offer);
                    row.add(ui, K::Later, false, None, Next::Later);
                });
            }
            State::Failed(offer, failure) => {
                said = tr_up(locale, failure.key()).to_owned();
                failure_lines(ui, failure, locale, palette);
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    row.add(ui, K::Retry, true, None, Next::Install);
                    let page = Next::Page(offer.page.clone());
                    row.add(ui, K::OpenPage, false, None, page);
                    row.add(ui, K::Later, false, None, Next::Later);
                });
            }
            _ => {}
        }
        if let Some(error) = &self.updates.link_error {
            warning_line(ui, error, palette);
        }
        self.updates.buttons = row.drawn;
        // Each new state reaches assistive technology.
        if self.updates.announced.as_deref() != Some(&said) {
            let info = egui::WidgetInfo::labeled(egui::WidgetType::Label, true, &said);
            ui.ctx().output_mut(|output| {
                output
                    .events
                    .push(egui::output::OutputEvent::ValueChanged(info))
            });
            self.updates.announced = Some(said);
        }
        row.next
    }

    /// Settings «Actualizaciones».
    pub(crate) fn updates_section(&mut self, ui: &mut Ui, locale: Locale, palette: &theme::Theme) {
        let ctx = ui.ctx().clone();
        small(ui, tr_up(locale, K::Intro), fill(palette.text_muted));
        ui.add_space(8.0);
        let before = self.updates.status["autoCheck"] == true;
        let mut on = before;
        Self::glow_switch(
            ui,
            tr_up(locale, K::AutoCheck),
            Some(tr_up(locale, K::AutoCheckHint)),
            "nautaz-update-auto",
            &mut on,
            palette,
        );
        if on != before {
            self.updates.settings(&UpdateRequest::AutoCheck(on));
        }
        match self.updates.status["offBecause"].as_str() {
            Some("environment" | "ci") => note(ui, tr_up(locale, K::OffEnvironment), palette),
            Some("development") => note(ui, tr_up(locale, K::OffDevelopment), palette),
            _ => {}
        }
        ui.add_space(12.0);
        let version = crate::prefs_ui::version();
        let line = match &self.updates.state {
            State::Checking { .. } => tr_up(locale, K::Checking).to_owned(),
            State::UpToDate => tr_up_n(locale, K::UpToDate, version),
            _ => tr_up_n(locale, K::Installed, version),
        };
        small(ui, &line, fill(palette.text));
        let engines = self.engines.engines();
        if engines.is_some_and(crate::engines_model::Engines::lost_chromium) {
            note(ui, tr_up(locale, K::LostChromium), palette);
        }
        if let State::CheckFailed(failure) = &self.updates.state {
            failure_lines(ui, failure, locale, palette);
        }
        ui.add_space(4.0);
        let checking = self.updates.state.busy();
        let label = tr_up(locale, K::CheckNow);
        if !self.updates.ready() {
            let check = tool_button(ui, None, label, false, !checking, label, palette, false);
            self.claim_first_focus(&check);
            if check.clicked() {
                self.updates.check(&ctx, true);
            }
        }
        if self.updates.state.offer().is_some() {
            ui.add_space(12.0);
            let next = egui::Frame::new()
                .fill(fill(palette.surface_muted))
                .stroke(Stroke::new(1.0_f32, fill(palette.border)))
                .corner_radius(theme::RADIUS_CONTROL)
                .inner_margin(Margin::same(12))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    self.update_body(ui, locale, palette)
                })
                .inner;
            if let Some(next) = next {
                self.update_action(&ctx, next, locale);
            }
        }
    }

    /// `ui.updates` and `ui.view`.
    pub(crate) fn updates_report(&self, locale: Locale) -> Value {
        let ui = &self.updates;
        let (step, text, fraction) = match &ui.state {
            State::Installing { step, .. } => {
                (Some(*step), Some(step.text(locale)), step.fraction())
            }
            _ => (None, None, None),
        };
        let failure = match &ui.state {
            State::CheckFailed(failure) | State::Failed(_, failure) => Some(failure),
            _ => None,
        };
        json!({
            "state": ui.state.id(),
            "checking": ui.rx.is_some() && step.is_none(),
            "card": ui.rect.map(|r| [r.min.x, r.min.y, r.width(), r.height()]),
            "clipped": ui.clipped,
            "latest": ui.state.offer().map(|offer| &offer.latest),
            "lines": ui.state.offer().map(|offer| offer.lines(locale)),
            "blocked": ui.state.offer().and_then(|offer| offer.blocked.as_ref()).map(|blocked| json!({
                "code": blocked.code, "reason": blocked.reason, "command": blocked.command,
            })),
            "step": text,
            "fraction": fraction,
            "buttons": ui.buttons,
            "failure": failure.map(|failure| json!({
                "code": failure.code,
                "text": tr_up(locale, failure.key()),
                "detail": failure.detail(),
            })),
            "restart": ui.ready().then(|| self.update_waits().is_none()),
            "linkError": ui.link_error,
            "settings": ui.status,
        })
    }

    /// Desktop-only stdin hook (tests and demos; not protocol).
    /// `{"method":"ui.updates","params":{...}}` with at most one of `open`, `check`,
    /// `install`, `cancel`, `later`, `skip`, `restart`: `true`, and `auto: bool`: the controls
    /// of the card and the section. Without params it reports.
    pub(crate) fn ui_updates_command(
        &mut self,
        ctx: &egui::Context,
        line: &[u8],
        start: Instant,
    ) -> Option<Reply> {
        let value: Value = serde_json::from_slice(line).ok()?;
        if value.get("method")?.as_str()? != "ui.updates" {
            return None;
        }
        let id = value["id"].as_str().unwrap_or("invalid").to_owned();
        let params = value.get("params").cloned().unwrap_or_default();
        let locale = self.prefs.locale();
        let asked = |name: &str| params[name] == true;
        let next = [
            ("install", Next::Install),
            ("cancel", Next::Cancel),
            ("later", Next::Later),
            ("skip", Next::Skip),
            ("restart", Next::Restart),
        ]
        .into_iter()
        .find_map(|(name, next)| asked(name).then_some(next));
        if let Some(next) = next {
            self.update_action(ctx, next, locale);
        } else if asked("open") {
            self.view.prefs_section = crate::settings_nav::Section::Updates;
            self.view.prefs_search.clear();
            self.view.prefs_request = Some(true);
        } else if asked("check") {
            self.updates.check(ctx, true);
        } else if let Some(on) = params["auto"].as_bool() {
            self.updates.settings(&UpdateRequest::AutoCheck(on));
        }
        Some(respond(
            id,
            start,
            Ok::<_, String>(self.updates_report(locale)),
        ))
    }
}

struct Buttons<'a> {
    locale: Locale,
    palette: &'a theme::Theme,
    next: Option<Next>,
    drawn: Vec<String>,
}

impl Buttons<'_> {
    fn add(&mut self, ui: &mut Ui, label: K, primary: bool, why: Option<K>, next: Next) {
        let label = tr_up(self.locale, label);
        let reason = why.map(|why| tr_up(self.locale, why));
        let enabled = reason.is_none();
        let tooltip = reason.unwrap_or(label);
        let filled = primary && enabled;
        let button: Response = tool_button(
            ui,
            None,
            label,
            filled,
            enabled,
            tooltip,
            self.palette,
            primary,
        );
        self.drawn.push(label.to_owned());
        if button.clicked() {
            self.next = Some(next);
        }
    }

    fn notes(&mut self, ui: &mut Ui, offer: &Offer) {
        if let Some(page) = offer.notes(self.locale) {
            self.add(ui, K::WhatsNew, false, None, Next::Page(page.into()));
        }
    }
}

fn failure_lines(ui: &mut Ui, failure: &Failure, locale: Locale, palette: &theme::Theme) {
    warning_line(ui, tr_up(locale, failure.key()), palette);
    let detail = RichText::new(failure.detail())
        .size(11.0)
        .family(FontFamily::Monospace);
    ui.add(egui::Label::new(detail.color(fill(palette.text_muted))).wrap());
}
