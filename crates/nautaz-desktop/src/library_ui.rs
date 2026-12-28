//! Spec 057 (N07–N13): the pages of the window that are not spaces. This file has what they
//! share (which page shows, the jobs, the run, the widgets) and «Inicio»; the other two are
//! in [`crate::projects_ui`] and [`crate::reports_ui`].
//!
//! They are pages of the workspace, not sections of Settings or a modal: they are places to
//! work in, they need the room, and a run goes on while its spaces are watched. Selecting a
//! space or pressing Esc leaves them.
//!
//! Everything goes through [`crate::library_port`]: one worker thread per job and one for
//! the run, their answers come back over channels polled each frame. Only the controls drawn
//! here (and the test hooks on the process's own stdin) start one (D3).

use crate::engines_i18n::EngKey;
use crate::engines_ui::small;
use crate::file_chooser::Chooser;
use crate::i18n::{ConnectKey, Locale, tr_connect};
use crate::library_i18n::{LibKey as K, count, tr_lib, tr_lib_n};
use crate::library_model::{Detail, Failure, Filters, Project, Projects, Report, Reports, Run};
use crate::library_model::{Tone, WindowFacts};
use crate::library_port::{self as port, LibraryRequest, RunControl, Stop};
use crate::settings_nav::Section;
use crate::shell::{Icon, elided, focus_ring, paint_icon, tool_button};
use crate::{FAMILY_BOLD, FAMILY_REGULAR, FAMILY_SEMIBOLD, Viewer, family, fill};
use eframe::egui::{
    self, Color32, FontId, Margin, Rect, Response, RichText, Sense, Stroke, Ui, pos2, vec2,
};
use nautaz_protocol::{ConnectionState, Via};
use nautaz_theme as theme;
use serde_json::{Value, json};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

/// Profiles are edited outside: the page that shows them reads them again this often.
const PROJECTS_REFRESH: Duration = Duration::from_secs(10);
const REPORTS_REFRESH: Duration = Duration::from_secs(30);
/// Below this width a page shows its list or its detail, not both.
const TWO_PANES: f32 = 760.0;
const LIST_WIDTH: f32 = 320.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Page {
    /// The mosaic, or «Inicio» while no space is open.
    #[default]
    Spaces,
    Home,
    Projects,
    Reports,
}

impl Page {
    pub fn id(self) -> &'static str {
        match self {
            Page::Spaces => "spaces",
            Page::Home => "home",
            Page::Projects => "projects",
            Page::Reports => "reports",
        }
    }

    pub fn parse(id: &str) -> Option<Self> {
        [Page::Spaces, Page::Home, Page::Projects, Page::Reports]
            .into_iter()
            .find(|page| page.id() == id)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Work {
    Projects,
    Reports(Filters),
    /// The newest report, for «Inicio».
    Latest,
    Show(String),
    Add,
    Create,
    Remove,
    OpenFolder,
    OpenReport,
}

impl Work {
    /// The person ordered it: one at a time.
    fn ordered(&self) -> bool {
        matches!(
            self,
            Work::Add | Work::Create | Work::Remove | Work::OpenFolder | Work::OpenReport
        )
    }
}

pub(crate) struct Form {
    pub create: bool,
    pub folder: String,
    pub base_url: String,
    pub note: Option<K>,
}

/// Control that takes the keyboard focus when the one that had it goes away.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Focus {
    Folder,
    Cancel,
    Main,
}

type ReadReport = Result<(Report, Detail), Failure>;

pub(crate) struct LibraryUi {
    pub page: Page,
    pub projects: Option<Result<Projects, Failure>>,
    projects_at: Option<Instant>,
    /// Selected project.
    pub project: Option<String>,
    pub reports: Option<Result<Reports, Failure>>,
    reports_at: Option<Instant>,
    pub filters: Filters,
    /// Selected report, and what is inside once read.
    pub report: Option<String>,
    pub detail: Option<(String, ReadReport)>,
    /// Language `detail` was put into words in.
    locale: Option<Locale>,
    latest: Option<Report>,
    latest_at: Option<Instant>,
    jobs: Vec<(Work, mpsc::Receiver<Value>)>,
    pub form: Option<Form>,
    /// Project whose removal waits for an answer.
    pub confirm: Option<String>,
    pub notice: Option<K>,
    pub failure: Option<Failure>,
    pub run: Option<Run>,
    events: Option<mpsc::Receiver<Value>>,
    control: Option<Arc<RunControl>>,
    pub chooser: Chooser,
    pub parent_xid: Option<u32>,
    focus: Option<Focus>,
    announced: Option<String>,
}

impl LibraryUi {
    pub fn new(parent_xid: Option<u32>) -> Self {
        Self {
            page: Page::Spaces,
            projects: None,
            projects_at: None,
            project: None,
            reports: None,
            reports_at: None,
            filters: Filters::default(),
            report: None,
            detail: None,
            locale: None,
            latest: None,
            latest_at: None,
            jobs: Vec::new(),
            form: None,
            confirm: None,
            notice: None,
            failure: None,
            run: None,
            events: None,
            control: None,
            chooser: Chooser::default(),
            parent_xid,
            focus: None,
            announced: None,
        }
    }

    pub fn busy(&self) -> bool {
        self.jobs.iter().any(|(work, _)| work.ordered())
    }

    /// The lists on screen are not about to be read again (for the test hooks).
    pub fn up_to_date(&self) -> bool {
        self.projects_at.is_some()
            && (self.page != Page::Reports || self.reports_at.is_some())
            && self.jobs.is_empty()
    }

    pub fn running(&self) -> bool {
        self.run.as_ref().is_some_and(Run::active)
    }

    pub fn project_list(&self) -> &[Project] {
        match &self.projects {
            Some(Ok(projects)) => &projects.list,
            _ => &[],
        }
    }

    pub fn selected_project(&self) -> Option<&Project> {
        let id = self.project.as_deref()?;
        self.project_list().iter().find(|project| project.id == id)
    }

    /// The row of the selected report; the filters may have left it out of the list.
    pub fn selected_report(&self) -> Option<&Report> {
        let id = self.report.as_deref()?;
        let listed = match &self.reports {
            Some(Ok(reports)) => reports.list.iter().find(|report| report.id == id),
            _ => None,
        };
        let read = self.detail.as_ref().and_then(|(shown, detail)| {
            let (report, _) = detail.as_ref().ok()?;
            (shown == id).then_some(report)
        });
        listed.or(read)
    }

    pub fn clear_messages(&mut self) {
        self.notice = None;
        self.failure = None;
    }

    pub fn spawn(&mut self, ctx: &egui::Context, work: Work, request: LibraryRequest) {
        let Some(port) = port::port() else {
            return;
        };
        if work.ordered() {
            if self.busy() {
                return;
            }
            self.clear_messages();
        } else {
            // A newer read makes the older one useless.
            let same = std::mem::discriminant(&work);
            self.jobs
                .retain(|(other, _)| std::mem::discriminant(other) != same);
        }
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("nautaz-library".into())
            .spawn(move || {
                let _ = tx.send(port.call(&request));
                ctx.request_repaint();
            });
        if spawned.is_ok() {
            self.jobs.push((work, rx));
        }
    }

    pub fn read_projects(&mut self, ctx: &egui::Context) {
        self.projects_at = Some(Instant::now());
        self.spawn(ctx, Work::Projects, LibraryRequest::Projects);
    }

    pub fn read_reports(&mut self, ctx: &egui::Context) {
        self.reports_at = Some(Instant::now());
        let filters = self.filters.clone();
        let request = LibraryRequest::Reports {
            project: filters.project.clone(),
            result: filters.result.map(|result| result.id().to_owned()),
            since_ms: filters.period.since(nautaz_protocol::unix_time_ms()),
        };
        self.spawn(ctx, Work::Reports(filters), request);
    }

    fn read_latest(&mut self, ctx: &egui::Context) {
        self.latest_at = Some(Instant::now());
        let request = LibraryRequest::Reports {
            project: None,
            result: None,
            since_ms: None,
        };
        self.spawn(ctx, Work::Latest, request);
    }

    pub fn show_report(&mut self, ctx: &egui::Context, id: String) {
        self.report = Some(id.clone());
        let request = LibraryRequest::ShowReport { report: id.clone() };
        self.spawn(ctx, Work::Show(id), request);
    }

    /// Reads what the page needs, once and then from time to time.
    fn refresh(&mut self, ctx: &egui::Context, page: Page) {
        let old = |at: Option<Instant>, limit| at.is_none_or(|at| at.elapsed() > limit);
        // The filters of «Informes» name the projects.
        if page != Page::Spaces && old(self.projects_at, PROJECTS_REFRESH) {
            self.read_projects(ctx);
        }
        if page == Page::Reports && old(self.reports_at, REPORTS_REFRESH) {
            self.read_reports(ctx);
        }
        if page == Page::Home && old(self.latest_at, REPORTS_REFRESH) {
            self.read_latest(ctx);
        }
    }

    fn answer(&mut self, ctx: &egui::Context, locale: Locale, work: Work, answer: Value) {
        let outcome = if answer["ok"] == true {
            Ok(&answer["result"])
        } else {
            Err(Failure::parse(&answer["error"]))
        };
        match work {
            Work::Projects => self.projects = Some(outcome.map(Projects::parse)),
            Work::Reports(filters) => {
                if filters == self.filters {
                    self.reports = Some(outcome.map(Reports::parse));
                }
            }
            Work::Latest => {
                let list = outcome.map(Reports::parse).map(|reports| reports.list);
                self.latest = list.ok().and_then(|list| list.into_iter().next());
            }
            Work::Show(id) => {
                if self.report.as_ref() == Some(&id) {
                    let detail = outcome.and_then(|value| {
                        let report = Report::parse(value).ok_or_else(|| Failure::parse(value))?;
                        Ok((report, Detail::parse(value, locale)))
                    });
                    self.detail = Some((id, detail));
                }
            }
            ordered => self.done(ctx, &ordered, outcome),
        }
    }

    fn done(&mut self, ctx: &egui::Context, work: &Work, outcome: Result<&Value, Failure>) {
        let result = match outcome {
            Ok(result) => result,
            Err(failure) => {
                self.failure = Some(failure);
                self.focus = self.form.as_ref().map(|_| Focus::Folder);
                return;
            }
        };
        match work {
            Work::Add | Work::Create => {
                self.notice = Some(match (work, &result["added"]) {
                    (Work::Create, _) => K::DoneCreated,
                    (_, Value::Bool(false)) => K::DoneKnown,
                    _ => K::DoneAdded,
                });
                self.form = None;
                self.project = result["id"].as_str().map(str::to_owned);
                self.focus = Some(Focus::Main);
            }
            Work::Remove => {
                self.notice = Some(K::DoneRemoved);
                self.project = None;
                self.focus = Some(Focus::Main);
                if self.run.as_ref().is_some_and(|run| !run.active()) {
                    self.run = None;
                }
                // Its reports are only listed while it is registered.
                self.filters.project = None;
                self.report = None;
                self.reports_at = None;
                self.latest_at = None;
            }
            Work::OpenReport => self.notice = Some(K::Opened),
            _ => {}
        }
        if matches!(work, Work::Add | Work::Create | Work::Remove) {
            self.read_projects(ctx);
        }
    }

    pub fn start_run(&mut self, ctx: &egui::Context) {
        let Some(project) = self.selected_project() else {
            return;
        };
        let run = Run::new(project);
        self.clear_messages();
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        let control = port::start_run(run.project.clone(), move |event| {
            let _ = tx.send(event);
            ctx.request_repaint();
        });
        if control.is_none() {
            self.failure = Some(Failure::parse(&Value::Null));
            return;
        }
        self.control = control;
        self.events = Some(rx);
        self.run = Some(run);
    }

    /// «Cancelar pruebas», or the window closing.
    pub fn stop_run(&mut self, stop: Stop) {
        if let (Some(run), Some(control)) = (self.run.as_mut(), &self.control)
            && run.active()
        {
            run.cancelling = true;
            control.ask(stop);
        }
    }

    fn follow_run(&mut self) {
        let Some(events) = &self.events else {
            return;
        };
        let ended = loop {
            match events.try_recv() {
                Ok(event) => {
                    if let Some(run) = self.run.as_mut() {
                        run.apply(&event);
                    }
                }
                Err(mpsc::TryRecvError::Empty) => break false,
                Err(mpsc::TryRecvError::Disconnected) => break true,
            }
        };
        if ended {
            self.events = None;
            self.control = None;
            if let Some(run) = self.run.as_mut() {
                run.ended();
            }
            // Its report and its last use are new.
            self.projects_at = None;
            self.reports_at = None;
            self.latest_at = None;
        }
    }

    pub fn ask_focus(&mut self, target: Focus) {
        self.focus = Some(target);
    }

    /// Gives `response` the focus if it is the control waiting for it.
    pub fn take_focus(&mut self, target: Focus, response: &Response) {
        if self.focus == Some(target) {
            self.focus = None;
            response.request_focus();
            response.scroll_to_me(None);
        }
    }
}

// ---------------------------------------------------------------------------------------
// Widgets of the pages.

pub(crate) fn title(ui: &mut Ui, text: &str, size: f32, palette: &theme::Theme) -> Response {
    let text = RichText::new(text).size(size).family(family(FAMILY_BOLD));
    ui.add(egui::Label::new(text.color(fill(palette.text))).wrap())
}

pub(crate) fn body(ui: &mut Ui, text: &str, palette: &theme::Theme) {
    let text = RichText::new(text).size(13.0);
    let text = text.family(family(FAMILY_REGULAR));
    ui.add(egui::Label::new(text.color(fill(palette.text))).wrap());
}

/// The only filled button of a group, or an outlined one. Disabled, it says why.
pub(crate) fn button(
    ui: &mut Ui,
    label: &str,
    primary: bool,
    why: Option<&str>,
    palette: &theme::Theme,
) -> Response {
    let enabled = why.is_none();
    let hint = why.unwrap_or(label);
    let response = tool_button(ui, None, label, enabled, enabled, hint, palette, primary);
    if let Some(why) = why {
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, false, format!("{label}. {why}"))
        });
    }
    response
}

pub(crate) fn tone_color(tone: Tone, palette: &theme::Theme) -> Color32 {
    fill(match tone {
        Tone::Good => palette.action,
        Tone::Bad => palette.danger,
        Tone::Warning => palette.warning,
        Tone::Quiet => palette.text_muted,
    })
}

/// A different shape per tone: the color is never alone.
pub(crate) fn paint_tone(
    painter: &egui::Painter,
    center: egui::Pos2,
    tone: Tone,
    palette: &theme::Theme,
) {
    let icon = match tone {
        Tone::Good => Icon::Check,
        Tone::Bad => Icon::Close,
        Tone::Warning => Icon::Warning,
        Tone::Quiet => Icon::Info,
    };
    paint_icon(painter, center, icon, tone_color(tone, palette));
}

/// Icon and words of a state.
pub(crate) fn tone_line(ui: &mut Ui, tone: Tone, text: &str, palette: &theme::Theme) {
    ui.horizontal_top(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
        paint_tone(ui.painter(), rect.center(), tone, palette);
        let text = RichText::new(text)
            .size(13.0)
            .family(family(FAMILY_SEMIBOLD));
        ui.add(egui::Label::new(text.color(fill(palette.text))).wrap());
    });
}

pub(crate) struct Row<'a> {
    pub selected: bool,
    pub tone: Tone,
    pub title: &'a str,
    pub state: &'a str,
    pub line: &'a str,
}

/// A row of a list: title and state, then one muted line.
pub(crate) fn list_row(ui: &mut Ui, row: &Row<'_>, palette: &theme::Theme) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 52.0), Sense::click());
    let name = format!("{}. {}. {}", row.title, row.state, row.line);
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Button, true, row.selected, &name)
    });
    let painter = ui.painter();
    if row.selected || response.hovered() {
        painter.rect_filled(rect, theme::RADIUS_CONTROL, fill(palette.surface_muted));
    }
    if row.selected {
        let mark = Rect::from_min_size(rect.min + vec2(0.0, 6.0), vec2(3.0, rect.height() - 12.0));
        painter.rect_filled(mark, 1.0, fill(palette.action));
    }
    let left = rect.left() + 34.0;
    let right = rect.right() - 10.0;
    paint_tone(
        painter,
        pos2(rect.left() + 18.0, rect.top() + 16.0),
        row.tone,
        palette,
    );
    let state = painter.layout_no_wrap(
        row.state.to_owned(),
        FontId::new(12.0, family(FAMILY_SEMIBOLD)),
        tone_color(row.tone, palette),
    );
    let state_x = right - state.size().x;
    painter.galley(pos2(state_x, rect.top() + 8.0), state, fill(palette.text));
    let text = |text: &str, size, font, color, width| {
        elided(ui, text, FontId::new(size, family(font)), color, width)
    };
    let ink = fill(palette.text);
    let muted = fill(palette.text_muted);
    let first = text(row.title, 13.0, FAMILY_SEMIBOLD, ink, state_x - left - 8.0);
    painter.galley(pos2(left, rect.top() + 7.0), first, ink);
    let second = text(row.line, 12.0, FAMILY_REGULAR, muted, right - left);
    painter.galley(pos2(left, rect.top() + 28.0), second, muted);
    focus_ring(ui, &response, fill(palette.focus));
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    response.on_hover_text(row.line)
}

/// A bordered surface as wide as the space left.
pub(crate) fn card(ui: &mut Ui, palette: &theme::Theme, add: impl FnOnce(&mut Ui)) {
    egui::Frame::new()
        .fill(fill(palette.surface))
        .stroke(Stroke::new(1.0_f32, fill(palette.border)))
        .corner_radius(theme::RADIUS_PANEL)
        .inner_margin(Margin::same(16))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            // Columns justify their content, which would stretch the words of a line.
            ui.with_layout(egui::Layout::top_down(egui::Align::Min), add);
        });
}

/// What a card of «Inicio» leads to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Door {
    Agents,
    Projects,
    Reports,
    Engines,
}

impl Viewer {
    pub(crate) fn window_facts(&self) -> WindowFacts {
        WindowFacts {
            browser: self.engines.missing().is_none(),
            socket: self.socket.is_some(),
            running: self.library.running(),
        }
    }

    pub(crate) fn open_page(&mut self, page: Page) {
        // Without spaces, the workspace is «Inicio» already.
        let page = if page == Page::Home && self.engine_view.surfaces.is_empty() {
            Page::Spaces
        } else {
            page
        };
        if self.library.page != page {
            self.library.page = page;
            // Read again on entry: a run may have ended elsewhere.
            self.library.projects_at = None;
            self.library.reports_at = None;
            self.library.latest_at = None;
            self.library.clear_messages();
            self.library.confirm = None;
            self.library.form = None;
        }
    }

    /// Esc and the back button: one step at a time.
    pub(crate) fn page_back(&mut self) {
        let library = &mut self.library;
        match library.page {
            Page::Projects if library.confirm.take().is_some() => library.focus = Some(Focus::Main),
            Page::Projects if library.form.is_some() => self.close_project_form(),
            Page::Projects | Page::Reports => self.open_page(Page::Home),
            Page::Home | Page::Spaces => self.open_page(Page::Spaces),
        }
    }

    /// The page on screen, which without spaces is «Inicio».
    pub(crate) fn shown_page(&self) -> Page {
        match self.library.page {
            Page::Spaces if self.engine_view.surfaces.is_empty() => Page::Home,
            page => page,
        }
    }

    pub(crate) fn page_name(&self, locale: Locale) -> &'static str {
        let key = match self.shown_page() {
            Page::Spaces => K::Spaces,
            Page::Home => K::Home,
            Page::Projects => K::Projects,
            Page::Reports => K::Reports,
        };
        tr_lib(locale, key)
    }

    /// Answers of the workers and events of the run (every frame).
    pub(crate) fn poll_library(&mut self, ctx: &egui::Context, locale: Locale) {
        if self.closing {
            self.library.stop_run(Stop::Now);
        }
        self.library.follow_run();
        if let Some(answer) = self.library.chooser.poll() {
            self.project_folder_picked(answer.outcome);
        }
        let mut index = 0;
        while index < self.library.jobs.len() {
            match self.library.jobs[index].1.try_recv() {
                Err(mpsc::TryRecvError::Empty) => index += 1,
                answer => {
                    let (work, _) = self.library.jobs.remove(index);
                    let answer = answer.unwrap_or_default();
                    self.library.answer(ctx, locale, work, answer);
                }
            }
        }
        if self.library.locale.replace(locale) != Some(locale)
            && let Some(id) = self.library.report.clone()
        {
            self.library.show_report(ctx, id);
        }
        let page = self.shown_page();
        self.library.refresh(ctx, page);
        if page == Page::Home && self.engines.browser {
            self.engines.read_once(ctx);
        }
    }

    /// Header button that leads to «Inicio» from the spaces and back.
    pub(crate) fn home_button(&mut self, ui: &mut Ui, locale: Locale) {
        let bar = theme::SIGNATURE_BAR;
        let (rect, _) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::hover());
        let here = self.shown_page() == Page::Home;
        if here {
            ui.painter()
                .rect_filled(rect, theme::RADIUS_CONTROL, fill(bar.chip_fill));
        }
        let response = crate::shell::icon_button(
            ui,
            rect,
            ui.id().with("home"),
            Icon::Home,
            tr_lib(locale, K::HomeTooltip),
            fill(bar.text),
            fill(bar.chip_fill),
            fill(bar.control_border),
        );
        if response.clicked() {
            self.open_page(Page::Home);
        }
    }

    /// Everything below the header, instead of the spaces.
    pub(crate) fn library_page(&mut self, ui: &mut Ui, locale: Locale, palette: &theme::Theme) {
        self.handoff_reminder(ui, locale, palette);
        match self.library.page {
            Page::Projects => self.projects_page(ui, locale, palette),
            Page::Reports => self.reports_page(ui, locale, palette),
            Page::Home | Page::Spaces => {
                let area = ui.available_rect_before_wrap();
                self.home_page(ui, area, locale, palette);
            }
        }
    }

    /// Its strip is drawn on the space, which is not on screen.
    fn handoff_reminder(&mut self, ui: &mut Ui, locale: Locale, palette: &theme::Theme) {
        let waiting = self.engine_view.surfaces.iter().find_map(|surface| {
            let id = surface.lock().unwrap().state().id.clone();
            (self.handoff_view(&id)["state"] == "requested").then_some(id)
        });
        let Some(space) = waiting else {
            return;
        };
        ui.horizontal_wrapped(|ui| {
            tone_line(
                ui,
                Tone::Warning,
                tr_lib(locale, K::HandoffWaiting),
                palette,
            );
            if button(ui, tr_lib(locale, K::HandoffGo), false, None, palette).clicked() {
                self.view.selected = Some(space);
                self.open_page(Page::Spaces);
            }
        });
        ui.add_space(4.0);
    }

    /// Back button, title of the page and its actions.
    pub(crate) fn page_header(
        &mut self,
        ui: &mut Ui,
        name: K,
        locale: Locale,
        palette: &theme::Theme,
        actions: impl FnOnce(&mut Self, &mut Ui),
    ) {
        ui.horizontal(|ui| {
            ui.set_height(32.0);
            let label = tr_lib(locale, K::Home);
            let hint = tr_lib(locale, K::BackHome);
            let back = tool_button(
                ui,
                Some(Icon::CollapseLeft),
                label,
                false,
                true,
                hint,
                palette,
                false,
            );
            if back.clicked() {
                self.open_page(Page::Home);
            }
            title(ui, tr_lib(locale, name), 18.0, palette);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                actions(self, ui)
            });
        });
        ui.add_space(4.0);
    }

    /// The last thing that happened, also for assistive technology.
    pub(crate) fn page_messages(&mut self, ui: &mut Ui, locale: Locale, palette: &theme::Theme) {
        let mut said = None;
        if let Some(failure) = &self.library.failure {
            let words = failure.words(locale);
            tone_line(ui, Tone::Bad, &words, palette);
            small(ui, &failure.detail(), fill(palette.text_muted));
            said = Some(words);
        } else if let Some(notice) = self.library.notice {
            let words = tr_lib(locale, notice);
            tone_line(ui, Tone::Good, words, palette);
            said = Some(words.to_owned());
        }
        if said.is_some() {
            ui.add_space(8.0);
        }
        if self.library.page == Page::Projects
            && let Some(run) = &self.library.run
        {
            // Not the count of each step: only the changes that matter.
            said = said.or_else(|| match run.phase {
                crate::library_model::Phase::Running if !run.cancelling => {
                    Some(tr_lib(locale, K::RunStarting).to_owned())
                }
                _ => Some(run.headline(locale)),
            });
        }
        if said != self.library.announced {
            if let Some(text) = &said {
                let info = egui::WidgetInfo::labeled(egui::WidgetType::Label, true, text);
                ui.ctx().output_mut(|output| {
                    output
                        .events
                        .push(egui::output::OutputEvent::ValueChanged(info))
                });
            }
            self.library.announced = said;
        }
    }

    /// A list and the detail of what is selected in it: side by side, or one at a time in a
    /// narrow window.
    pub(crate) fn panes(
        &mut self,
        ui: &mut Ui,
        locale: Locale,
        palette: &theme::Theme,
        selected: bool,
        list: impl FnOnce(&mut Self, &mut Ui),
        detail: impl FnOnce(&mut Self, &mut Ui),
    ) {
        let area = ui.available_rect_before_wrap().intersect(ui.clip_rect());
        let scroll = |ui: &mut Ui, rect: Rect, id: &str, add: &mut dyn FnMut(&mut Ui)| {
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect).id_salt(id));
            egui::ScrollArea::vertical()
                .id_salt(id)
                .auto_shrink([false, false])
                .show(&mut child, |ui| {
                    // Room for the focus ring and the scroll bar.
                    egui::Frame::new()
                        .inner_margin(Margin {
                            left: 2,
                            right: 12,
                            top: 2,
                            bottom: 8,
                        })
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            add(ui)
                        });
                });
        };
        let mut list = Some(list);
        let mut detail = Some(detail);
        if area.width() >= TWO_PANES {
            let cut = area.left() + LIST_WIDTH;
            let left = Rect::from_min_max(area.min, pos2(cut, area.bottom()));
            let right = Rect::from_min_max(pos2(cut + 16.0, area.top()), area.max);
            ui.painter().line_segment(
                [pos2(cut + 7.5, area.top()), pos2(cut + 7.5, area.bottom())],
                Stroke::new(1.0_f32, fill(palette.border)),
            );
            scroll(ui, left, "library-list", &mut |ui| {
                if let Some(list) = list.take() {
                    list(self, ui);
                }
            });
            scroll(ui, right, "library-detail", &mut |ui| {
                if let Some(detail) = detail.take() {
                    detail(self, ui);
                }
            });
        } else if selected {
            scroll(ui, area, "library-detail", &mut |ui| {
                let label = tr_lib(locale, K::BackList);
                if button(ui, label, false, None, palette).clicked() {
                    self.library.project = None;
                    self.library.report = None;
                }
                ui.add_space(8.0);
                if let Some(detail) = detail.take() {
                    detail(self, ui);
                }
            });
        } else {
            scroll(ui, area, "library-list", &mut |ui| {
                if let Some(list) = list.take() {
                    list(self, ui);
                }
            });
        }
        ui.allocate_rect(area, Sense::hover());
    }

    // -----------------------------------------------------------------------------------
    // «Inicio».

    fn connected_agents(&self) -> u64 {
        let Some(registry) = &self.engine_view.connections else {
            return 0;
        };
        let registry = registry.lock().unwrap_or_else(|e| e.into_inner());
        let agents = registry.connections();
        let agents = agents
            .iter()
            .filter(|agent| agent.via == Via::Mcp && agent.state == ConnectionState::Active);
        agents.count() as u64
    }

    fn door_text(&self, door: Door, locale: Locale) -> String {
        match door {
            Door::Agents => match self.connected_agents() {
                0 => tr_lib(locale, K::AgentsNone).into(),
                n => count(locale, n, K::AgentsOne, K::AgentsMany),
            },
            Door::Projects => match (&self.library.run, self.library.project_list().len()) {
                (Some(run), _) if run.active() => tr_lib_n(locale, K::ProjectsRunning, &run.name),
                (_, 0) => tr_lib(locale, K::ProjectsNone).into(),
                (_, n) => count(locale, n as u64, K::ProjectsOne, K::ProjectsMany),
            },
            Door::Reports => match &self.library.latest {
                Some(report) => {
                    let (state, _) = report.status();
                    let line = format!(
                        "{} · {} · {}",
                        report.title(locale),
                        tr_lib(locale, state),
                        crate::library_model::format_date(report.at_ms, self.clock_offset)
                    );
                    tr_lib_n(locale, K::ReportsLast, line)
                }
                None => tr_lib(locale, K::ReportsNone).into(),
            },
            Door::Engines => match (self.engines.missing(), self.engines.running_version()) {
                (Some(EngKey::NeedsEngine), _) => {
                    crate::engines_i18n::tr_eng(locale, EngKey::StatusNotInstalled).into()
                }
                (Some(why), _) => crate::engines_i18n::tr_eng(locale, why).into(),
                (None, Some(version)) => tr_lib_n(locale, K::EnginesReady, version),
                (None, None) => tr_lib(locale, K::EnginesReadyShort).into(),
            },
        }
    }

    /// The four entries (N13), when no space is open or from the header.
    pub(crate) fn home_page(
        &mut self,
        ui: &mut Ui,
        area: Rect,
        locale: Locale,
        palette: &theme::Theme,
    ) {
        // A toolbar wider than a small window must not push the cards out of it.
        let area = area.intersect(ui.clip_rect());
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(area).id_salt("home"));
        egui::ScrollArea::vertical()
            .id_salt("home")
            .auto_shrink([false, false])
            .show(&mut child, |ui| {
                let width = (ui.available_width() - 32.0).clamp(240.0, 760.0);
                let side = ((ui.available_width() - width) / 2.0).max(0.0);
                ui.horizontal_top(|ui| {
                    ui.add_space(side);
                    ui.vertical(|ui| {
                        ui.set_width(width);
                        self.home_content(ui, area.height(), locale, palette);
                    });
                });
            });
    }

    fn home_content(&mut self, ui: &mut Ui, height: f32, locale: Locale, palette: &theme::Theme) {
        let spaces = !self.engine_view.surfaces.is_empty();
        ui.add_space(((height - 480.0) / 2.0).clamp(16.0, 120.0));
        ui.add(egui::Image::new((self.logo_large.id(), vec2(48.0, 48.0))));
        ui.add_space(12.0);
        let engine = self.engines.missing();
        if !self.no_engine_state(ui, locale, palette) {
            title(ui, tr_lib(locale, K::HomeTitle), 20.0, palette);
            ui.add_space(4.0);
            let text = if spaces {
                K::HomeBodySpaces
            } else {
                K::HomeBody
            };
            body(ui, tr_lib(locale, text), palette);
        }
        if spaces {
            ui.add_space(8.0);
            if button(ui, tr_lib(locale, K::BackSpaces), false, None, palette).clicked() {
                self.open_page(Page::Spaces);
            }
        }
        ui.add_space(20.0);
        // One filled button: what is missing first.
        let first = if engine.is_some() {
            Some(Door::Engines)
        } else {
            (self.connected_agents() == 0).then_some(Door::Agents)
        };
        let doors = [Door::Agents, Door::Projects, Door::Reports, Door::Engines];
        let columns = if ui.available_width() >= 560.0 { 2 } else { 1 };
        for pair in doors.chunks(columns) {
            // Both cards of a row are as tall as the taller one was in the last frame.
            let id = ui.id().with(("home-row", pair[0] as u8, columns));
            let tall: f32 = ui.data(|data| data.get_temp(id)).unwrap_or(0.0);
            let mut taller = 0.0_f32;
            ui.columns(columns, |cells| {
                for (cell, door) in cells.iter_mut().zip(pair) {
                    let wanted = self.home_card(cell, *door, first, tall, locale, palette);
                    taller = taller.max(wanted);
                }
            });
            if (taller - tall).abs() > 0.5 {
                ui.data_mut(|data| data.insert_temp(id, taller));
                ui.ctx().request_repaint();
            }
            ui.add_space(8.0);
        }
    }

    /// Draws one card and returns the height of its text.
    fn home_card(
        &mut self,
        ui: &mut Ui,
        door: Door,
        first: Option<Door>,
        tall: f32,
        locale: Locale,
        palette: &theme::Theme,
    ) -> f32 {
        let (icon, name) = match door {
            Door::Agents => (Icon::Pointer, K::Agents),
            Door::Projects => (Icon::Folder, K::Projects),
            Door::Reports => (Icon::Report, K::Reports),
            Door::Engines => (Icon::Globe, K::Engines),
        };
        let text = self.door_text(door, locale);
        let primary = first == Some(door);
        let mut used = 0.0;
        card(ui, palette, |ui| {
            let top = ui.cursor().top();
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
                paint_icon(ui.painter(), rect.center(), icon, fill(palette.action));
                title(ui, tr_lib(locale, name), 15.0, palette);
            });
            ui.add_space(4.0);
            small(ui, &text, fill(palette.text_muted));
            used = ui.cursor().top() - top;
            ui.add_space((tall - used).max(0.0) + 8.0);
            let label = |key| tr_lib(locale, key);
            match door {
                Door::Agents if self.connected_agents() == 0 => {
                    let label = tr_connect(locale, ConnectKey::Title);
                    if button(ui, label, primary, None, palette).clicked() {
                        self.connect.request_open = true;
                    }
                }
                Door::Agents => {
                    let button = button(ui, label(K::AgentsManage), primary, None, palette);
                    if button.clicked() {
                        self.view.prefs_section = Section::Agents;
                        self.view.prefs_search.clear();
                        self.view.prefs_request = Some(true);
                        self.view.prefs_keyboard = button.has_focus();
                    }
                }
                Door::Projects => {
                    if button(ui, label(K::ProjectsOpen), primary, None, palette).clicked() {
                        self.open_page(Page::Projects);
                    }
                }
                Door::Reports => {
                    if button(ui, label(K::ReportsOpen), primary, None, palette).clicked() {
                        self.open_page(Page::Reports);
                    }
                }
                Door::Engines => self.engine_button(ui, locale, palette),
            }
        });
        used
    }

    /// `ui.view` `page`: what shows and what the entries of «Inicio» say.
    pub(crate) fn page_report(&self, locale: Locale) -> Value {
        json!({
            "page": self.shown_page().id(),
            "home": (self.shown_page() == Page::Home).then(|| json!({
                "agents": self.door_text(Door::Agents, locale),
                "projects": self.door_text(Door::Projects, locale),
                "reports": self.door_text(Door::Reports, locale),
                "engines": self.door_text(Door::Engines, locale),
            })),
        })
    }

    /// Result of the last order, as `ui.projects` and `ui.reports` report it.
    pub(crate) fn messages_report(&self, locale: Locale) -> Value {
        json!({
            "page": self.shown_page().id(),
            "busy": self.library.busy(),
            "loaded": self.library.up_to_date(),
            "notice": self.library.notice.map(|key| tr_lib(locale, key)),
            "failure": self.library.failure.as_ref().map(|failure| json!({
                "code": failure.code,
                "text": failure.words(locale),
                "detail": failure.detail(),
            })),
        })
    }
}
