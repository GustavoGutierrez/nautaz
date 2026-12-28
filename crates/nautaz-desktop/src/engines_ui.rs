//! Specs 055–057 (N01–N06, M12, M14, M15, M18): Settings › «Motores web», what the window
//! says while it has no engine, the restart offer and the `ui.engines` stdin hook.
//!
//! Everything goes through [`crate::engines_port`]: one worker thread per job, its phases
//! and its answer come back over a channel polled each frame, and the list is read again
//! after every job. Only the controls drawn here (and the test hook on the process's own
//! stdin) start a job: no protocol command, socket request or `source` label can (M14).
//! The path of the public key is kept in memory while the form is open and never saved.

use crate::engines_i18n::{EngKey as K, tr_eng, tr_eng_n};
use crate::engines_model::{
    self as model, Availability, Build, CHROMIUM, Engines, Failure, Manage, Preview, Restart, Work,
};
use crate::engines_port::{self as port, EngineRequest};
use crate::file_chooser::Chooser;
use crate::file_chooser_model::{self as chooser_model, Outcome, Pick};
use crate::i18n::Locale;
use crate::memory_ui::format_bytes;
use crate::prefs_ui::{Segment, row_divider, segmented, setting_row, subheading};
use crate::session_ui::warning_line;
use crate::settings_nav::Section;
use crate::shell::{Icon, tool_button};
use crate::updates_i18n::{UpKey, tr_up};
use crate::{FAMILY_BOLD, FAMILY_REGULAR, FAMILY_SEMIBOLD, Viewer, family, fill};
use eframe::egui::{self, FontFamily, Margin, Response, RichText, Stroke, Ui, vec2};
use nautaz_protocol::{ConnectionState, Response as Reply, respond};
use nautaz_theme as theme;
use serde_json::{Value, json};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// The list is read again at most this often while the section shows (CLI changes).
const REFRESH: Duration = Duration::from_secs(10);
const LABEL_WIDTH: f32 = 150.0;

enum Msg {
    Phase(String),
    /// `(answer, the list afterwards)`.
    Done(Value, Value),
}

/// The install form: two files the person picks, then the review of the package.
#[derive(Default)]
struct Form {
    /// Spec 059: the package published by Nautaz; no files to pick.
    published: bool,
    descriptor: String,
    key: String,
    preview: Option<Preview>,
    note: Option<K>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Confirm {
    Remove,
    RemovePrevious,
}

/// Control that takes the keyboard focus when the one that had it goes away.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Focus {
    Descriptor,
    InstallNow,
    Cancel,
    Main,
}

pub(crate) struct EnginesUi {
    /// The window has an engine and can open pages.
    pub browser: bool,
    list: Option<Result<Engines, Failure>>,
    listed_at: Option<Instant>,
    /// Reading the list with no job running.
    listing: bool,
    /// The job on the worker, with the phase shown.
    work: Option<(Work, K)>,
    /// Percent of the download.
    downloaded: Option<u8>,
    rx: Option<mpsc::Receiver<Msg>>,
    done: Option<(Work, Value)>,
    failure: Option<Failure>,
    form: Option<Form>,
    confirm: Option<Confirm>,
    focus: Option<Focus>,
    /// The job was started from the keyboard: give the focus back when it ends.
    keyboard: bool,
    /// Last text announced to assistive technology.
    announced: Option<String>,
    restarting: bool,
    chooser: Chooser,
    parent_xid: Option<u32>,
}

impl EnginesUi {
    pub fn new(browser: bool, parent_xid: Option<u32>) -> Self {
        Self {
            browser,
            list: None,
            listed_at: None,
            listing: false,
            work: None,
            downloaded: None,
            rx: None,
            done: None,
            failure: None,
            form: None,
            confirm: None,
            focus: None,
            keyboard: false,
            announced: None,
            restarting: false,
            chooser: Chooser::default(),
            parent_xid,
        }
    }

    fn engines(&self) -> Option<&Engines> {
        self.list.as_ref()?.as_ref().ok()
    }

    pub fn busy(&self) -> bool {
        self.work.is_some() || self.restarting
    }

    /// Why the installed engine is not running in this window, once nothing else fixed it.
    fn start_failure(&self) -> Option<Failure> {
        let line = port::start_error().filter(|_| !self.browser)?;
        let fixed = self
            .engines()
            .is_some_and(|engines| engines.restart().is_some() || engines.active().is_none());
        (!fixed).then(|| Failure::from_line(line))
    }

    /// Why nothing that needs a browser works here; `None` when it does.
    pub fn missing(&self) -> Option<K> {
        if self.browser {
            return None;
        }
        if self.start_failure().is_some() {
            return Some(K::NeedsRepair);
        }
        Some(self.engines().map_or(K::NeedsEngine, Engines::missing))
    }

    fn spawn(&mut self, ctx: &egui::Context, request: Option<EngineRequest>) -> bool {
        let Some(port) = port::port() else {
            return false;
        };
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("nautaz-engines".into())
            .spawn(move || {
                let mut progress = |phase: &str| {
                    let _ = tx.send(Msg::Phase(phase.to_owned()));
                    ctx.request_repaint();
                };
                let answer = request.map(|request| port.run(&request, &mut progress));
                let list = port.run(&EngineRequest::List, &mut |_| {});
                let _ = tx.send(Msg::Done(answer.unwrap_or_default(), list));
                ctx.request_repaint();
            });
        self.rx = spawned.is_ok().then_some(rx);
        spawned.is_ok()
    }

    /// For the version this window runs, which never changes.
    pub fn read_once(&mut self, ctx: &egui::Context) {
        if self.listed_at.is_none() {
            self.refresh(ctx);
        }
    }

    pub fn running_version(&self) -> Option<&str> {
        let running = self.engines()?.running.as_ref()?;
        Some(model::short_version(&running.version))
    }

    /// Reads the list unless something already runs.
    fn refresh(&mut self, ctx: &egui::Context) {
        if self.rx.is_none() && !self.restarting {
            self.listed_at = Some(Instant::now());
            self.listing = self.spawn(ctx, None);
        }
    }

    fn start(&mut self, ctx: &egui::Context, work: Work, request: EngineRequest) {
        if self.busy() {
            return;
        }
        self.failure = None;
        self.done = None;
        self.downloaded = None;
        self.listing = false;
        // A list being read is dropped: the job reads it again.
        if self.spawn(ctx, Some(request)) {
            self.work = Some((work, work.first_phase()));
        } else {
            self.failure = Some(Failure::from_line(
                "ENGINE_IO: cannot start the engines worker",
            ));
        }
    }

    fn review(&mut self, ctx: &egui::Context) {
        let Some(form) = self.form.as_mut() else {
            return;
        };
        form.preview = None;
        if form.published {
            return self.start(ctx, Work::Find, EngineRequest::PreviewPublished);
        }
        let key = form.key.trim();
        let request = EngineRequest::Preview {
            descriptor: form.descriptor.trim().into(),
            key: (!key.is_empty()).then(|| key.into()),
        };
        self.start(ctx, Work::Review, request);
    }

    fn finish(&mut self, answer: Value, list: Value) {
        let work = self.work.take().map(|(work, _)| work);
        self.listing = false;
        self.listed_at = Some(Instant::now());
        self.list = Some(if list["ok"] == true {
            Ok(Engines::parse(&list["result"]))
        } else {
            Err(Failure::parse(&list["error"], false))
        });
        let Some(work) = work else {
            return;
        };
        if answer["ok"] != true {
            let here = self
                .engines()
                .is_some_and(|engines| engines.running.is_some());
            self.failure = Some(Failure::parse(&answer["error"], here));
            if work == Work::Install
                && let Some(form) = self.form.as_mut()
            {
                // The engine manager forgets a package once it was tried.
                form.preview = None;
            }
        } else if matches!(work, Work::Review | Work::Find) {
            let preview = Preview::parse(&answer["result"]);
            if preview.is_none() {
                self.failure = Some(Failure::from_line("ENGINE_IO: unexpected answer"));
            }
            if let Some(form) = self.form.as_mut() {
                form.preview = preview;
            }
        } else {
            if work == Work::Install {
                self.form = None;
            }
            self.done = Some((work, answer["result"].clone()));
        }
        if std::mem::take(&mut self.keyboard) {
            self.focus = Some(match (&self.form, work) {
                (Some(form), _) if form.preview.is_some() => Focus::InstallNow,
                (Some(_), _) => Focus::Descriptor,
                _ => Focus::Main,
            });
        }
    }

    fn chooser_answer(&mut self, field: &str, outcome: Outcome) {
        let Some(form) = self.form.as_mut() else {
            return;
        };
        match outcome {
            Outcome::Picked(path) => {
                form.note = None;
                form.preview = None;
                match field {
                    "key" => form.key = path,
                    _ => form.descriptor = path,
                }
            }
            Outcome::Cancelled => {}
            Outcome::NotLocal(_) | Outcome::NotUtf8 | Outcome::Failed(_) => {
                form.note = Some(K::ChooserFailed)
            }
        }
    }

    fn browse(&mut self, ctx: &egui::Context, field: &str, locale: Locale) {
        let Some(form) = self.form.as_mut() else {
            return;
        };
        form.note = None;
        let (current, title) = match field {
            "key" => (&form.key, K::ChooserKey),
            _ => (&form.descriptor, K::ChooserDescriptor),
        };
        // The key usually sits next to the package.
        let current = if current.trim().is_empty() {
            &form.descriptor
        } else {
            current
        };
        let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
        let request = chooser_model::Request {
            title: tr_eng(locale, title).to_owned(),
            accept: tr_eng(locale, K::ChooserAccept).to_owned(),
            wanted: tr_eng(locale, K::ChooserFiles).to_owned(),
            all: tr_eng(locale, K::ChooserAll).to_owned(),
            start: chooser_model::folder_start(current, home, |p| p.is_dir()),
            parent_xid: self.parent_xid,
            pick: Pick::Json,
        };
        self.chooser.open(ctx, field, None, request);
    }

    fn open_form(&mut self, ctx: &egui::Context) {
        self.chooser.probe(ctx);
        self.form = Some(Form::default());
        self.confirm = None;
        self.failure = None;
        self.done = None;
        self.focus = Some(Focus::Descriptor);
    }

    /// Spec 059: the main way to install Chromium. Shows sizes and signature first.
    fn open_published(&mut self, ctx: &egui::Context) {
        self.open_form(ctx);
        if let Some(form) = self.form.as_mut() {
            form.published = true;
        }
        self.review(ctx);
    }

    /// Asks before removing: the focus goes to «Cancelar», which also scrolls it into view.
    fn ask(&mut self, confirm: Confirm) {
        self.confirm = Some(confirm);
        self.focus = Some(Focus::Cancel);
        self.failure = None;
        self.done = None;
    }

    fn close_form(&mut self) {
        self.chooser.close();
        self.form = None;
        self.failure = None;
        self.focus = Some(Focus::Main);
    }

    /// Gives `response` the focus if it is the control waiting for it.
    fn take_focus(&mut self, target: Focus, response: &Response) {
        if self.focus == Some(target) {
            self.focus = None;
            response.request_focus();
            response.scroll_to_me(None);
        }
    }
}

pub(crate) fn small(ui: &mut Ui, text: &str, color: egui::Color32) -> Response {
    let text = RichText::new(text)
        .size(12.0)
        .family(family(FAMILY_REGULAR));
    ui.add(egui::Label::new(text.color(color)).wrap())
}

pub(crate) fn strong(ui: &mut Ui, text: &str, size: f32, palette: &theme::Theme) {
    let text = RichText::new(text).size(size).family(family(FAMILY_BOLD));
    ui.add(egui::Label::new(text.color(fill(palette.text))).wrap());
}

/// A small outlined word next to a name («Recomendado», «Experimental»).
fn badge(ui: &mut Ui, text: &str, palette: &theme::Theme) {
    egui::Frame::new()
        .fill(fill(palette.surface_muted))
        .stroke(Stroke::new(1.0_f32, fill(palette.border)))
        .corner_radius(10)
        .inner_margin(Margin::symmetric(8, 2))
        .show(ui, |ui| {
            ui.label(
                RichText::new(text)
                    .size(11.0)
                    .family(family(FAMILY_SEMIBOLD))
                    .color(fill(palette.text)),
            );
        });
}

/// `label  value` lines; the value wraps and technical ids are monospaced.
pub(crate) fn facts(ui: &mut Ui, lines: &[(String, String)], palette: &theme::Theme) {
    for (label, value) in lines {
        ui.horizontal_top(|ui| {
            ui.allocate_ui(vec2(LABEL_WIDTH, 16.0), |ui| {
                ui.set_min_width(LABEL_WIDTH);
                small(ui, label, fill(palette.text_muted));
            });
            let technical = !value.contains(' ') && value.chars().any(|c| c.is_ascii_digit());
            let text = RichText::new(value).size(12.0);
            let text = if technical {
                text.family(FontFamily::Monospace)
            } else {
                text.family(family(FAMILY_REGULAR))
            };
            ui.add(egui::Label::new(text.color(fill(palette.text))).wrap());
        });
    }
}

/// A button that says why it is disabled (hover text and accessible name).
fn action(
    ui: &mut Ui,
    label: &str,
    availability: Availability,
    primary: bool,
    locale: Locale,
    palette: &theme::Theme,
) -> Option<Response> {
    let why = match availability {
        Availability::Hidden => return None,
        Availability::Enabled => None,
        Availability::Disabled(why) => Some(tr_eng(locale, why)),
    };
    let enabled = why.is_none();
    let response = tool_button(
        ui,
        None,
        label,
        primary && enabled,
        enabled,
        why.unwrap_or(label),
        palette,
        primary,
    );
    if let Some(why) = why {
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, false, format!("{label}. {why}"))
        });
    }
    Some(response)
}

impl Viewer {
    /// The reason to disable a control that needs a browser, in a window without one.
    pub(crate) fn engine_missing(&self, locale: Locale) -> Option<&'static str> {
        self.engines.missing().map(|why| tr_eng(locale, why))
    }

    /// The reason and the way to fix it, for a section that needs a browser.
    pub(crate) fn engine_missing_note(
        &mut self,
        ui: &mut Ui,
        locale: Locale,
        palette: &theme::Theme,
    ) -> bool {
        let Some(why) = self.engines.missing() else {
            return false;
        };
        warning_line(ui, tr_eng(locale, why), palette);
        ui.add_space(4.0);
        let label = tr_eng(locale, engines_label(why));
        let button = tool_button(ui, None, label, true, true, label, palette, true);
        self.claim_first_focus(&button);
        if button.clicked() {
            self.open_engines(ui.ctx(), why == K::NeedsEngine, button.has_focus());
        }
        true
    }

    /// Opens Settings on «Motores web», with the install form if that is what is missing.
    pub(crate) fn open_engines(&mut self, ctx: &egui::Context, install: bool, keyboard: bool) {
        self.view.prefs_section = Section::Engines;
        self.view.prefs_search.clear();
        if !self.view.prefs_open {
            self.view.prefs_request = Some(true);
            self.view.prefs_keyboard = keyboard;
        }
        if install && self.engines.form.is_none() && !self.engines.busy() {
            self.engines.open_published(ctx);
        }
    }

    /// Phases and answers of the worker (every frame).
    pub(crate) fn poll_engines(&mut self, ctx: &egui::Context) {
        if self.engines.listed_at.is_none() && !self.engines.browser {
            self.engines.refresh(ctx);
        }
        if let Some(answer) = self.engines.chooser.poll() {
            self.engines.chooser_answer(&answer.field, answer.outcome);
        }
        while let Some(rx) = &self.engines.rx {
            match rx.try_recv() {
                Ok(Msg::Phase(name)) => {
                    self.engines.downloaded = name
                        .strip_prefix("downloading ")
                        .and_then(|percent| percent.parse().ok());
                    if let Some((work, shown)) = self.engines.work.as_mut()
                        && let Some(key) = work.phase(&name)
                    {
                        *shown = key;
                    }
                }
                Ok(Msg::Done(answer, list)) => {
                    self.engines.rx = None;
                    self.engines.finish(answer, list);
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.engines.rx = None;
                    self.engines.listing = false;
                    if self.engines.work.take().is_some() {
                        self.engines.failure =
                            Some(Failure::from_line("ENGINE_IO: the engines worker stopped"));
                    }
                }
            }
        }
    }

    fn start_engines(&mut self, ctx: &egui::Context, work: Work, request: EngineRequest) {
        self.engines.keyboard = self.view.prefs_focus_in_panel;
        self.engines.confirm = None;
        self.engines.start(ctx, work, request);
    }

    fn install_reviewed(&mut self, ctx: &egui::Context) {
        let preview = self.engines.form.as_ref().and_then(|f| f.preview.as_ref());
        if let Some(preview) = preview.map(|preview| preview.id) {
            self.start_engines(ctx, Work::Install, EngineRequest::Install { preview });
        }
    }

    fn remove_engine(&mut self, ctx: &egui::Context, what: Confirm) {
        let build = match what {
            Confirm::Remove => None,
            Confirm::RemovePrevious => {
                let previous = self.engines.engines().and_then(Engines::previous);
                match previous {
                    Some(previous) => Some(previous.id.clone()),
                    None => return,
                }
            }
        };
        let work = match what {
            Confirm::Remove => Work::Remove,
            Confirm::RemovePrevious => Work::RemovePrevious,
        };
        let engine = CHROMIUM.to_owned();
        self.start_engines(ctx, work, EngineRequest::Remove { engine, build });
    }

    fn set_default_engine(&mut self, ctx: &egui::Context, mode: &str, chromium: bool) {
        let request = EngineRequest::Default {
            engine: chromium.then(|| CHROMIUM.to_owned()),
            mode: mode.to_owned(),
        };
        self.start_engines(ctx, Work::Default, request);
    }

    /// The person's order (N02): the window closes in order and its caller starts Nautaz
    /// again. Refused while the base it would start is not there.
    fn restart_nautaz(&mut self) {
        if self.engines.busy() || self.closing {
            return;
        }
        let Some(port) = port::port() else {
            return;
        };
        // Only looks at one file: no worker needed.
        let answer = port.run(&EngineRequest::CheckRestart, &mut |_| {});
        if answer["ok"] != true {
            self.engines.failure = Some(Failure::parse(&answer["error"], false));
            return;
        }
        self.engines.restarting = true;
        port::request_restart();
        self.closing = true;
    }

    /// Settings «Motores web».
    pub(crate) fn engines_section(&mut self, ui: &mut Ui, locale: Locale, palette: &theme::Theme) {
        let ctx = ui.ctx().clone();
        let stale = self
            .engines
            .listed_at
            .is_none_or(|at| at.elapsed() > REFRESH);
        if stale {
            self.engines.refresh(&ctx);
        }
        let muted = fill(palette.text_muted);
        small(ui, tr_eng(locale, K::Intro), muted);
        ui.add_space(8.0);
        // Spec 059: the folder already has the engine of the version installed just now.
        if self.updates.ready() {
            let text = tr_up(locale, UpKey::ReadyEngines);
            warning_line(ui, text, palette);
            return;
        }
        self.engines_messages(ui, locale, palette);
        match self.engines.list.clone() {
            None => {
                small(ui, tr_eng(locale, K::Loading), muted);
            }
            Some(Err(failure)) => {
                if self.engines.failure.is_none() {
                    failure_lines(ui, &failure, locale, palette);
                }
                // Choosing a default writes the damaged preferences again.
                if failure.code == "ENGINE_PREFERENCES_INVALID" {
                    self.engine_defaults(ui, None, Availability::Enabled, locale, palette);
                }
            }
            Some(Ok(engines)) => {
                self.chromium_block(ui, &engines, locale, palette);
                if engines.manage == Manage::Managed {
                    let set_default = engines.actions(self.engines.busy()).set_default;
                    if self.engines.form.is_none() && set_default != Availability::Hidden {
                        self.engine_defaults(ui, Some(&engines), set_default, locale, palette);
                    }
                }
                if self.engines.form.is_none() {
                    upcoming_engines(ui, locale, palette);
                    if let Some(dir) = &engines.dir {
                        ui.add_space(12.0);
                        small(ui, &tr_eng_n(locale, K::Folder, dir), muted);
                    }
                }
            }
        }
    }

    /// Restart offer, running phase, last result and last failure.
    fn engines_messages(&mut self, ui: &mut Ui, locale: Locale, palette: &theme::Theme) {
        if let Some(failure) = self.engines.start_failure() {
            strong(ui, tr_eng(locale, K::EmptyProblemTitle), 14.0, palette);
            failure_lines(ui, &failure, locale, palette);
            ui.add_space(8.0);
        }
        let restart = self.engines.engines().and_then(Engines::restart);
        if let Some(restart) = restart.filter(|_| self.engines.form.is_none()) {
            self.restart_block(ui, restart, locale, palette);
            ui.add_space(12.0);
        }
        let mut said = None;
        if let Some((_, phase)) = self.engines.work {
            let text = tr_eng(locale, phase);
            if let Some(percent) = self.engines.downloaded {
                strong(ui, text, 13.0, palette);
                ui.horizontal_wrapped(|ui| {
                    let width = (ui.available_width() - 60.0).clamp(80.0, 320.0);
                    ui.add(
                        egui::ProgressBar::new(f32::from(percent) / 100.0)
                            .desired_width(width)
                            .desired_height(8.0)
                            .corner_radius(4.0)
                            .fill(fill(palette.action)),
                    );
                    small(ui, &format!("{percent} %"), fill(palette.text));
                });
                let label = tr_eng(locale, K::CancelDownload);
                if tool_button(ui, None, label, false, true, label, palette, false).clicked() {
                    cancel_download();
                }
            } else {
                ui.horizontal(|ui| {
                    ui.add(egui::Spinner::new().size(16.0).color(fill(palette.action)));
                    strong(ui, text, 13.0, palette);
                });
            }
            small(ui, tr_eng(locale, K::WorkHint), fill(palette.text_muted));
            said = Some(text.to_owned());
        } else if let Some(failure) = &self.engines.failure {
            failure_lines(ui, failure, locale, palette);
            said = Some(tr_eng(locale, failure.key()).to_owned());
        } else if let Some(text) = self
            .engines
            .done
            .as_ref()
            .and_then(|(work, result)| work.done(locale, result))
        {
            ui.horizontal_top(|ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(16.0, 16.0), egui::Sense::hover());
                let ink = fill(palette.action);
                crate::shell::paint_icon(ui.painter(), rect.center(), Icon::Check, ink);
                small(ui, &text, fill(palette.text));
            });
            said = Some(text);
        }
        if said.is_some() {
            ui.add_space(8.0);
        }
        // Spec 056 (M18): each new phase, result or failure reaches assistive technology.
        if said != self.engines.announced {
            if let Some(text) = &said {
                let info = egui::WidgetInfo::labeled(egui::WidgetType::Label, true, text);
                ui.ctx().output_mut(|output| {
                    output
                        .events
                        .push(egui::output::OutputEvent::ValueChanged(info))
                });
            }
            self.engines.announced = said;
        }
    }

    fn restart_block(
        &mut self,
        ui: &mut Ui,
        restart: Restart,
        locale: Locale,
        palette: &theme::Theme,
    ) {
        egui::Frame::new()
            .fill(fill(palette.surface_muted))
            .stroke(Stroke::new(1.0_f32, fill(palette.border)))
            .corner_radius(theme::RADIUS_CONTROL)
            .inner_margin(Margin::same(12))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let title = match restart {
                    Restart::First => K::RestartTitle,
                    Restart::Switch => K::RestartSwitchTitle,
                };
                strong(ui, tr_eng(locale, title), 14.0, palette);
                ui.add_space(2.0);
                small(ui, tr_eng(locale, K::RestartBody), fill(palette.text));
                for line in self.restart_warnings(locale) {
                    warning_line(ui, &line, palette);
                }
                ui.add_space(6.0);
                self.restart_button(ui, locale, palette);
            });
    }

    /// What a restart does not keep, only when it applies.
    fn restart_warnings(&self, locale: Locale) -> Vec<String> {
        let mut lines = Vec::new();
        let spaces = self.engine_view.surfaces.len();
        if spaces > 0 {
            lines.push(tr_eng_n(locale, K::RestartSpaces, spaces));
        }
        if let Some(all) = &self.engine_view.connections {
            let all = all.lock().unwrap();
            let stopped = all
                .connections()
                .iter()
                .any(|connection| connection.state != ConnectionState::Active);
            let line = match all.stops_saved() {
                true => K::RestartPaused,
                false => K::RestartPausedUnsaved,
            };
            if stopped {
                lines.push(tr_eng(locale, line).to_owned());
            }
        }
        lines
    }

    pub(crate) fn restart_button(&mut self, ui: &mut Ui, locale: Locale, palette: &theme::Theme) {
        let (label, availability) = match (self.engines.restarting, self.engines.work.is_some()) {
            (true, _) => (K::Restarting, Availability::Disabled(K::Restarting)),
            (_, true) => (K::Restart, Availability::Disabled(K::WhyBusy)),
            _ => (K::Restart, Availability::Enabled),
        };
        let label = tr_eng(locale, label);
        if let Some(button) = action(ui, label, availability, true, locale, palette) {
            if self.view.prefs_open && availability.enabled() {
                self.claim_first_focus(&button);
                self.engines.take_focus(Focus::Main, &button);
            }
            if button.clicked() {
                self.restart_nautaz();
            }
        }
    }

    /// Chromium: what is installed and what can be done with it.
    fn chromium_block(
        &mut self,
        ui: &mut Ui,
        engines: &Engines,
        locale: Locale,
        palette: &theme::Theme,
    ) {
        if self.engines.form.is_some() {
            self.install_form(ui, locale, palette);
            return;
        }
        let muted = fill(palette.text_muted);
        ui.horizontal_wrapped(|ui| {
            strong(ui, "Chromium", 16.0, palette);
            badge(ui, tr_eng(locale, K::Recommended), palette);
        });
        small(ui, tr_eng(locale, K::RecommendedWhy), muted);
        ui.add_space(6.0);
        if engines.manage != Manage::Managed {
            let status = match engines.manage {
                Manage::Included => K::StatusIncluded,
                _ => K::PlatformUnsupported,
            };
            if let Some(running) = &engines.running {
                let version = model::short_version(&running.version).to_owned();
                facts(ui, &[(tr_eng(locale, K::Version).into(), version)], palette);
            }
            small(ui, tr_eng(locale, status), fill(palette.text));
            return;
        }
        match engines.active() {
            None => {
                small(
                    ui,
                    tr_eng(locale, K::StatusNotInstalled),
                    fill(palette.text),
                );
            }
            Some(active) => {
                let status = tr_eng(locale, model::state_key(&active.state));
                if active.state == "ready" {
                    small(
                        ui,
                        &status_text(engines, active, status, locale),
                        fill(palette.text),
                    );
                } else {
                    warning_line(ui, status, palette);
                    // The section already starts with it when it kept the engine from starting.
                    if let Some(reason) = &active.reason
                        && self.engines.start_failure().is_none()
                    {
                        small(ui, reason, muted);
                    }
                }
                ui.add_space(4.0);
                let line = |key, value: String| (tr_eng(locale, key).to_owned(), value);
                let lines = [
                    line(K::Version, model::short_version(&active.version).into()),
                    line(K::Build, active.id.clone()),
                    line(K::Size, format_bytes(locale, active.size_bytes)),
                    line(K::Modes, model::modes_text(locale, &active.modes)),
                ];
                facts(ui, &lines, palette);
                if let Some(previous) = engines.previous() {
                    small(ui, &tr_eng_n(locale, K::Previous, &previous.id), muted);
                }
            }
        }
        ui.add_space(8.0);
        self.chromium_actions(ui, engines, locale, palette);
        self.remove_confirmation(ui, engines, locale, palette);
    }

    fn chromium_actions(
        &mut self,
        ui: &mut Ui,
        engines: &Engines,
        locale: Locale,
        palette: &theme::Theme,
    ) {
        let ctx = ui.ctx().clone();
        let actions = engines.actions(self.engines.busy());
        let installed = engines.active().is_some();
        ui.horizontal_wrapped(|ui| {
            let label = tr_eng(
                locale,
                if installed {
                    K::InstallOther
                } else {
                    K::Install
                },
            );
            if let Some(button) = action(ui, label, actions.install, !installed, locale, palette) {
                if actions.install.enabled() {
                    self.claim_first_focus(&button);
                    self.engines.take_focus(Focus::Main, &button);
                }
                if button.clicked() {
                    if installed {
                        self.engines.open_form(&ctx);
                    } else {
                        self.engines.keyboard = self.view.prefs_focus_in_panel;
                        self.engines.open_published(&ctx);
                    }
                }
            }
            let label = tr_eng(locale, K::InstallFile);
            if !installed
                && action(ui, label, actions.install, false, locale, palette)
                    .is_some_and(|button| button.clicked())
            {
                self.engines.open_form(&ctx);
            }
            let engine = || CHROMIUM.to_owned();
            let label = tr_eng(locale, K::Verify);
            if action(ui, label, actions.verify, false, locale, palette)
                .is_some_and(|button| button.clicked())
            {
                let request = EngineRequest::Verify { engine: engine() };
                self.start_engines(&ctx, Work::Verify, request);
            }
            let label = tr_eng(locale, K::Rollback);
            if action(ui, label, actions.rollback, false, locale, palette)
                .is_some_and(|button| button.clicked())
            {
                let request = EngineRequest::Rollback { engine: engine() };
                self.start_engines(&ctx, Work::Rollback, request);
            }
            for (key, availability, confirm) in [
                (
                    K::RemovePrevious,
                    actions.remove_previous,
                    Confirm::RemovePrevious,
                ),
                (K::Remove, actions.remove, Confirm::Remove),
            ] {
                let label = tr_eng(locale, key);
                if action(ui, label, availability, false, locale, palette)
                    .is_some_and(|button| button.clicked())
                {
                    self.engines.ask(confirm);
                }
            }
        });
        // A disabled button only explains itself on hover: say it when it matters most.
        if let Availability::Disabled(why @ (K::WhyUsedHere | K::WhyUsedElsewhere)) = actions.remove
        {
            small(ui, tr_eng(locale, why), fill(palette.text_muted));
        }
    }

    fn remove_confirmation(
        &mut self,
        ui: &mut Ui,
        engines: &Engines,
        locale: Locale,
        palette: &theme::Theme,
    ) {
        let Some(confirm) = self.engines.confirm else {
            return;
        };
        let (question, label) = match (confirm, engines.previous()) {
            (Confirm::Remove, _) => (tr_eng(locale, K::RemoveConfirm).to_owned(), K::RemoveNow),
            (Confirm::RemovePrevious, Some(previous)) => (
                tr_eng_n(locale, K::RemovePreviousConfirm, &previous.id),
                K::RemovePreviousNow,
            ),
            (Confirm::RemovePrevious, None) => {
                self.engines.confirm = None;
                return;
            }
        };
        ui.add_space(8.0);
        warning_line(ui, &question, palette);
        ui.horizontal_wrapped(|ui| {
            let label = tr_eng(locale, label);
            if tool_button(ui, None, label, true, true, label, palette, true).clicked() {
                self.remove_engine(ui.ctx(), confirm);
            }
            let label = tr_eng(locale, K::Cancel);
            let cancel = tool_button(ui, None, label, false, true, label, palette, false);
            self.engines.take_focus(Focus::Cancel, &cancel);
            if cancel.clicked() {
                self.engines.confirm = None;
                self.engines.focus = Some(Focus::Main);
            }
        });
    }

    fn install_form(&mut self, ui: &mut Ui, locale: Locale, palette: &theme::Theme) {
        let ctx = ui.ctx().clone();
        let idle = !self.engines.busy();
        let muted = fill(palette.text_muted);
        let published = self.engines.form.as_ref().is_some_and(|f| f.published);
        let (title, hint) = if published {
            (K::PublishedTitle, K::PublishedHint)
        } else {
            (K::FormTitle, K::FormHint)
        };
        strong(ui, tr_eng(locale, title), 15.0, palette);
        small(ui, tr_eng(locale, hint), muted);
        let mut browse = None;
        let chooser = self.engines.chooser.backend();
        let can_browse =
            idle && matches!(chooser, Some(Some(_))) && self.engines.chooser.open_field().is_none();
        let fields = [
            ("descriptor", K::Descriptor, None),
            ("key", K::PublicKey, Some(K::KeyHint)),
        ];
        for (name, label, hint) in fields.into_iter().filter(|_| !published) {
            ui.add_space(8.0);
            let label = tr_eng(locale, label);
            ui.label(
                RichText::new(label)
                    .size(13.0)
                    .family(family(FAMILY_SEMIBOLD))
                    .color(fill(palette.text)),
            );
            ui.horizontal(|ui| {
                let Some(form) = self.engines.form.as_mut() else {
                    return;
                };
                let text = match name {
                    "key" => &mut form.key,
                    _ => &mut form.descriptor,
                };
                let width = (ui.available_width() - 100.0).clamp(120.0, 440.0);
                let field = ui.add_enabled(
                    idle,
                    egui::TextEdit::singleline(text)
                        .id_salt(("engines", name))
                        .font(egui::TextStyle::Monospace)
                        .desired_width(width)
                        .margin(Margin::symmetric(8, 5)),
                );
                let shown = text.clone();
                field.widget_info(|| {
                    egui::WidgetInfo::text_edit(idle, String::new(), shown.clone(), label)
                });
                if field.changed() {
                    form.preview = None;
                }
                if name == "descriptor" {
                    self.claim_first_focus(&field);
                    self.engines.take_focus(Focus::Descriptor, &field);
                }
                let label = tr_eng(locale, K::Browse);
                if tool_button(ui, None, label, false, can_browse, label, palette, false).clicked()
                {
                    browse = Some(name);
                }
            });
            if let Some(hint) = hint {
                small(ui, tr_eng(locale, hint), muted);
            }
        }
        if let Some(name) = browse {
            self.engines.browse(&ctx, name, locale);
        }
        let Some(form) = &self.engines.form else {
            return;
        };
        let note = form
            .note
            .or((!published && matches!(chooser, Some(None))).then_some(K::NoChooser));
        if let Some(note) = note {
            small(ui, tr_eng(locale, note), muted);
        }
        let filled = published || !form.descriptor.trim().is_empty();
        let preview = form.preview.clone();
        ui.add_space(10.0);
        if let Some(preview) = &preview {
            preview_card(ui, preview, locale, palette);
            ui.add_space(8.0);
        }
        let availability = |blocked: Option<K>| match (idle, blocked) {
            (false, _) => Availability::Disabled(K::WhyBusy),
            (true, Some(why)) => Availability::Disabled(why),
            (true, None) => Availability::Enabled,
        };
        ui.horizontal_wrapped(|ui| {
            match &preview {
                Some(preview) => {
                    let ready = availability((!preview.fits()).then_some(K::NoSpace));
                    let label = if published {
                        K::DownloadNow
                    } else {
                        K::InstallNow
                    };
                    let label = tr_eng(locale, label);
                    if let Some(button) = action(ui, label, ready, true, locale, palette) {
                        self.engines.take_focus(Focus::InstallNow, &button);
                        if button.clicked() {
                            self.install_reviewed(&ctx);
                        }
                    }
                }
                None => {
                    let ready = availability((!filled).then_some(K::WhyFields));
                    let label = tr_eng(locale, if published { K::Install } else { K::Review });
                    if action(ui, label, ready, true, locale, palette)
                        .is_some_and(|button| button.clicked())
                    {
                        self.engines.keyboard = self.view.prefs_focus_in_panel;
                        self.engines.review(&ctx);
                    }
                }
            }
            let label = tr_eng(locale, K::Cancel);
            let cancel = availability(None);
            if action(ui, label, cancel, false, locale, palette)
                .is_some_and(|button| button.clicked())
            {
                self.engines.close_form();
            }
        });
    }

    /// Default engine for tests and server, and for the window. `engines: None`: the
    /// preferences cannot be read, so nothing is marked as chosen.
    fn engine_defaults(
        &mut self,
        ui: &mut Ui,
        engines: Option<&Engines>,
        availability: Availability,
        locale: Locale,
        palette: &theme::Theme,
    ) {
        let ctx = ui.ctx().clone();
        subheading(ui, tr_eng(locale, K::Defaults), palette);
        small(
            ui,
            tr_eng(locale, K::AutomaticHint),
            fill(palette.text_muted),
        );
        let enabled = availability.enabled() && !self.engines.busy();
        let mut choice = None;
        for (mode, title, hint) in [
            ("headless", K::DefaultHeadless, K::DefaultHeadlessHint),
            ("desktop", K::DefaultDesktop, K::DefaultDesktopHint),
        ] {
            let saved = engines.map(|engines| match mode {
                "headless" => engines.default_headless.is_some(),
                _ => engines.default_desktop.is_some(),
            });
            let title = tr_eng(locale, title);
            let segments = [
                (Some(false), tr_eng(locale, K::Automatic)),
                (Some(true), "Chromium"),
            ]
            .map(|(value, label)| Segment {
                value,
                icon: None,
                label: label.to_owned(),
                tooltip: match availability {
                    Availability::Disabled(why) => tr_eng(locale, why).to_owned(),
                    _ => format!("{title}: {label}"),
                },
            });
            setting_row(
                ui,
                title,
                Some(tr_eng(locale, hint)),
                vec2(2.0 * 96.0 + 4.0, 36.0),
                palette,
                |ui| {
                    let id = egui::Id::new(("nautaz-engine-default", mode));
                    let picked = segmented(
                        ui, id, &segments, saved, enabled, palette, false, 96.0, true,
                    );
                    if let Some(chromium) = picked.flatten() {
                        choice = Some((mode, chromium));
                    }
                },
            );
        }
        if let Some((mode, chromium)) = choice {
            self.set_default_engine(&ctx, mode, chromium);
        }
    }

    /// What «Inicio» says in a window without an engine (N01). `false`: it has one.
    pub(crate) fn no_engine_state(
        &mut self,
        ui: &mut Ui,
        locale: Locale,
        palette: &theme::Theme,
    ) -> bool {
        let Some(why) = self.engines.missing() else {
            return false;
        };
        let text = |ui: &mut Ui, text: &str, size: f32, font, color| {
            let text = RichText::new(text).size(size).family(family(font));
            ui.add(egui::Label::new(text.color(color)).wrap());
        };
        let muted = fill(palette.text_muted);
        let (title, body) = match why {
            K::NeedsRestart => (K::EmptyRestartTitle, tr_eng(locale, K::RestartBody)),
            K::NeedsRepair => {
                let failure = self.engines.start_failure();
                let body = failure.map_or(K::StatusIncomplete, |failure| failure.key());
                (K::EmptyProblemTitle, tr_eng(locale, body))
            }
            _ => (K::EmptyTitle, tr_eng(locale, K::EmptyBody)),
        };
        text(
            ui,
            tr_eng(locale, title),
            20.0,
            FAMILY_BOLD,
            fill(palette.text),
        );
        ui.add_space(8.0);
        ui.scope(|ui| {
            ui.set_max_width(520.0);
            text(ui, body, 14.0, FAMILY_REGULAR, muted);
            if why == K::NeedsRestart {
                for line in self.restart_warnings(locale) {
                    text(ui, &line, 12.0, FAMILY_REGULAR, fill(palette.warning));
                }
            }
        });
        if let Some((_, phase)) = self.engines.work {
            ui.add_space(8.0);
            text(
                ui,
                tr_eng(locale, phase),
                13.0,
                FAMILY_SEMIBOLD,
                fill(palette.text),
            );
        } else if let Some(failure) = &self.engines.failure {
            ui.add_space(8.0);
            let words = tr_eng(locale, failure.key());
            text(ui, words, 13.0, FAMILY_SEMIBOLD, fill(palette.danger));
        }
        true
    }

    /// `ui.engines` and `ui.view`: what the section shows.
    pub(crate) fn engines_report(&self, locale: Locale) -> Value {
        let ui = &self.engines;
        let build = |build: &Build, engines: &Engines| {
            json!({
                "buildId": build.id,
                "version": model::short_version(&build.version),
                "state": build.state,
                "sizeBytes": build.size_bytes,
                "inUse": build.in_use,
                "thisWindow": engines.runs(build),
            })
        };
        let engines = ui.engines();
        json!({
            "browser": ui.browser,
            "missing": self.engine_missing(locale),
            "loaded": ui.list.is_some() && !ui.listing,
            "manage": engines.map(|engines| engines.manage.id()),
            "active": engines.and_then(|e| e.active().map(|b| build(b, e))),
            "previous": engines.and_then(|e| e.previous().map(|b| build(b, e))),
            "running": engines.and_then(|e| e.running.as_ref()).map(|running| json!({
                "buildId": running.build,
                "version": model::short_version(&running.version),
            })),
            "defaults": engines.map(|engines| json!({
                "headless": engines.default_headless,
                "desktop": engines.default_desktop,
            })),
            "actions": engines.map(|engines| engines.actions(ui.busy()).to_json()),
            "work": ui.work.map(|(work, phase)| json!({
                "id": work.id(),
                "phase": format!("{phase:?}"),
                "text": tr_eng(locale, phase),
                "percent": ui.downloaded,
            })),
            "notice": ui.done.as_ref().and_then(|(work, result)| work.done(locale, result)),
            "failure": ui.failure.clone()
                .or(ui.list.as_ref().and_then(|list| list.as_ref().err()).cloned())
                .or(ui.start_failure())
                .map(|failure| json!({
                    "code": failure.code,
                    "text": tr_eng(locale, failure.key()),
                    "detail": failure.detail(),
                })),
            "restart": engines.and_then(Engines::restart).map(|restart| match restart {
                Restart::First => "first",
                Restart::Switch => "switch",
            }),
            "restarting": ui.restarting,
            "confirm": ui.confirm.map(|confirm| match confirm {
                Confirm::Remove => "remove",
                Confirm::RemovePrevious => "removePrevious",
            }),
            "form": ui.form.as_ref().map(|form| json!({
                "published": form.published,
                "descriptor": form.descriptor,
                "key": form.key,
                "preview": form.preview.as_ref().map(|preview| json!({
                    "buildId": preview.build,
                    "neededBytes": preview.needed,
                    "downloadBytes": preview.download,
                    "freeBytes": preview.free,
                    "fits": preview.fits(),
                    "lines": preview.lines(locale),
                })),
            })),
            "chooser": ui.chooser.backend().flatten().map(|backend| backend.as_str()),
        })
    }

    /// Desktop-only stdin hook (tests and demos; not protocol).
    /// `{"method":"ui.engines","params":{...}}` with at most one of:
    /// - `open: true` opens Settings on «Motores web»; `refresh: true` reads the list;
    /// - `published: true` is «Instalar Chromium»; `cancelDownload: true` stops its download;
    /// - `form: true|false` opens or closes the install form; `set: {descriptor?, key?}`
    ///   types in it; `picked: {field, result}` is an answer of the file chooser;
    ///   `review: true` and `install: true` are its buttons;
    /// - `verify`, `rollback`, `remove`, `removePrevious`: `true`, the buttons of the
    ///   engine; `confirm: true` and `cancel: true` answer the confirmation;
    /// - `default: {mode, chromium}`; `restart: true`.
    ///
    /// A button that is disabled answers with its reason. Without params it reports: poll
    /// until `work` is `null`.
    pub(crate) fn ui_engines_command(
        &mut self,
        ctx: &egui::Context,
        line: &[u8],
        start: Instant,
    ) -> Option<Reply> {
        let value: Value = serde_json::from_slice(line).ok()?;
        if value.get("method")?.as_str()? != "ui.engines" {
            return None;
        }
        let id = value["id"].as_str().unwrap_or("invalid").to_owned();
        let params = value.get("params").cloned().unwrap_or_default();
        let locale = self.prefs.locale();
        let result = self
            .engines_hook(ctx, &params, locale)
            .map(|()| self.engines_report(locale));
        Some(respond(id, start, result))
    }

    fn engines_hook(
        &mut self,
        ctx: &egui::Context,
        params: &Value,
        locale: Locale,
    ) -> Result<(), String> {
        let asked = |name: &str| params[name] == true;
        let actions = self
            .engines
            .engines()
            .map(|engines| engines.actions(self.engines.busy()));
        let allow = |pick: fn(model::Actions) -> Availability| match actions.map(pick) {
            Some(Availability::Enabled) => Ok(()),
            Some(Availability::Disabled(why)) => Err(tr_eng(locale, why).to_owned()),
            Some(Availability::Hidden) | None => Err("that action is not offered".to_owned()),
        };
        let engine = CHROMIUM.to_owned();
        if asked("open") {
            self.open_engines(ctx, false, false);
        } else if asked("refresh") {
            self.engines.refresh(ctx);
        } else if asked("published") {
            allow(|a| a.install)?;
            self.engines.open_published(ctx);
        } else if asked("cancelDownload") {
            cancel_download();
        } else if asked("form") {
            allow(|a| a.install)?;
            self.engines.open_form(ctx);
        } else if params["form"] == false {
            self.engines.close_form();
        } else if let Some(set) = params.get("set") {
            let form = self.engines.form.as_mut().ok_or("the form is not open")?;
            form.preview = None;
            if let Some(path) = set["descriptor"].as_str() {
                form.descriptor = path.into();
            }
            if let Some(path) = set["key"].as_str() {
                form.key = path.into();
            }
        } else if let Some(picked) = params.get("picked") {
            let field = picked["field"].as_str().unwrap_or("descriptor");
            let result = picked["result"].as_str().unwrap_or("cancel");
            self.engines
                .chooser_answer(field, chooser_model::simulated_outcome(result));
        } else if asked("review") {
            let form = self.engines.form.as_ref().ok_or("the form is not open")?;
            if !form.published && form.descriptor.trim().is_empty() {
                return Err(tr_eng(locale, K::WhyFields).into());
            }
            self.engines.review(ctx);
        } else if asked("install") {
            let form = self.engines.form.as_ref();
            let preview = form.and_then(|form| form.preview.as_ref());
            if !preview.ok_or("review the package first")?.fits() {
                return Err(tr_eng(locale, K::NoSpace).into());
            }
            self.install_reviewed(ctx);
        } else if asked("verify") {
            allow(|a| a.verify)?;
            self.start_engines(ctx, Work::Verify, EngineRequest::Verify { engine });
        } else if asked("rollback") {
            allow(|a| a.rollback)?;
            self.start_engines(ctx, Work::Rollback, EngineRequest::Rollback { engine });
        } else if asked("remove") {
            allow(|a| a.remove)?;
            self.engines.ask(Confirm::Remove);
        } else if asked("removePrevious") {
            allow(|a| a.remove_previous)?;
            self.engines.ask(Confirm::RemovePrevious);
        } else if asked("confirm") {
            let confirm = self.engines.confirm.ok_or("nothing to confirm")?;
            self.remove_engine(ctx, confirm);
        } else if asked("cancel") {
            self.engines.confirm = None;
        } else if let Some(default) = params.get("default") {
            // Also the way to repair preferences that cannot be read.
            if self.engines.engines().is_some() {
                allow(|a| a.set_default)?;
            }
            let mode = default["mode"].as_str().unwrap_or("headless").to_owned();
            self.set_default_engine(ctx, &mode, default["chromium"] == true);
        } else if asked("restart") {
            let offered = self.engines.engines().and_then(Engines::restart);
            offered.ok_or("no restart is needed")?;
            self.restart_nautaz();
        }
        Ok(())
    }
}

/// Button that leads to «Motores web» from a place that needs an engine.
pub(crate) fn engines_label(why: K) -> K {
    match why {
        K::NeedsEngine => K::InstallEngine,
        _ => K::ManageEngines,
    }
}

fn status_text(engines: &Engines, active: &Build, status: &str, locale: Locale) -> String {
    let used = if engines.runs(active) {
        K::UsedHere
    } else if active.in_use {
        K::UsedElsewhere
    } else {
        return status.to_owned();
    };
    format!("{status} · {}", tr_eng(locale, used))
}

fn failure_lines(ui: &mut Ui, failure: &Failure, locale: Locale, palette: &theme::Theme) {
    warning_line(ui, tr_eng(locale, failure.key()), palette);
    ui.add(
        egui::Label::new(
            RichText::new(failure.detail())
                .size(11.0)
                .family(FontFamily::Monospace)
                .color(fill(palette.text_muted)),
        )
        .wrap(),
    );
}

fn cancel_download() {
    if let Some(port) = port::port() {
        port.run(&EngineRequest::CancelDownload, &mut |_| {});
    }
}

fn preview_card(ui: &mut Ui, preview: &Preview, locale: Locale, palette: &theme::Theme) {
    egui::Frame::new()
        .fill(fill(palette.surface_muted))
        .stroke(Stroke::new(1.0_f32, fill(palette.border)))
        .corner_radius(theme::RADIUS_CONTROL)
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            strong(ui, tr_eng(locale, K::PreviewTitle), 14.0, palette);
            ui.add_space(4.0);
            facts(ui, &preview.lines(locale), palette);
            let note = match &preview.active {
                Some(active) if Some(active) == preview.build.as_ref() => Some(K::Same),
                Some(_) => Some(K::Replaces),
                None => None,
            };
            if let Some(note) = note {
                ui.add_space(4.0);
                small(ui, tr_eng(locale, note), fill(palette.text));
            }
            if !preview.fits() {
                warning_line(ui, tr_eng(locale, K::NoSpace), palette);
            }
        });
}

/// Engines Nautaz cannot use yet: names only, nothing to press.
fn upcoming_engines(ui: &mut Ui, locale: Locale, palette: &theme::Theme) {
    subheading(ui, tr_eng(locale, K::OtherEngines), palette);
    for (index, (id, name)) in model::UPCOMING.into_iter().enumerate() {
        if index > 0 {
            row_divider(ui, palette);
        }
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            strong(ui, name, 14.0, palette);
            if id == "servo" {
                badge(ui, tr_eng(locale, K::Experimental), palette);
            }
        });
        small(
            ui,
            tr_eng(locale, K::NotAvailable),
            fill(palette.text_muted),
        );
        if id == "webkit" {
            small(ui, tr_eng(locale, K::WebkitNote), fill(palette.text_muted));
        }
        ui.add_space(8.0);
    }
}
