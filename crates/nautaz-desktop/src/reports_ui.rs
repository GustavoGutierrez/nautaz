//! Spec 057 (N09–N11): the «Informes» page and the `ui.reports` stdin hook.
//!
//! The list and the detail come from the JSON of each report, as plain text: nothing of a
//! report is laid out, followed or loaded here. Its full page only opens when the person
//! orders it, in the system's browser.

use crate::engines_ui::{facts, small};
use crate::i18n::Locale;
use crate::library_i18n::{LibKey as K, tr_lib, tr_lib_n};
use crate::library_model::{Detail, Filters, Line, Period, Report, ResultKind, Tone};
use crate::library_port::LibraryRequest;
use crate::library_ui::{
    Focus, Page, Row, Work, body, button, list_row, title, tone_color, tone_line,
};
use crate::prefs_ui::subheading;
use crate::{FAMILY_REGULAR, FAMILY_SEMIBOLD, Viewer, family, fill};
use eframe::egui::{self, RichText, Ui, vec2};
use nautaz_protocol::{Response as Reply, respond};
use nautaz_theme as theme;
use serde_json::{Value, json};
use std::time::Instant;

impl Viewer {
    pub(crate) fn reports_page(&mut self, ui: &mut Ui, locale: Locale, palette: &theme::Theme) {
        self.page_header(ui, K::Reports, locale, palette, |viewer, ui| {
            let refresh = button(ui, tr_lib(locale, K::Refresh), false, None, palette);
            viewer.library.take_focus(Focus::Main, &refresh);
            if refresh.clicked() {
                viewer.refresh_reports(ui.ctx());
            }
        });
        self.page_messages(ui, locale, palette);
        self.report_filters(ui, locale, palette);
        let muted = fill(palette.text_muted);
        let empty = match &self.library.reports {
            None => {
                small(ui, tr_lib(locale, K::Loading), muted);
                return;
            }
            Some(Err(failure)) => {
                tone_line(ui, Tone::Warning, &failure.words(locale), palette);
                small(ui, &failure.detail(), muted);
                return;
            }
            Some(Ok(reports)) => reports.list.is_empty(),
        };
        let selected = self.library.report.is_some();
        if empty && !selected {
            self.no_reports(ui, locale, palette);
            return;
        }
        self.panes(
            ui,
            locale,
            palette,
            selected,
            |viewer, ui| viewer.report_list(ui, locale, palette),
            |viewer, ui| viewer.report_detail(ui, locale, palette),
        );
    }

    fn refresh_reports(&mut self, ctx: &egui::Context) {
        self.library.clear_messages();
        self.library.read_reports(ctx);
        if let Some(id) = self.library.report.clone() {
            self.library.show_report(ctx, id);
        }
    }

    fn filter_reports(&mut self, ctx: &egui::Context, filters: Filters) {
        if filters != self.library.filters {
            self.library.filters = filters;
            self.library.clear_messages();
            self.library.report = None;
            self.library.read_reports(ctx);
        }
    }

    fn report_filters(&mut self, ui: &mut Ui, locale: Locale, palette: &theme::Theme) {
        let mut filters = self.library.filters.clone();
        let project_name = match &filters.project {
            None => tr_lib(locale, K::AllProjects).to_owned(),
            Some(id) => self
                .library
                .project_list()
                .iter()
                .find(|project| project.id == *id)
                .map_or_else(|| id.clone(), |project| project.name.clone()),
        };
        let result_name = |result: Option<ResultKind>| {
            tr_lib(locale, result.map_or(K::AllResults, ResultKind::key))
        };
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().interact_size.y = 28.0;
            // A combo box neither wraps nor keeps to its width: each gets a box of its own.
            let width = ((ui.available_width() - 20.0) / 3.0).min(200.0);
            let boxed = vec2(width, 28.0);
            let named = |response: egui::Response, key: K, value: &str| {
                let name = format!("{}: {value}", tr_lib(locale, key));
                response.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::WidgetType::ComboBox, true, &name)
                });
                response.on_hover_text(name.clone());
            };
            let combo = ui
                .allocate_ui(boxed, |ui| {
                    egui::ComboBox::from_id_salt("reports-project")
                        .width(width)
                        .truncate()
                        .selected_text(&project_name)
                        .show_ui(ui, |ui| {
                            let all = tr_lib(locale, K::AllProjects);
                            ui.selectable_value(&mut filters.project, None, all);
                            for project in self.library.project_list() {
                                let id = Some(project.id.clone());
                                ui.selectable_value(&mut filters.project, id, &project.name);
                            }
                        })
                })
                .inner;
            named(combo.response, K::FilterProject, &project_name);
            let shown = result_name(filters.result);
            let combo = ui
                .allocate_ui(boxed, |ui| {
                    egui::ComboBox::from_id_salt("reports-result")
                        .width(width)
                        .truncate()
                        .selected_text(shown)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut filters.result, None, result_name(None));
                            for result in ResultKind::ALL.map(Some) {
                                ui.selectable_value(
                                    &mut filters.result,
                                    result,
                                    result_name(result),
                                );
                            }
                        })
                })
                .inner;
            named(combo.response, K::FilterResult, shown);
            let shown = tr_lib(locale, filters.period.key());
            let combo = ui
                .allocate_ui(boxed, |ui| {
                    egui::ComboBox::from_id_salt("reports-date")
                        .width(width)
                        .truncate()
                        .selected_text(shown)
                        .show_ui(ui, |ui| {
                            for period in Period::ALL {
                                let name = tr_lib(locale, period.key());
                                ui.selectable_value(&mut filters.period, period, name);
                            }
                        })
                })
                .inner;
            named(combo.response, K::FilterDate, shown);
            if filters.any()
                && button(ui, tr_lib(locale, K::ClearFilters), false, None, palette).clicked()
            {
                filters = Filters::default();
            }
        });
        ui.add_space(8.0);
        let ctx = ui.ctx().clone();
        self.filter_reports(&ctx, filters);
    }

    /// Where reports could not be read, and whether the list has all of them.
    fn report_notes(&self, ui: &mut Ui, locale: Locale, palette: &theme::Theme) {
        let Some(Ok(reports)) = &self.library.reports else {
            return;
        };
        for note in reports.source_notes(locale) {
            tone_line(ui, Tone::Warning, &note, palette);
        }
        if reports.cut {
            tone_line(ui, Tone::Warning, tr_lib(locale, K::ListCut), palette);
        }
    }

    fn no_reports(&mut self, ui: &mut Ui, locale: Locale, palette: &theme::Theme) {
        ui.add_space(16.0);
        ui.scope(|ui| {
            ui.set_max_width(560.0);
            self.report_notes(ui, locale, palette);
            if self.library.filters.any() {
                let heading = tr_lib(locale, K::ReportsFilteredTitle);
                title(ui, heading, 16.0, palette);
                return;
            }
            title(ui, tr_lib(locale, K::ReportsEmptyTitle), 16.0, palette);
            ui.add_space(4.0);
            body(ui, tr_lib(locale, K::ReportsEmptyBody), palette);
            ui.add_space(12.0);
            if button(ui, tr_lib(locale, K::ProjectsOpen), true, None, palette).clicked() {
                self.open_page(Page::Projects);
            }
        });
    }

    fn report_list(&mut self, ui: &mut Ui, locale: Locale, palette: &theme::Theme) {
        self.report_notes(ui, locale, palette);
        let Some(Ok(reports)) = &self.library.reports else {
            return;
        };
        let mut chosen = None;
        for report in &reports.list {
            let (state, tone) = report.status();
            let mut line = report.line(locale, self.clock_offset);
            if report.evidence && report.project.is_some() {
                line = format!("{} · {line}", tr_lib(locale, K::EvidenceShort));
            }
            let row = Row {
                selected: self.library.report.as_ref() == Some(&report.id),
                tone,
                title: &report.title(locale),
                state: tr_lib(locale, state),
                line: &line,
            };
            if list_row(ui, &row, palette).clicked() {
                chosen = Some(report.id.clone());
            }
        }
        if let Some(id) = chosen {
            self.library.clear_messages();
            self.library.show_report(&ui.ctx().clone(), id);
        }
    }

    fn report_detail(&mut self, ui: &mut Ui, locale: Locale, palette: &theme::Theme) {
        let muted = fill(palette.text_muted);
        let Some(id) = self.library.report.clone() else {
            small(ui, tr_lib(locale, K::PickReport), muted);
            small(ui, tr_lib(locale, K::ReportsIntro), muted);
            return;
        };
        let detail = self
            .library
            .detail
            .clone()
            .filter(|(shown, _)| *shown == id)
            .map(|(_, detail)| detail);
        if let Some(Err(failure)) = &detail {
            tone_line(ui, Tone::Warning, &failure.words(locale), palette);
            small(ui, &failure.detail(), muted);
            return;
        }
        let Some(report) = self.library.selected_report().cloned() else {
            small(ui, tr_lib(locale, K::Loading), muted);
            return;
        };
        let (state, tone) = report.status();
        title(ui, &report.title(locale), 18.0, palette);
        tone_line(ui, tone, tr_lib(locale, state), palette);
        if let Some(hint) = report.hint() {
            small(ui, tr_lib(locale, hint), muted);
        }
        ui.add_space(8.0);
        let why = self.open_blocked(&report);
        let why = why.map(|key| tr_lib(locale, key));
        let label = tr_lib(locale, K::OpenReport);
        if button(ui, label, true, why, palette).clicked() {
            self.open_report(&ui.ctx().clone(), &id);
        }
        let hint = why.unwrap_or(tr_lib(locale, K::OpenReportHint));
        small(ui, hint, muted);
        ui.add_space(12.0);
        facts(ui, &report.facts(locale, self.clock_offset), palette);
        let Some(Ok((_, detail))) = &detail else {
            return;
        };
        let Detail {
            cells,
            failures,
            steps,
            cut,
        } = detail;
        for (key, lines) in [
            (K::Failures, failures),
            (K::Cells, cells),
            (K::Steps, steps),
        ] {
            if !lines.is_empty() {
                subheading(ui, tr_lib(locale, key), palette);
                for line in lines {
                    detail_line(ui, line, locale, palette);
                }
            }
        }
        if *cut {
            ui.add_space(8.0);
            tone_line(ui, Tone::Warning, tr_lib(locale, K::MoreCut), palette);
        }
    }

    fn open_blocked(&self, report: &Report) -> Option<K> {
        if !report.html {
            Some(K::WhyNoPage)
        } else {
            self.library.busy().then_some(K::WhyBusy)
        }
    }

    fn open_report(&mut self, ctx: &egui::Context, id: &str) {
        let request = LibraryRequest::OpenReport {
            report: id.to_owned(),
        };
        self.library.spawn(ctx, Work::OpenReport, request);
    }

    // -----------------------------------------------------------------------------------
    // Test hook.

    fn reports_report(&self, locale: Locale) -> Value {
        let library = &self.library;
        let mut out = self.messages_report(locale);
        let row = |report: &Report| {
            json!({
                "id": report.id,
                "title": report.title(locale),
                "name": report.name,
                "state": report.state,
                "status": tr_lib(locale, report.status().0),
                "line": report.line(locale, self.clock_offset),
                "engine": report.engine,
                "html": report.html,
            })
        };
        if let Some(Ok(reports)) = &library.reports {
            out["reports"] = reports.list.iter().map(row).collect();
            out["truncated"] = json!(reports.cut);
            out["notes"] = json!(reports.source_notes(locale));
        }
        out["filters"] = json!({
            "project": library.filters.project,
            "result": library.filters.result.map(ResultKind::id),
            "date": library.filters.period.id(),
        });
        out["selected"] = json!(library.report);
        let lines = |lines: &[Line]| {
            lines
                .iter()
                .map(|line| json!({"title": line.title, "note": line.note}))
                .collect::<Vec<_>>()
        };
        out["detail"] = match &library.detail {
            Some((id, Ok((report, detail)))) if library.report.as_ref() == Some(id) => json!({
                "facts": report.facts(locale, self.clock_offset),
                "cells": lines(&detail.cells),
                "failures": lines(&detail.failures),
                "steps": lines(&detail.steps),
                "truncated": detail.cut,
            }),
            Some((id, Err(failure))) if library.report.as_ref() == Some(id) => {
                json!({"code": failure.code, "text": tr_lib_n(locale, failure.key(), "")})
            }
            _ => Value::Null,
        };
        out
    }

    /// Desktop-only stdin hook (tests and demos; not protocol).
    /// `{"method":"ui.reports","params":{...}}` with at most one of:
    /// - `open: true` shows the page, `back: true` is Esc, `refresh: true` reads again;
    /// - `filter: {project?: id|null, result?: "passed|…"|null, date?: "all|day|week|month"}`;
    /// - `select: id|null`; `openReport: true` hands its page to the system's browser.
    ///
    /// Without params it reports: poll until `loaded` is `true` and `busy` is `false`.
    pub(crate) fn ui_reports_command(
        &mut self,
        ctx: &egui::Context,
        line: &[u8],
        start: Instant,
    ) -> Option<Reply> {
        let value: Value = serde_json::from_slice(line).ok()?;
        if value.get("method")?.as_str()? != "ui.reports" {
            return None;
        }
        let id = value["id"].as_str().unwrap_or("invalid").to_owned();
        let params = value.get("params").cloned().unwrap_or_default();
        let locale = self.prefs.locale();
        let result = self
            .reports_hook(ctx, &params, locale)
            .map(|()| self.reports_report(locale));
        Some(respond(id, start, result))
    }

    fn reports_hook(
        &mut self,
        ctx: &egui::Context,
        params: &Value,
        locale: Locale,
    ) -> Result<(), String> {
        let asked = |name: &str| params[name] == true;
        if asked("open") {
            self.open_page(Page::Reports);
        } else if asked("back") {
            self.page_back();
        } else if asked("refresh") {
            self.refresh_reports(ctx);
        } else if let Some(wanted) = params.get("filter") {
            let mut filters = self.library.filters.clone();
            if let Some(project) = wanted.get("project") {
                filters.project = project.as_str().map(str::to_owned);
            }
            if let Some(result) = wanted.get("result") {
                filters.result = result.as_str().map(|_| ResultKind::parse(result));
            }
            if let Some(date) = wanted.get("date") {
                let period = Period::ALL.into_iter().find(|period| date == period.id());
                filters.period = period.ok_or("filter.date is not a period")?;
            }
            self.filter_reports(ctx, filters);
        } else if let Some(select) = params.get("select") {
            self.library.clear_messages();
            match select.as_str() {
                Some(id) => self.library.show_report(ctx, id.to_owned()),
                None => self.library.report = None,
            }
        } else if asked("openReport") {
            let report = self.library.selected_report();
            let report = report.ok_or("no report is selected")?;
            if let Some(why) = self.open_blocked(report) {
                return Err(tr_lib(locale, why).into());
            }
            let id = report.id.clone();
            self.open_report(ctx, &id);
        }
        Ok(())
    }
}

/// What ran, how it went and, below, why.
fn detail_line(ui: &mut Ui, line: &Line, locale: Locale, palette: &theme::Theme) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().interact_size.y = 18.0;
        let (rect, _) = ui.allocate_exact_size(vec2(18.0, 18.0), egui::Sense::hover());
        crate::library_ui::paint_tone(ui.painter(), rect.center(), line.tone, palette);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.horizontal_wrapped(|ui| {
                let name = RichText::new(&line.title).size(13.0);
                let name = name.family(family(FAMILY_REGULAR));
                ui.add(egui::Label::new(name.color(fill(palette.text))).wrap());
                if let Some(state) = line.state {
                    let state = RichText::new(tr_lib(locale, state)).size(12.0);
                    let state = state.family(family(FAMILY_SEMIBOLD));
                    ui.label(state.color(tone_color(line.tone, palette)));
                }
            });
            if let Some(note) = &line.note {
                small(ui, note, fill(palette.text_muted));
            }
        });
    });
    ui.add_space(4.0);
}
