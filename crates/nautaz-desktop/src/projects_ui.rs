//! Spec 057 (N07, N08): the «Proyectos» page and the `ui.projects` stdin hook.
//!
//! The project file is the only source of what shows here: Nautaz keeps where it is, a name
//! and when it last ran. Suites and viewports are edited outside (D1). A run needs this
//! window's own socket and engine; the secrets it needs come from the environment and only
//! their names are ever read here.

use crate::engines_i18n::EngKey;
use crate::engines_ui::{facts, small};
use crate::file_chooser_model::{self as chooser_model, Outcome, Pick};
use crate::i18n::Locale;
use crate::library_i18n::{LibKey as K, count, tr_lib, tr_lib_n};
use crate::library_model::{Phase, Project, ResultKind, Tone, format_date, secret_names};
use crate::library_port::{LibraryRequest, Stop};
use crate::library_ui::{
    Focus, Form, Page, Row, Work, body, button, card, list_row, title, tone_line,
};
use crate::prefs_ui::subheading;
use crate::{FAMILY_SEMIBOLD, Viewer, family, fill};
use eframe::egui::{self, Margin, RichText, Ui};
use nautaz_protocol::{Response as Reply, respond};
use nautaz_theme as theme;
use serde_json::{Value, json};
use std::time::Instant;

fn row_tone(project: &Project) -> Tone {
    if project.valid {
        Tone::Good
    } else {
        Tone::Warning
    }
}

impl Viewer {
    pub(crate) fn projects_page(&mut self, ui: &mut Ui, locale: Locale, palette: &theme::Theme) {
        let empty = self.library.project_list().is_empty();
        let forming = self.library.form.is_some();
        self.page_header(ui, K::Projects, locale, palette, |viewer, ui| {
            // Without projects the same buttons are in the middle of the page.
            if !empty && !forming {
                viewer.project_buttons(ui, locale, palette);
            }
        });
        self.page_messages(ui, locale, palette);
        self.run_card(ui, locale, palette);
        if forming {
            egui::ScrollArea::vertical()
                .id_salt("project-form")
                .show(ui, |ui| self.project_form(ui, locale, palette));
            return;
        }
        let muted = fill(palette.text_muted);
        let problem = match &self.library.projects {
            None => {
                small(ui, tr_lib(locale, K::Loading), muted);
                return;
            }
            Some(Err(failure)) => Some(failure.clone()),
            Some(Ok(projects)) => projects.problem.clone(),
        };
        if let Some(problem) = problem {
            tone_line(ui, Tone::Warning, &problem.words(locale), palette);
            small(ui, &problem.detail(), muted);
            ui.add_space(8.0);
        }
        if empty {
            ui.add_space(24.0);
            ui.scope(|ui| {
                ui.set_max_width(560.0);
                title(ui, tr_lib(locale, K::ProjectsEmptyTitle), 16.0, palette);
                ui.add_space(4.0);
                body(ui, tr_lib(locale, K::ProjectsEmptyBody), palette);
            });
            ui.add_space(12.0);
            ui.horizontal_wrapped(|ui| self.project_buttons(ui, locale, palette));
            return;
        }
        let selected = self.library.selected_project().is_some();
        self.panes(
            ui,
            locale,
            palette,
            selected,
            |viewer, ui| viewer.project_list(ui, locale, palette),
            |viewer, ui| viewer.project_detail(ui, locale, palette),
        );
    }

    fn project_buttons(&mut self, ui: &mut Ui, locale: Locale, palette: &theme::Theme) {
        let why = self.library.busy().then_some(tr_lib(locale, K::WhyBusy));
        // With projects, the filled button is the one that runs them.
        let first = self.library.project_list().is_empty();
        let add = button(ui, tr_lib(locale, K::Add), first, why, palette);
        self.library.take_focus(Focus::Main, &add);
        if add.clicked() {
            self.open_project_form(ui.ctx(), false);
        }
        if button(ui, tr_lib(locale, K::Create), false, why, palette).clicked() {
            self.open_project_form(ui.ctx(), true);
        }
    }

    fn project_list(&mut self, ui: &mut Ui, locale: Locale, palette: &theme::Theme) {
        small(
            ui,
            tr_lib(locale, K::ProjectsIntro),
            fill(palette.text_muted),
        );
        ui.add_space(8.0);
        let mut chosen = None;
        for project in self.library.project_list() {
            let line = if project.valid {
                project.summary(locale)
            } else {
                project.folder.clone()
            };
            let row = Row {
                selected: self.library.project.as_ref() == Some(&project.id),
                tone: row_tone(project),
                title: &project.name,
                state: tr_lib(locale, project.state()),
                line: &line,
            };
            if list_row(ui, &row, palette).clicked() {
                chosen = Some(project.id.clone());
            }
        }
        if chosen.is_some() {
            self.select_project(chosen);
        }
    }

    fn select_project(&mut self, id: Option<String>) {
        self.library.project = id;
        self.library.confirm = None;
        self.library.clear_messages();
    }

    fn project_detail(&mut self, ui: &mut Ui, locale: Locale, palette: &theme::Theme) {
        let muted = fill(palette.text_muted);
        let Some(project) = self.library.selected_project().cloned() else {
            small(ui, tr_lib(locale, K::PickProject), muted);
            return;
        };
        title(ui, &project.name, 18.0, palette);
        tone_line(
            ui,
            row_tone(&project),
            tr_lib(locale, project.state()),
            palette,
        );
        ui.add_space(8.0);
        self.project_actions(ui, &project, locale, palette);
        if project.missing {
            ui.add_space(8.0);
            body(ui, tr_lib(locale, K::MissingHint), palette);
        }
        ui.add_space(12.0);
        let line = |key, value: String| (tr_lib(locale, key).to_owned(), value);
        let mut lines = vec![line(K::Folder, project.folder.clone())];
        if let Some(url) = &project.base_url {
            lines.push(line(K::BaseUrl, url.clone()));
        }
        if !project.missing {
            let engine = if self.engines.missing().is_none() {
                K::EngineAvailable
            } else {
                K::EngineNeeded
            };
            lines.push(line(K::Engine, tr_lib(locale, engine).into()));
        }
        if !project.secrets.is_empty() {
            let (key, names) = if project.secrets_missing.is_empty() {
                (K::SecretsSet, &project.secrets)
            } else {
                (K::SecretsMissing, &project.secrets_missing)
            };
            lines.push(line(K::Secrets, tr_lib_n(locale, key, secret_names(names))));
        }
        let used = project.last_used.map_or_else(
            || tr_lib(locale, K::Never).to_owned(),
            |at| format_date(at, self.clock_offset),
        );
        lines.push(line(K::LastUsed, used));
        facts(ui, &lines, palette);
        if !project.problems.is_empty() && !project.missing {
            subheading(ui, tr_lib(locale, K::Problems), palette);
            small(ui, tr_lib(locale, K::InvalidHint), muted);
            for problem in &project.problems {
                ui.add_space(6.0);
                if let Some(at) = &problem.location {
                    let at = RichText::new(at).size(12.0).monospace();
                    ui.add(egui::Label::new(at.color(fill(palette.text))).wrap());
                }
                small(ui, &problem.message, muted);
            }
            if project.problems_cut {
                small(ui, tr_lib(locale, K::ProblemsMore), muted);
            }
        }
        if !project.suites.is_empty() {
            subheading(ui, tr_lib(locale, K::Suites), palette);
            for suite in &project.suites {
                let mut text = format!(
                    "{} · {}",
                    count(locale, suite.features, K::FeaturesOne, K::FeaturesMany),
                    count(locale, suite.scenarios, K::ScenariosOne, K::ScenariosMany),
                );
                if !suite.tags.is_empty() {
                    text = format!("{text} · {}", suite.tags.join(" "));
                }
                facts(ui, &[(suite.id.clone(), text)], palette);
            }
            subheading(ui, tr_lib(locale, K::Viewports), palette);
            let sizes = if project.viewports.is_empty() {
                tr_lib(locale, K::ViewportsNone).to_owned()
            } else {
                project.viewports.join(", ")
            };
            body(ui, &sizes, palette);
        }
    }

    fn project_actions(
        &mut self,
        ui: &mut Ui,
        project: &Project,
        locale: Locale,
        palette: &theme::Theme,
    ) {
        let blocked = project.blocked(self.window_facts());
        let why = blocked.map(|key| tr_lib_n(locale, key, secret_names(&project.secrets_missing)));
        let busy = self.library.busy().then_some(tr_lib(locale, K::WhyBusy));
        let ctx = ui.ctx().clone();
        let confirming = self.library.confirm.as_ref() == Some(&project.id);
        ui.horizontal_wrapped(|ui| {
            let run = button(
                ui,
                tr_lib(locale, K::Run),
                blocked.is_none() && !confirming,
                why.as_deref(),
                palette,
            );
            if run.clicked() {
                self.library.start_run(&ctx);
            }
            if button(ui, tr_lib(locale, K::ProjectReports), false, None, palette).clicked() {
                self.project_reports(&ctx, &project.id);
            }
            if !project.missing
                && button(ui, tr_lib(locale, K::OpenFolder), false, busy, palette).clicked()
            {
                self.open_project_folder(&ctx, &project.id);
            }
            let remove = button(ui, tr_lib(locale, K::Remove), false, busy, palette);
            if remove.clicked() {
                self.ask_remove(project.id.clone());
            }
        });
        // A disabled button only explains itself on hover: say it here too.
        if let Some(why) = &why
            && blocked != Some(K::WhyRunning)
        {
            ui.add_space(4.0);
            small(ui, why, fill(palette.text_muted));
        }
        if blocked == Some(K::WhyEngine) && !confirming {
            self.engine_button(ui, locale, palette);
        }
        if self.library.confirm.as_ref() == Some(&project.id) {
            ui.add_space(8.0);
            let question = tr_lib_n(locale, K::RemoveConfirm, &project.name);
            tone_line(ui, Tone::Warning, &question, palette);
            ui.horizontal_wrapped(|ui| {
                let label = tr_lib_n(locale, K::RemoveNow, &project.name);
                if button(ui, &label, true, busy, palette).clicked() {
                    self.remove_project(&ctx);
                }
                let cancel = button(ui, tr_lib(locale, K::Cancel), false, None, palette);
                self.library.take_focus(Focus::Cancel, &cancel);
                if cancel.clicked() {
                    self.library.confirm = None;
                    self.library.ask_focus(Focus::Main);
                }
            });
        }
    }

    pub(crate) fn project_reports(&mut self, ctx: &egui::Context, id: &str) {
        self.open_page(Page::Reports);
        self.library.filters = crate::library_model::Filters {
            project: Some(id.to_owned()),
            ..Default::default()
        };
        self.library.report = None;
        self.library.reports = None;
        self.library.read_reports(ctx);
    }

    fn open_project_folder(&mut self, ctx: &egui::Context, id: &str) {
        let request = LibraryRequest::OpenProject {
            project: id.to_owned(),
        };
        self.library.spawn(ctx, Work::OpenFolder, request);
    }

    fn ask_remove(&mut self, id: String) {
        self.library.clear_messages();
        self.library.confirm = Some(id);
        self.library.ask_focus(Focus::Cancel);
    }

    fn remove_project(&mut self, ctx: &egui::Context) {
        if let Some(project) = self.library.confirm.take() {
            let request = LibraryRequest::RemoveProject { project };
            self.library.spawn(ctx, Work::Remove, request);
        }
    }

    /// The run of this window: what it is doing or how it ended.
    fn run_card(&mut self, ui: &mut Ui, locale: Locale, palette: &theme::Theme) {
        let Some(run) = self.library.run.clone() else {
            return;
        };
        card(ui, palette, |ui| {
            title(ui, &run.name, 14.0, palette);
            let headline = run.headline(locale);
            if run.active() {
                ui.horizontal(|ui| {
                    let ink = fill(palette.action);
                    ui.add(egui::Spinner::new().size(16.0).color(ink));
                    body(ui, &headline, palette);
                });
            } else {
                let tone = match &run.phase {
                    Phase::Finished { result, .. } => match result {
                        ResultKind::Passed => Tone::Good,
                        ResultKind::Failed => Tone::Bad,
                        _ => Tone::Warning,
                    },
                    _ => Tone::Warning,
                };
                tone_line(ui, tone, &headline, palette);
            }
            let detail = run.detail(locale);
            let hint = run.active().then(|| tr_lib(locale, K::RunHint).to_owned());
            if let Some(text) = detail.or(hint) {
                small(ui, &text, fill(palette.text_muted));
            }
            if let Phase::Refused(failure) = &run.phase {
                small(ui, &failure.detail(), fill(palette.text_muted));
            }
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                if run.active() {
                    let why = run.cancelling.then(|| tr_lib(locale, K::RunCancelling));
                    if button(ui, tr_lib(locale, K::RunCancel), false, why, palette).clicked() {
                        self.library.stop_run(Stop::Cancel);
                    }
                    if !self.engine_view.surfaces.is_empty()
                        && button(ui, tr_lib(locale, K::RunSpaces), false, None, palette).clicked()
                    {
                        self.open_page(Page::Spaces);
                    }
                }
                if let Phase::Finished {
                    report: Some(report),
                    ..
                } = &run.phase
                    && button(ui, tr_lib(locale, K::RunReport), false, None, palette).clicked()
                {
                    let ctx = ui.ctx().clone();
                    self.run_report(&ctx, &run.project, report.clone());
                }
            });
        });
        ui.add_space(12.0);
    }

    fn run_report(&mut self, ctx: &egui::Context, project: &str, report: String) {
        self.project_reports(ctx, project);
        self.library.show_report(ctx, report);
    }

    // -----------------------------------------------------------------------------------
    // Adding and creating.

    fn open_project_form(&mut self, ctx: &egui::Context, create: bool) {
        self.library.chooser.probe(ctx);
        self.library.clear_messages();
        self.library.confirm = None;
        self.library.form = Some(Form {
            create,
            folder: String::new(),
            base_url: String::new(),
            note: None,
        });
        self.library.ask_focus(Focus::Folder);
    }

    pub(crate) fn close_project_form(&mut self) {
        self.library.chooser.close();
        self.library.form = None;
        self.library.failure = None;
        self.library.ask_focus(Focus::Main);
    }

    pub(crate) fn project_folder_picked(&mut self, outcome: Outcome) {
        let Some(form) = self.library.form.as_mut() else {
            return;
        };
        match outcome {
            Outcome::Picked(path) => {
                form.folder = path;
                form.note = None;
            }
            Outcome::Cancelled => {}
            Outcome::NotLocal(_) | Outcome::NotUtf8 | Outcome::Failed(_) => {
                form.note = Some(K::ChooserFailed)
            }
        }
    }

    fn browse_project(&mut self, ctx: &egui::Context, locale: Locale) {
        let Some(form) = self.library.form.as_mut() else {
            return;
        };
        form.note = None;
        let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
        let request = chooser_model::Request {
            title: tr_lib(locale, K::ChooserTitle).to_owned(),
            accept: tr_lib(locale, K::ChooserAccept).to_owned(),
            wanted: String::new(),
            all: String::new(),
            start: chooser_model::folder_start(&form.folder, home, |p| p.is_dir()),
            parent_xid: self.library.parent_xid,
            pick: Pick::Folder,
        };
        self.library.chooser.open(ctx, "folder", None, request);
    }

    fn submit_project(&mut self, ctx: &egui::Context) {
        let Some(form) = &self.library.form else {
            return;
        };
        let folder = form.folder.trim();
        if folder.is_empty() {
            return;
        }
        let folder = std::path::PathBuf::from(folder);
        let base_url = Some(form.base_url.trim().to_owned()).filter(|url| !url.is_empty());
        let (work, request) = if form.create {
            (
                Work::Create,
                LibraryRequest::CreateProject { folder, base_url },
            )
        } else {
            (Work::Add, LibraryRequest::AddProject { folder })
        };
        self.library.spawn(ctx, work, request);
    }

    fn project_form(&mut self, ui: &mut Ui, locale: Locale, palette: &theme::Theme) {
        let ctx = ui.ctx().clone();
        let busy = self.library.busy();
        let muted = fill(palette.text_muted);
        let chooser = self.library.chooser.backend();
        let can_browse = !busy
            && matches!(chooser, Some(Some(_)))
            && self.library.chooser.open_field().is_none();
        let Some(form) = &self.library.form else {
            return;
        };
        let (create, note) = (form.create, form.note);
        let (name, hint) = if create {
            (K::Create, K::CreateHint)
        } else {
            (K::Add, K::AddHint)
        };
        ui.set_max_width(600.0);
        title(ui, tr_lib(locale, name), 16.0, palette);
        small(ui, tr_lib(locale, hint), muted);
        let mut submit = false;
        let mut browse = false;
        let fields: &[K] = if create {
            &[K::Folder, K::BaseUrl]
        } else {
            &[K::Folder]
        };
        for key in fields {
            ui.add_space(8.0);
            let label = tr_lib(locale, *key);
            ui.label(
                RichText::new(label)
                    .size(13.0)
                    .family(family(FAMILY_SEMIBOLD))
                    .color(fill(palette.text)),
            );
            ui.horizontal(|ui| {
                let Some(form) = self.library.form.as_mut() else {
                    return;
                };
                let text = match key {
                    K::Folder => &mut form.folder,
                    _ => &mut form.base_url,
                };
                let width = (ui.available_width() - 100.0).clamp(120.0, 440.0);
                let field = ui.add_enabled(
                    !busy,
                    egui::TextEdit::singleline(text)
                        .id_salt(("project", *key))
                        .font(egui::TextStyle::Monospace)
                        .desired_width(width)
                        .margin(Margin::symmetric(8, 5)),
                );
                let shown = text.clone();
                field.widget_info(|| {
                    egui::WidgetInfo::text_edit(!busy, String::new(), shown.clone(), label)
                });
                submit |= field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if *key == K::Folder {
                    self.library.take_focus(Focus::Folder, &field);
                    let label = tr_lib(locale, K::Browse);
                    let why = (!can_browse).then_some(label);
                    browse = button(ui, label, false, why, palette).clicked();
                }
            });
            if *key == K::BaseUrl {
                small(ui, tr_lib(locale, K::BaseUrlHint), muted);
            }
        }
        if browse {
            self.browse_project(&ctx, locale);
        }
        if let Some(note) = note.or(matches!(chooser, Some(None)).then_some(K::NoChooser)) {
            small(ui, tr_lib(locale, note), muted);
        }
        ui.add_space(12.0);
        ui.horizontal_wrapped(|ui| {
            let empty = self
                .library
                .form
                .as_ref()
                .is_none_or(|form| form.folder.trim().is_empty());
            let why = match (busy, empty) {
                (true, _) => Some(tr_lib(locale, K::WhyBusy)),
                (_, true) => Some(tr_lib(locale, K::WhyFolder)),
                _ => None,
            };
            submit |= button(ui, tr_lib(locale, name), true, why, palette).clicked();
            if button(ui, tr_lib(locale, K::Cancel), false, None, palette).clicked() {
                self.close_project_form();
            }
        });
        if submit {
            self.submit_project(&ctx);
        }
    }

    // -----------------------------------------------------------------------------------
    // Test hook.

    fn projects_report(&self, locale: Locale) -> Value {
        let library = &self.library;
        let mut out = self.messages_report(locale);
        out["projects"] = library
            .project_list()
            .iter()
            .map(|project| {
                json!({
                    "id": project.id,
                    "name": project.name,
                    "folder": project.folder,
                    "state": tr_lib(locale, project.state()),
                    "valid": project.valid,
                    "missing": project.missing,
                    "summary": project.summary(locale),
                    "viewports": project.viewports,
                    "problems": project.problems.iter().map(|p| json!({
                        "location": p.location, "message": p.message,
                    })).collect::<Vec<_>>(),
                    "blocked": self.blocked_text(project, locale),
                })
            })
            .collect();
        out["selected"] = json!(library.project);
        out["confirm"] = json!(library.confirm);
        out["form"] = json!(library.form.as_ref().map(|form| json!({
            "create": form.create, "folder": form.folder, "baseUrl": form.base_url,
        })));
        out["run"] = json!(library.run.as_ref().map(|run| json!({
            "project": run.project,
            "active": run.active(),
            "phase": match &run.phase {
                Phase::Starting => "starting",
                Phase::Running => "running",
                Phase::Finished { .. } => "finished",
                Phase::Refused(_) => "refused",
                Phase::Interrupted => "interrupted",
            },
            "result": match &run.phase {
                Phase::Finished { result, .. } => Some(result.id()),
                _ => None,
            },
            "report": match &run.phase {
                Phase::Finished { report, .. } => report.clone(),
                _ => None,
            },
            "text": run.headline(locale),
            "detail": run.detail(locale),
            "done": run.done,
            "cells": run.cells,
        })));
        out
    }

    fn blocked_text(&self, project: &Project, locale: Locale) -> Option<String> {
        let why = project.blocked(self.window_facts())?;
        Some(tr_lib_n(
            locale,
            why,
            secret_names(&project.secrets_missing),
        ))
    }

    /// Desktop-only stdin hook (tests and demos; not protocol).
    /// `{"method":"ui.projects","params":{...}}` with at most one of:
    /// - `open: true` shows the page, `back: true` is Esc, `refresh: true` reads the list;
    /// - `form: "add"|"create"|false`, `set: {folder?, baseUrl?}` types in it, `picked:
    ///   result` is an answer of the folder chooser, `submit: true` its button;
    /// - `select: id|null`; `run`, `cancelRun`, `report`, `reports`, `folder`, `remove`,
    ///   `confirm`, `cancel`: `true`, the buttons of the page.
    ///
    /// A button that is disabled answers with its reason. Without params it reports: poll
    /// until `busy` is `false` and `loaded` is `true`.
    pub(crate) fn ui_projects_command(
        &mut self,
        ctx: &egui::Context,
        line: &[u8],
        start: Instant,
    ) -> Option<Reply> {
        let value: Value = serde_json::from_slice(line).ok()?;
        if value.get("method")?.as_str()? != "ui.projects" {
            return None;
        }
        let id = value["id"].as_str().unwrap_or("invalid").to_owned();
        let params = value.get("params").cloned().unwrap_or_default();
        let locale = self.prefs.locale();
        let result = self
            .projects_hook(ctx, &params, locale)
            .map(|()| self.projects_report(locale));
        Some(respond(id, start, result))
    }

    fn projects_hook(
        &mut self,
        ctx: &egui::Context,
        params: &Value,
        locale: Locale,
    ) -> Result<(), String> {
        let asked = |name: &str| params[name] == true;
        if asked("open") {
            self.open_page(Page::Projects);
        } else if asked("back") {
            self.page_back();
        } else if asked("refresh") {
            self.library.read_projects(ctx);
        } else if let Some(form) = params.get("form") {
            self.open_page(Page::Projects);
            match form.as_str() {
                Some("add") => self.open_project_form(ctx, false),
                Some("create") => self.open_project_form(ctx, true),
                _ => self.close_project_form(),
            }
        } else if let Some(set) = params.get("set") {
            let form = self.library.form.as_mut().ok_or("the form is not open")?;
            if let Some(folder) = set["folder"].as_str() {
                form.folder = folder.into();
            }
            if let Some(url) = set["baseUrl"].as_str() {
                form.base_url = url.into();
            }
        } else if let Some(picked) = params["picked"].as_str() {
            self.project_folder_picked(chooser_model::simulated_outcome(picked));
        } else if asked("submit") {
            let form = self.library.form.as_ref().ok_or("the form is not open")?;
            if form.folder.trim().is_empty() {
                return Err(tr_lib(locale, K::WhyFolder).into());
            }
            self.submit_project(ctx);
        } else if let Some(select) = params.get("select") {
            self.select_project(select.as_str().map(str::to_owned));
        } else if asked("run") {
            let project = self.library.selected_project();
            let project = project.ok_or("no project is selected")?;
            if let Some(why) = self.blocked_text(project, locale) {
                return Err(why);
            }
            self.library.start_run(ctx);
        } else if asked("cancelRun") {
            if !self.library.running() {
                return Err("nothing is running".into());
            }
            self.library.stop_run(Stop::Cancel);
        } else if asked("report") {
            let run = self.library.run.clone().ok_or("nothing has run")?;
            let Phase::Finished {
                report: Some(report),
                ..
            } = run.phase
            else {
                return Err("the run has no report".into());
            };
            self.run_report(ctx, &run.project, report);
        } else if asked("reports") || asked("folder") || asked("remove") {
            let project = self.library.selected_project();
            let id = project.ok_or("no project is selected")?.id.clone();
            if asked("reports") {
                self.project_reports(ctx, &id);
            } else if asked("folder") {
                self.open_project_folder(ctx, &id);
            } else {
                self.ask_remove(id);
            }
        } else if asked("confirm") {
            if self.library.confirm.is_none() {
                return Err("nothing to confirm".into());
            }
            self.remove_project(ctx);
        } else if asked("cancel") {
            self.library.confirm = None;
        }
        Ok(())
    }

    /// The way to an engine from a place that needs one.
    pub(crate) fn engine_button(&mut self, ui: &mut Ui, locale: Locale, palette: &theme::Theme) {
        let Some(why) = self.engines.missing() else {
            let label = crate::engines_i18n::tr_eng(locale, EngKey::ManageEngines);
            let button = button(ui, label, false, None, palette);
            if button.clicked() {
                self.open_engines(ui.ctx(), false, button.has_focus());
            }
            return;
        };
        if why == EngKey::NeedsRestart {
            self.restart_button(ui, locale, palette);
            return;
        }
        let label = crate::engines_ui::engines_label(why);
        let label = crate::engines_i18n::tr_eng(locale, label);
        let button = button(ui, label, true, None, palette);
        if button.clicked() {
            self.open_engines(
                ui.ctx(),
                crate::engines_ui::needs_install(why),
                button.has_focus(),
            );
        }
    }
}
