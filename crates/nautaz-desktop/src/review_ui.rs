//! Spec 043: the inspector's «Accesibilidad» tab (on-demand `audit` of the selected space,
//! findings with filters and coverage, Canopy highlight of a row, «Proponer comprobación»,
//! «Abrir evidencia»), the review simulations (R05) and the «Comparar» tab (`canopy
//! compare`, R03). Every action is the engine's own command run as a task with
//! `source:"ui"`, the path an agent uses; the pure parts live in `review_model.rs`.

use crate::i18n::{Key, Locale, tr};
use crate::review_i18n::{ReviewKey as R, tr_review, tr_review_n, value_label};
use crate::review_model::{
    self as model, AuditView, CheckOutcome, CompareInputs, CompareRead, CompareView, StatusFilter,
};
use crate::shell::{Icon, SpaceView, tool_button};
use crate::{FAMILY_REGULAR, FAMILY_SEMIBOLD, Viewer, family, fill};
use eframe::egui::{self, FontFamily, Margin, RichText, Stroke, Ui, vec2};
use nautaz_protocol::{Command, CommandError, Response, SimulationKind};
use nautaz_theme as theme;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::time::Instant;

/// What a review task was for (how its result is read).
#[derive(Debug, Clone)]
pub(crate) enum Purpose {
    Audit,
    Highlight,
    Check(String),
    Evidence { dry_run: bool },
    Simulate,
    Compare(Box<CompareInputs>),
}

impl Purpose {
    pub(crate) fn method(&self) -> &'static str {
        match self {
            Purpose::Audit => "ui.review.audit",
            Purpose::Highlight => "ui.review.highlight",
            Purpose::Check(_) => "ui.review.check",
            Purpose::Evidence { .. } => "ui.review.evidence",
            Purpose::Simulate => "ui.review.simulate",
            Purpose::Compare(_) => "ui.review.compare",
        }
    }
    /// `canopy compare` reads several spaces: it runs on the global lane.
    pub(crate) fn global(&self) -> bool {
        matches!(self, Purpose::Compare(_))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum CheckState {
    Running,
    Done(CheckOutcome),
}

/// Window state of the review tabs (the audits and comparisons are the engine's).
#[derive(Debug, Default)]
pub(crate) struct ReviewUi {
    pub audits: HashMap<String, AuditView>,
    pub audit_errors: HashMap<String, String>,
    pub auditing: HashSet<String>,
    pub status: StatusFilter,
    pub rule: Option<String>,
    pub text: String,
    /// Finding id of the selected row.
    pub selected: Option<String>,
    /// Finding id whose proposed check is shown.
    pub proposed: Option<String>,
    pub checks: HashMap<String, CheckState>,
    /// Last highlight / evidence message under the toolbar.
    pub notice: Option<String>,
    /// Path the last «Abrir evidencia» opened (or would open, `dryRun`).
    pub evidence: Option<String>,
    pub sim_busy: usize,
    pub sim_error: Option<String>,
    pub compare: CompareInputs,
    pub compare_view: Option<CompareView>,
    pub compare_spaces: Vec<String>,
    pub compare_error: Option<String>,
    pub comparing: bool,
    pub compare_check: Option<Value>,
}

/// What the `ui.review` hook does with the engine.
pub(crate) enum ReviewHook {
    Reply(Response),
    Run(String, Box<Command>, Purpose, String),
}

fn small(ui: &mut Ui, text: &str, color: egui::Color32) {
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

fn status_key(status: &str) -> R {
    match status {
        "fail" => R::StatusFail,
        "review" => R::StatusReview,
        "unsupported" => R::StatusUnsupported,
        "pass" => R::StatusPass,
        _ => R::StatusAll,
    }
}

fn filter_key(filter: StatusFilter) -> R {
    match filter {
        StatusFilter::All => R::StatusAll,
        StatusFilter::Fail => R::StatusFail,
        StatusFilter::Review => R::StatusReview,
        StatusFilter::Unsupported => R::StatusUnsupported,
        StatusFilter::Pass => R::StatusPass,
    }
}

fn severity_text(locale: Locale, severity: &str) -> String {
    match severity {
        "serious" => tr_review(locale, R::SeveritySerious).to_owned(),
        "moderate" => tr_review(locale, R::SeverityModerate).to_owned(),
        other => other.to_owned(),
    }
}

fn sim_key(field: &str) -> R {
    match field {
        "colorScheme" => R::SimColorScheme,
        "reducedMotion" => R::SimReducedMotion,
        "forcedColors" => R::SimForcedColors,
        "contrast" => R::SimContrast,
        "reducedTransparency" => R::SimReducedTransparency,
        _ => R::SimVision,
    }
}

fn kind_key(kind: SimulationKind) -> R {
    match kind {
        SimulationKind::SitePreference => R::SimSitePreference,
        SimulationKind::Rendering => R::SimRendering,
    }
}

fn compare_state(locale: Locale, column: &model::CompareColumn) -> String {
    match column.status.as_str() {
        "ok" => tr_review(locale, R::StateOk).to_owned(),
        "notFound" => tr_review(locale, R::StateNotFound).to_owned(),
        "ambiguous" => tr_review_n(
            locale,
            R::StateAmbiguous,
            column.total.unwrap_or(column.matches.len() as u64),
        ),
        _ => tr_review(locale, R::StateError).to_owned(),
    }
}

/// Status chip: a filled dot (fail/review) or an outline (others) plus the word, so the
/// state never rests on color alone.
fn status_chip(ui: &mut Ui, locale: Locale, status: &str, palette: &theme::Theme) {
    let color = match status {
        "fail" => palette.danger,
        "review" => palette.warning,
        "pass" => palette.action,
        _ => palette.text_muted,
    };
    let (rect, _) = ui.allocate_exact_size(vec2(10.0, 16.0), egui::Sense::hover());
    let center = rect.center();
    if matches!(status, "fail" | "review") {
        ui.painter().circle_filled(center, 4.0, fill(color));
    } else {
        ui.painter()
            .circle_stroke(center, 3.5, Stroke::new(1.5_f32, fill(color)));
    }
    ui.label(
        RichText::new(tr_review(locale, status_key(status)))
            .size(12.0)
            .family(family(FAMILY_SEMIBOLD))
            .color(fill(palette.text)),
    );
}

impl Viewer {
    pub(crate) fn submit_review(&mut self, space: String, command: Command, purpose: Purpose) {
        self.mark_review_busy(&space, &purpose);
        self.submit_ui(crate::commands::UiJob::Review {
            space,
            command: Box::new(command),
            purpose,
            reply: None,
        });
    }

    fn mark_review_busy(&mut self, space: &str, purpose: &Purpose) {
        let data = &mut self.review;
        match purpose {
            Purpose::Audit => {
                data.auditing.insert(space.to_owned());
                data.audit_errors.remove(space);
            }
            Purpose::Check(id) => {
                data.checks.insert(id.clone(), CheckState::Running);
            }
            Purpose::Simulate => data.sim_busy += 1,
            Purpose::Compare(_) => {
                data.comparing = true;
                data.compare_error = None;
            }
            Purpose::Highlight | Purpose::Evidence { .. } => {}
        }
    }

    pub(crate) fn finish_review(
        &mut self,
        space: String,
        purpose: Purpose,
        reply: Option<String>,
        result: Result<Value, CommandError>,
        took_ms: f64,
    ) {
        let locale = self.prefs.locale();
        let data = &mut self.review;
        let mut result = result;
        match &purpose {
            Purpose::Audit => {
                data.auditing.remove(&space);
                match &result {
                    Ok(report) => {
                        let view = model::parse_audit(report);
                        // A new audit keeps the selection only if the finding is still there.
                        if data
                            .selected
                            .as_ref()
                            .is_some_and(|id| !view.rows.iter().any(|r| &r.finding_id == id))
                        {
                            data.selected = None;
                            data.proposed = None;
                        }
                        data.checks.clear();
                        data.audits.insert(space.clone(), view);
                    }
                    Err(error) => {
                        data.audit_errors
                            .insert(space.clone(), error.message.clone());
                    }
                }
            }
            Purpose::Highlight => {
                data.notice = result
                    .as_ref()
                    .err()
                    .map(|e| tr_review_n(locale, R::AuditError, &e.message));
            }
            Purpose::Check(id) => {
                data.checks
                    .insert(id.clone(), CheckState::Done(model::check_outcome(&result)));
            }
            Purpose::Evidence { dry_run } => match &result {
                Ok(export) => match model::evidence_path(export) {
                    Some(path) => {
                        data.notice = Some(tr_review_n(locale, R::EvidenceOpened, &path));
                        data.evidence = Some(path.clone());
                        if !dry_run {
                            let argv = crate::artifacts_model::open_folder_argv(&path);
                            let args: Vec<&str> = argv[1..].iter().map(String::as_str).collect();
                            if let Err(error) = crate::about_ui::spawn_detached(&argv[0], &args) {
                                data.notice = Some(error.to_string());
                            }
                        }
                        if let Ok(value) = result.as_mut() {
                            value["opened"] = json!(path);
                            value["dryRun"] = json!(dry_run);
                        }
                    }
                    None => data.notice = Some(tr_review(locale, R::EvidenceNone).to_owned()),
                },
                Err(error) if error.code == "NO_EVIDENCE" => {
                    data.notice = Some(tr_review(locale, R::EvidenceNone).to_owned());
                }
                Err(error) => data.notice = Some(error.message.clone()),
            },
            Purpose::Simulate => {
                data.sim_busy = data.sim_busy.saturating_sub(1);
                data.sim_error = result.as_ref().err().map(|e| e.message.clone());
            }
            Purpose::Compare(inputs) => {
                data.comparing = false;
                match &result {
                    Ok(report) => {
                        let view = model::parse_compare(report);
                        data.compare_check = if inputs.read == CompareRead::Style {
                            model::compare_style_check(inputs, &view)
                        } else {
                            None
                        };
                        data.compare_view = Some(view);
                    }
                    Err(error) => data.compare_error = Some(error.message.clone()),
                }
            }
        }
        match reply {
            Some(id) => {
                let section = self.review_report(Some(&space));
                let result = match result {
                    Ok(mut value) => {
                        if let Some(object) = value.as_object_mut() {
                            object.insert("section".into(), section);
                        } else {
                            value = json!({"value": value, "section": section});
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
                    eprintln!("nautaz desktop: review: {}", error.code);
                }
            }
        }
    }

    /// The emulation state of `space` (simulations), from its surface.
    fn space_emulation(&self, space: &str) -> nautaz_protocol::EmulationState {
        self.engine_view
            .surfaces
            .iter()
            .find_map(|s| {
                let surface = s.lock().unwrap();
                (surface.state().id == space).then(|| surface.state().emulation.clone())
            })
            .unwrap_or_default()
    }

    /// Spaces «Comparar» reads: the selected space's group, else the open ones.
    fn compare_targets(&self, space: &str) -> Vec<String> {
        let open: Vec<String> = self
            .engine_view
            .surfaces
            .iter()
            .map(|s| s.lock().unwrap().state().id.clone())
            .collect();
        let group: Option<Vec<String>> = self
            .groups
            .current
            .iter()
            .find(|g| g.members.iter().any(|m| m.space == space))
            .map(|g| g.members.iter().map(|m| m.space.clone()).collect());
        model::compare_spaces(space, group.as_deref(), &open)
    }

    fn start_compare(&mut self, space: &str) -> Result<(Command, Purpose), String> {
        let spaces = self.compare_targets(space);
        let locale = self.prefs.locale();
        if spaces.len() < 2 {
            return Err(tr_review(locale, R::CompareNeedSpaces).to_owned());
        }
        let query = model::compare_query(&spaces, &self.review.compare)
            .map_err(|e| tr_review_n(locale, R::CompareInvalid, e))?;
        self.review.compare_spaces = spaces;
        Ok((
            Command::Canopy(Box::new(query)),
            Purpose::Compare(Box::new(self.review.compare.clone())),
        ))
    }

    fn row_by_id(&self, space: &str, id: &str) -> Option<model::AuditRow> {
        self.review
            .audits
            .get(space)?
            .rows
            .iter()
            .find(|r| r.finding_id == id)
            .cloned()
    }

    /// What the tabs show, for the `ui.review` hook (presentation only).
    pub(crate) fn review_report(&self, space: Option<&str>) -> Value {
        let data = &self.review;
        let locale = self.prefs.locale();
        let audit = space.and_then(|s| data.audits.get(s)).map(|view| {
            let visible = model::visible_rows(
                &view.rows,
                data.status,
                data.rule.as_deref(),
                &data.text,
            );
            json!({
                "viewport": view.viewport,
                "counts": {"fail": view.counts[0], "review": view.counts[1],
                           "unsupported": view.counts[2], "pass": view.counts[3]},
                "rows": view.rows.iter().map(|r| json!({
                    "findingId": r.finding_id, "rule": r.rule_id, "wcag": r.wcag,
                    "status": r.status, "severity": r.severity, "locator": r.locator,
                    "summary": r.summary, "highlightable": model::highlight_command("x", r).is_some(),
                    "check": r.check,
                })).collect::<Vec<_>>(),
                "visible": visible.iter().map(|&i| view.rows[i].finding_id.clone()).collect::<Vec<_>>(),
                "coverage": {"scanned": view.scanned, "uncovered": view.uncovered,
                             "partial": view.partial, "notes": view.notes},
                "truncated": view.truncated,
                "navigationId": view.navigation_id,
            })
        });
        let simulations: Vec<Value> = space
            .map(|s| {
                model::simulation_rows(&self.space_emulation(s))
                    .into_iter()
                    .map(|row| {
                        json!({
                            "field": row.field,
                            "kind": match row.kind {
                                SimulationKind::SitePreference => "sitePreference",
                                SimulationKind::Rendering => "rendering",
                            },
                            "kindText": tr_review(locale, kind_key(row.kind)),
                            "value": row.value,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let checks: serde_json::Map<String, Value> = data
            .checks
            .iter()
            .map(|(id, state)| {
                let value = match state {
                    CheckState::Running => json!("running"),
                    CheckState::Done(CheckOutcome::Passes) => json!("passes"),
                    CheckState::Done(CheckOutcome::Fails(m)) => json!({"fails": m}),
                    CheckState::Done(CheckOutcome::Error { code, .. }) => json!({"error": code}),
                };
                (id.clone(), value)
            })
            .collect();
        let compare = data.compare_view.as_ref().map(|view| {
            json!({
                "read": view.read,
                "spaces": view.columns.iter().map(|c| json!({
                    "space": c.space, "status": c.status, "state": compare_state(locale, c),
                    "total": c.total, "matches": c.matches, "viewport": c.viewport,
                })).collect::<Vec<_>>(),
                "differences": view.differences.iter().map(|d| json!({"field": d.field, "values": d.values})).collect::<Vec<_>>(),
                "same": view.same,
                "proposedCheck": data.compare_check,
            })
        });
        json!({
            "space": space,
            "tab": self.view.inspector.tab.as_str(),
            "inspectorOpen": self.view.inspector.open,
            "auditing": space.is_some_and(|s| data.auditing.contains(s)),
            "auditError": space.and_then(|s| data.audit_errors.get(s)),
            "audit": audit,
            "disclaimer": tr_review(locale, R::Disclaimer),
            "filters": {"status": data.status.as_str(), "rule": data.rule, "text": data.text},
            "selected": data.selected,
            "proposed": data.proposed,
            "checks": checks,
            "notice": data.notice,
            "evidence": data.evidence,
            "simulations": simulations,
            "simError": data.sim_error,
            "compare": compare,
            "compareSpaces": data.compare_spaces,
            "compareError": data.compare_error,
        })
    }

    /// Stdin hook `ui.review` (tests): `{}` reports; `{tab}`; `{audit:true}`;
    /// `{filter:{status?,rule?,text?}}`; `{select:findingId}` (highlights);
    /// `{propose:findingId}`; `{runCheck:findingId}`; `{openEvidence:true, dryRun?}`;
    /// `{simulate:{field, value|null}}`; `{compare:{read, selector, properties, from, to,
    /// axis, mode, tolerance}}`. `space` defaults to the selected space.
    pub(crate) fn ui_review_command(&mut self, line: &[u8], start: Instant) -> Option<ReviewHook> {
        let value: Value = serde_json::from_slice(line).ok()?;
        if value.get("method")?.as_str()? != "ui.review" {
            return None;
        }
        let id = value
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or("invalid")
            .to_owned();
        let params = value.get("params").cloned().unwrap_or_default();
        self.flush_free();
        self.refresh_groups();
        let space = params
            .get("space")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .or_else(|| self.view.selected.clone());
        let reply = |this: &Viewer, id: String, result: Result<Value, CommandError>| {
            let section = this.review_report(space.as_deref());
            let result = result.map(|mut v| {
                v["section"] = section;
                v
            });
            Some(ReviewHook::Reply(nautaz_protocol::respond(
                id, start, result,
            )))
        };
        let invalid = |message: &str| Err(CommandError::invalid_argument(message.to_owned()));
        if let Some(tab) = params.get("tab").and_then(Value::as_str) {
            let Some(tab) = crate::inspector_model::InspectorTab::parse(tab) else {
                return reply(self, id, invalid("unknown tab"));
            };
            if let Some(space) = &space {
                self.view.selected = Some(space.clone());
            }
            self.set_inspector(true, Some(tab));
        }
        if let Some(filter) = params.get("filter") {
            if let Some(status) = filter.get("status").and_then(Value::as_str) {
                match StatusFilter::parse(status) {
                    Some(status) => self.review.status = status,
                    None => return reply(self, id, invalid("unknown status filter")),
                }
            }
            if let Some(rule) = filter.get("rule") {
                self.review.rule = rule.as_str().map(str::to_owned);
            }
            if let Some(text) = filter.get("text").and_then(Value::as_str) {
                self.review.text = text.to_owned();
            }
        }
        let Some(space) = space.clone() else {
            return reply(self, id, Ok(json!({})));
        };
        let run = |this: &mut Viewer, command: Command, purpose: Purpose| {
            this.mark_review_busy(&space, &purpose);
            Some(ReviewHook::Run(
                space.clone(),
                Box::new(command),
                purpose,
                id.clone(),
            ))
        };
        if params.get("audit").and_then(Value::as_bool) == Some(true) {
            return run(self, model::audit_command(&space), Purpose::Audit);
        }
        if let Some(finding) = params.get("select").and_then(Value::as_str) {
            let Some(row) = self.row_by_id(&space, finding) else {
                return reply(self, id, invalid("no such finding in the last audit"));
            };
            self.review.selected = Some(finding.to_owned());
            return match model::highlight_command(&space, &row) {
                Some(command) => run(self, command, Purpose::Highlight),
                None => {
                    let locale = self.prefs.locale();
                    self.review.notice = Some(tr_review(locale, R::HighlightNone).to_owned());
                    reply(self, id.clone(), Ok(json!({"highlighted": false})))
                }
            };
        }
        if let Some(finding) = params.get("propose").and_then(Value::as_str) {
            let Some(row) = self.row_by_id(&space, finding) else {
                return reply(self, id, invalid("no such finding in the last audit"));
            };
            self.review.selected = Some(finding.to_owned());
            self.review.proposed = Some(finding.to_owned());
            return reply(self, id.clone(), Ok(json!({"check": row.check})));
        }
        if let Some(finding) = params.get("runCheck").and_then(Value::as_str) {
            let Some(check) = self.row_by_id(&space, finding).and_then(|r| r.check) else {
                return reply(self, id, invalid("this finding has no check"));
            };
            return match model::check_command(&space, &check) {
                Ok(command) => run(self, command, Purpose::Check(finding.to_owned())),
                Err(error) => reply(self, id.clone(), Err(error)),
            };
        }
        if params.get("openEvidence").and_then(Value::as_bool) == Some(true) {
            let dry_run = params.get("dryRun").and_then(Value::as_bool) == Some(true);
            return run(
                self,
                evidence_command(&space),
                Purpose::Evidence { dry_run },
            );
        }
        if let Some(simulate) = params.get("simulate") {
            let Some(field) = simulate.get("field").and_then(Value::as_str) else {
                return reply(self, id, invalid("simulate.field is required"));
            };
            if nautaz_protocol::simulation(field).is_none() {
                return reply(self, id, invalid("unknown simulation"));
            }
            let value = simulate.get("value").and_then(Value::as_str);
            return run(
                self,
                model::simulation_command(&space, field, value),
                Purpose::Simulate,
            );
        }
        if let Some(compare) = params.get("compare") {
            let inputs = &mut self.review.compare;
            let text = |key: &str| compare.get(key).and_then(Value::as_str).map(str::to_owned);
            inputs.read = match compare.get("read").and_then(Value::as_str) {
                Some("align") => CompareRead::Align,
                _ => CompareRead::Style,
            };
            if let Some(v) = text("selector") {
                inputs.selector = v;
            }
            if let Some(v) = compare.get("properties") {
                inputs.properties = match v {
                    Value::Array(list) => list
                        .iter()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join(", "),
                    other => other.as_str().unwrap_or_default().to_owned(),
                };
            }
            for (key, slot) in [
                ("from", &mut inputs.from),
                ("to", &mut inputs.to),
                ("axis", &mut inputs.axis),
                ("mode", &mut inputs.mode),
            ] {
                if let Some(v) = text(key) {
                    *slot = v;
                }
            }
            if let Some(v) = compare.get("tolerance") {
                inputs.tolerance = match v {
                    Value::String(s) => s.clone(),
                    other => other.to_string(),
                };
            }
            return match self.start_compare(&space) {
                Ok((command, purpose)) => run(self, command, purpose),
                Err(message) => {
                    self.review.compare_error = Some(message.clone());
                    reply(
                        self,
                        id.clone(),
                        Err(CommandError::invalid_argument(message)),
                    )
                }
            };
        }
        reply(self, id, Ok(json!({})))
    }

    // -----------------------------------------------------------------------------------
    // «Accesibilidad»

    pub(crate) fn accessibility_tab(
        &mut self,
        ui: &mut Ui,
        space: &SpaceView,
        locale: Locale,
        palette: &theme::Theme,
    ) {
        let auditing = self.review.auditing.contains(&space.id);
        let mut actions: Vec<(Command, Purpose)> = Vec::new();
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let label = if auditing {
                tr_review(locale, R::AuditRunning)
            } else {
                tr_review(locale, R::AuditRun)
            };
            if tool_button(
                ui,
                Some(Icon::Refresh),
                label,
                false,
                !auditing,
                tr_review(locale, R::AuditRunTooltip),
                palette,
                false,
            )
            .clicked()
                && !auditing
            {
                actions.push((model::audit_command(&space.id), Purpose::Audit));
            }
            if let Some(view) = self.review.audits.get(&space.id) {
                ui.add_space(6.0);
                small(
                    ui,
                    &tr_review_n(
                        locale,
                        R::ViewportOf,
                        model::viewport_label(&view.viewport, tr(locale, Key::ViewportsTouch)),
                    ),
                    fill(palette.text_muted),
                );
                ui.add_space(6.0);
                let counts = view.counts;
                // Passes are counted, not listed: they get a count, not a filter chip.
                for filter in &StatusFilter::ALL[..4] {
                    let filter = *filter;
                    let count = match filter {
                        StatusFilter::All => counts[0] + counts[1] + counts[2],
                        StatusFilter::Fail => counts[0],
                        StatusFilter::Review => counts[1],
                        StatusFilter::Unsupported => counts[2],
                        StatusFilter::Pass => counts[3],
                    };
                    let text = format!("{} · {count}", tr_review(locale, filter_key(filter)));
                    if tool_button(
                        ui,
                        None,
                        &text,
                        self.review.status == filter,
                        true,
                        &text,
                        palette,
                        false,
                    )
                    .clicked()
                    {
                        self.review.status = filter;
                    }
                }
                small(
                    ui,
                    &format!("{} · {}", tr_review(locale, R::StatusPass), counts[3]),
                    fill(palette.text_muted),
                );
                ui.add_space(6.0);
                let rules = view.rules.clone();
                let current = self
                    .review
                    .rule
                    .clone()
                    .unwrap_or_else(|| tr_review(locale, R::RuleAll).to_owned());
                egui::ComboBox::from_id_salt("review-rule")
                    .selected_text(current)
                    .width(150.0)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut self.review.rule,
                            None,
                            tr_review(locale, R::RuleAll),
                        );
                        for rule in rules {
                            let label = rule.clone();
                            ui.selectable_value(&mut self.review.rule, Some(rule), label);
                        }
                    });
                ui.add(
                    egui::TextEdit::singleline(&mut self.review.text)
                        .hint_text(tr_review(locale, R::FilterHint))
                        .desired_width(220.0),
                );
            }
        });
        small(
            ui,
            tr_review(locale, R::Disclaimer),
            fill(palette.text_muted),
        );
        if let Some(notice) = self.review.notice.clone() {
            small(ui, &notice, fill(palette.text));
        }
        let emulation = self.space_emulation(&space.id);
        egui::ScrollArea::vertical()
            .id_salt("review-findings")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                self.simulations_section(ui, &space.id, &emulation, locale, palette, &mut actions);
                ui.add_space(4.0);
                if let Some(error) = self.review.audit_errors.get(&space.id) {
                    small(
                        ui,
                        &tr_review_n(locale, R::AuditError, error),
                        fill(palette.danger),
                    );
                }
                let Some(view) = self.review.audits.get(&space.id).cloned() else {
                    small(
                        ui,
                        tr_review(locale, R::AuditEmpty),
                        fill(palette.text_muted),
                    );
                    self.view.inspector.shown_rows = 0;
                    return;
                };
                let mut coverage = vec![tr_review_n(locale, R::Scanned, view.scanned)];
                if view.uncovered > 0 {
                    coverage.push(tr_review_n(locale, R::Uncovered, view.uncovered));
                }
                if view.partial {
                    coverage.push(tr_review(locale, R::PartialCoverage).to_owned());
                }
                small(ui, &coverage.join(" · "), fill(palette.text_muted));
                if view.truncated {
                    small(
                        ui,
                        &tr_review_n(
                            locale,
                            R::Truncated,
                            view.eligible.saturating_sub(view.rows.len() as u64),
                        ),
                        fill(palette.text_muted),
                    );
                }
                let visible = model::visible_rows(
                    &view.rows,
                    self.review.status,
                    self.review.rule.as_deref(),
                    &self.review.text,
                );
                self.view.inspector.shown_rows = visible.len();
                if visible.is_empty() {
                    small(ui, tr_review(locale, R::NoRows), fill(palette.text_muted));
                }
                for index in visible {
                    let row = &view.rows[index];
                    self.finding_row(ui, &space.id, row, locale, palette, &mut actions);
                }
            });
        for (command, purpose) in actions {
            self.submit_review(space.id.clone(), command, purpose);
        }
    }

    fn finding_row(
        &mut self,
        ui: &mut Ui,
        space: &str,
        row: &model::AuditRow,
        locale: Locale,
        palette: &theme::Theme,
        actions: &mut Vec<(Command, Purpose)>,
    ) {
        let selected = self.review.selected.as_deref() == Some(row.finding_id.as_str());
        let frame = egui::Frame::new()
            .fill(fill(if selected {
                palette.surface_muted
            } else {
                palette.surface
            }))
            .stroke(Stroke::new(
                1.0_f32,
                fill(if selected {
                    palette.action
                } else {
                    palette.border
                }),
            ))
            .corner_radius(egui::CornerRadius::same(theme::RADIUS_CONTROL))
            .inner_margin(Margin::symmetric(8, 4));
        let response = frame
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    status_chip(ui, locale, &row.status, palette);
                    ui.label(
                        RichText::new(format!("{} · WCAG {}", row.rule_id, row.wcag))
                            .size(12.0)
                            .family(FontFamily::Monospace)
                            .color(fill(palette.text)),
                    );
                    small(
                        ui,
                        &severity_text(locale, &row.severity),
                        fill(palette.text_muted),
                    );
                    ui.label(
                        RichText::new(&row.locator)
                            .size(12.0)
                            .family(family(FAMILY_SEMIBOLD))
                            .color(fill(palette.text)),
                    );
                });
                small(ui, &row.summary, fill(palette.text));
                if !selected {
                    return;
                }
                for (key, value) in [
                    (R::DetailReason, &row.reason),
                    (R::DetailObserved, &row.observed),
                    (R::DetailExpected, &row.expected),
                ] {
                    if !value.is_empty() {
                        small(
                            ui,
                            &format!("{}: {value}", tr_review(locale, key)),
                            fill(palette.text_muted),
                        );
                    }
                }
                ui.horizontal_wrapped(|ui| {
                    let highlight = model::highlight_command(space, row);
                    let tip = if highlight.is_some() {
                        tr_review(locale, R::HighlightTooltip)
                    } else {
                        tr_review(locale, R::HighlightNone)
                    };
                    if tool_button(
                        ui,
                        Some(Icon::Eye),
                        tr_review(locale, R::Highlight),
                        false,
                        highlight.is_some(),
                        tip,
                        palette,
                        false,
                    )
                    .clicked()
                        && let Some(command) = highlight
                    {
                        actions.push((command, Purpose::Highlight));
                    }
                    let tip = if row.check.is_some() {
                        tr_review(locale, R::ProposeTooltip)
                    } else {
                        tr_review(locale, R::ProposeNone)
                    };
                    if tool_button(
                        ui,
                        None,
                        tr_review(locale, R::Propose),
                        self.review.proposed.as_deref() == Some(&row.finding_id),
                        row.check.is_some(),
                        tip,
                        palette,
                        false,
                    )
                    .clicked()
                        && row.check.is_some()
                    {
                        self.review.proposed = Some(row.finding_id.clone());
                    }
                    if tool_button(
                        ui,
                        None,
                        tr_review(locale, R::OpenEvidence),
                        false,
                        true,
                        tr_review(locale, R::OpenEvidenceTooltip),
                        palette,
                        false,
                    )
                    .clicked()
                    {
                        actions.push((
                            evidence_command(space),
                            Purpose::Evidence { dry_run: false },
                        ));
                    }
                });
                if self.review.proposed.as_deref() == Some(&row.finding_id)
                    && let Some(check) = &row.check
                {
                    let text = serde_json::to_string(check).unwrap_or_default();
                    egui::Frame::new()
                        .fill(fill(palette.background))
                        .inner_margin(Margin::same(6))
                        .show(ui, |ui| {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&text)
                                        .size(12.0)
                                        .family(FontFamily::Monospace)
                                        .color(fill(palette.text)),
                                )
                                .wrap(),
                            );
                        });
                    ui.horizontal_wrapped(|ui| {
                        if tool_button(
                            ui,
                            None,
                            tr_review(locale, R::CopyCheck),
                            false,
                            true,
                            tr_review(locale, R::CopyCheck),
                            palette,
                            false,
                        )
                        .clicked()
                        {
                            ui.ctx().copy_text(text.clone());
                        }
                        let running =
                            self.review.checks.get(&row.finding_id) == Some(&CheckState::Running);
                        if tool_button(
                            ui,
                            None,
                            tr_review(locale, R::RunCheck),
                            false,
                            !running,
                            tr_review(locale, R::ProposeTooltip),
                            palette,
                            false,
                        )
                        .clicked()
                            && !running
                            && let Ok(command) = model::check_command(space, check)
                        {
                            actions.push((command, Purpose::Check(row.finding_id.clone())));
                        }
                        let (text, color) = match self.review.checks.get(&row.finding_id) {
                            Some(CheckState::Running) => (
                                tr_review(locale, R::CheckRunning).to_owned(),
                                palette.text_muted,
                            ),
                            Some(CheckState::Done(CheckOutcome::Passes)) => {
                                (tr_review(locale, R::CheckPasses).to_owned(), palette.action)
                            }
                            Some(CheckState::Done(CheckOutcome::Fails(message))) => {
                                (tr_review_n(locale, R::CheckFails, message), palette.danger)
                            }
                            Some(CheckState::Done(CheckOutcome::Error { code, message })) => {
                                (format!("{code}: {message}"), palette.warning)
                            }
                            None => (String::new(), palette.text_muted),
                        };
                        if !text.is_empty() {
                            small(ui, &text, fill(color));
                        }
                    });
                }
            })
            .response;
        let response = response.interact(egui::Sense::click());
        response.widget_info(|| {
            egui::WidgetInfo::selected(
                egui::WidgetType::SelectableLabel,
                true,
                selected,
                format!("{} {}", row.rule_id, row.summary),
            )
        });
        if response.clicked() && !selected {
            self.review.selected = Some(row.finding_id.clone());
            match model::highlight_command(space, row) {
                Some(command) => actions.push((command, Purpose::Highlight)),
                None => self.review.notice = Some(tr_review(locale, R::HighlightNone).to_owned()),
            }
        }
        ui.add_space(2.0);
    }

    fn simulations_section(
        &mut self,
        ui: &mut Ui,
        space: &str,
        emulation: &nautaz_protocol::EmulationState,
        locale: Locale,
        palette: &theme::Theme,
        actions: &mut Vec<(Command, Purpose)>,
    ) {
        let rows = model::simulation_rows(emulation);
        let active = rows.iter().filter(|r| r.value.is_some()).count();
        let heading = if active > 0 {
            format!("{} · {active}", tr_review(locale, R::SimHeading))
        } else {
            tr_review(locale, R::SimHeading).to_owned()
        };
        egui::CollapsingHeader::new(
            RichText::new(heading)
                .size(13.0)
                .family(family(FAMILY_SEMIBOLD))
                .color(fill(palette.text)),
        )
        .id_salt("review-sims")
        .default_open(true)
        .show(ui, |ui| {
            small(ui, tr_review(locale, R::SimIntro), fill(palette.text_muted));
            if let Some(error) = &self.review.sim_error {
                small(ui, error, fill(palette.danger));
            }
            let busy = self.review.sim_busy > 0;
            egui::Grid::new("review-sims-grid")
                .num_columns(4)
                .spacing(vec2(10.0, 4.0))
                .show(ui, |ui| {
                    for row in rows {
                        ui.label(
                            RichText::new(tr_review(locale, sim_key(row.field)))
                                .size(12.0)
                                .family(family(FAMILY_SEMIBOLD))
                                .color(fill(palette.text)),
                        );
                        let current = row
                            .value
                            .as_deref()
                            .map(|v| value_label(locale, v).to_owned())
                            .unwrap_or_else(|| tr_review(locale, R::SimOff).to_owned());
                        let mut chosen: Option<Option<&str>> = None;
                        ui.add_enabled_ui(!busy, |ui| {
                            egui::ComboBox::from_id_salt(("review-sim", row.field))
                                .selected_text(current)
                                .width(160.0)
                                .show_ui(ui, |ui| {
                                    if ui
                                        .selectable_label(
                                            row.value.is_none(),
                                            tr_review(locale, R::SimOff),
                                        )
                                        .clicked()
                                    {
                                        chosen = Some(None);
                                    }
                                    for value in row.values {
                                        if ui
                                            .selectable_label(
                                                row.value.as_deref() == Some(*value),
                                                value_label(locale, value),
                                            )
                                            .clicked()
                                        {
                                            chosen = Some(Some(value));
                                        }
                                    }
                                });
                        });
                        if row.value.is_some() {
                            if tool_button(
                                ui,
                                Some(Icon::Close),
                                tr_review(locale, R::SimRemove),
                                false,
                                !busy,
                                tr_review(locale, R::SimRemove),
                                palette,
                                false,
                            )
                            .clicked()
                                && !busy
                            {
                                chosen = Some(None);
                            }
                        } else {
                            ui.label("");
                        }
                        let kind_color = match row.kind {
                            SimulationKind::Rendering => palette.warning,
                            SimulationKind::SitePreference => palette.text_muted,
                        };
                        small(ui, tr_review(locale, kind_key(row.kind)), fill(kind_color));
                        ui.end_row();
                        if let Some(value) = chosen
                            && value.map(str::to_owned) != row.value
                        {
                            actions.push((
                                model::simulation_command(space, row.field, value),
                                Purpose::Simulate,
                            ));
                        }
                    }
                });
        });
    }

    // -----------------------------------------------------------------------------------
    // «Comparar»

    pub(crate) fn compare_tab(
        &mut self,
        ui: &mut Ui,
        space: &SpaceView,
        locale: Locale,
        palette: &theme::Theme,
    ) {
        small(
            ui,
            tr_review(locale, R::CompareIntro),
            fill(palette.text_muted),
        );
        let targets = self.compare_targets(&space.id);
        let mut run = false;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            for (read, key) in [
                (CompareRead::Style, R::CompareStyle),
                (CompareRead::Align, R::CompareAlign),
            ] {
                if tool_button(
                    ui,
                    None,
                    tr_review(locale, key),
                    self.review.compare.read == read,
                    true,
                    tr_review(locale, key),
                    palette,
                    false,
                )
                .clicked()
                {
                    self.review.compare.read = read;
                }
            }
            ui.add_space(6.0);
            let inputs = &mut self.review.compare;
            let field = |ui: &mut Ui, label: &str, value: &mut String, width: f32| {
                small(ui, label, fill(palette.text_muted));
                ui.add(egui::TextEdit::singleline(value).desired_width(width));
            };
            match inputs.read {
                CompareRead::Style => {
                    field(
                        ui,
                        tr_review(locale, R::CompareSelector),
                        &mut inputs.selector,
                        140.0,
                    );
                    field(
                        ui,
                        tr_review(locale, R::CompareProperties),
                        &mut inputs.properties,
                        240.0,
                    );
                }
                CompareRead::Align => {
                    field(
                        ui,
                        tr_review(locale, R::CompareFrom),
                        &mut inputs.from,
                        110.0,
                    );
                    field(ui, tr_review(locale, R::CompareTo), &mut inputs.to, 110.0);
                    field(
                        ui,
                        tr_review(locale, R::CompareAxis),
                        &mut inputs.axis,
                        30.0,
                    );
                    field(
                        ui,
                        tr_review(locale, R::CompareMode),
                        &mut inputs.mode,
                        60.0,
                    );
                    field(
                        ui,
                        tr_review(locale, R::CompareTolerance),
                        &mut inputs.tolerance,
                        40.0,
                    );
                }
            }
            let enabled = targets.len() >= 2 && !self.review.comparing;
            let tip = if targets.len() < 2 {
                tr_review(locale, R::CompareNeedSpaces)
            } else {
                tr_review(locale, R::CompareRunTooltip)
            };
            if tool_button(
                ui,
                Some(Icon::Refresh),
                tr_review(locale, R::CompareRun),
                false,
                enabled,
                tip,
                palette,
                false,
            )
            .clicked()
                && enabled
            {
                run = true;
            }
            small(
                ui,
                &tr_review_n(locale, R::CompareSpaces, targets.len()),
                fill(palette.text_muted),
            );
        });
        if run {
            match self.start_compare(&space.id) {
                Ok((command, purpose)) => self.submit_review(space.id.clone(), command, purpose),
                Err(message) => self.review.compare_error = Some(message),
            }
        }
        if let Some(error) = &self.review.compare_error {
            small(ui, error, fill(palette.danger));
        }
        let Some(view) = self.review.compare_view.clone() else {
            small(
                ui,
                tr_review(locale, R::CompareEmpty),
                fill(palette.text_muted),
            );
            self.view.inspector.shown_rows = 0;
            return;
        };
        self.view.inspector.shown_rows = view.differences.len();
        egui::ScrollArea::both()
            .id_salt("review-compare")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                egui::Grid::new("review-compare-grid")
                    .num_columns(view.columns.len() + 1)
                    .striped(true)
                    .min_col_width(150.0)
                    .spacing(vec2(14.0, 4.0))
                    .show(ui, |ui| {
                        small(
                            ui,
                            tr_review(locale, R::CompareField),
                            fill(palette.text_muted),
                        );
                        for column in &view.columns {
                            ui.vertical(|ui| {
                                ui.label(
                                    RichText::new(crate::observe::short_id(&column.space))
                                        .size(12.0)
                                        .family(family(FAMILY_SEMIBOLD))
                                        .color(fill(palette.text)),
                                );
                                small(
                                    ui,
                                    &model::viewport_label(
                                        &column.viewport,
                                        tr(locale, Key::ViewportsTouch),
                                    ),
                                    fill(palette.text_muted),
                                );
                            });
                        }
                        ui.end_row();
                        small(
                            ui,
                            tr_review(locale, R::ColStatus),
                            fill(palette.text_muted),
                        );
                        for column in &view.columns {
                            let color = if column.status == "ok" {
                                palette.text
                            } else {
                                palette.danger
                            };
                            ui.vertical(|ui| {
                                small(ui, &compare_state(locale, column), fill(color));
                                if !column.matches.is_empty() {
                                    egui::CollapsingHeader::new(
                                        RichText::new(tr_review(locale, R::CompareMatches))
                                            .size(12.0),
                                    )
                                    .id_salt(("review-matches", &column.space))
                                    .show(ui, |ui| {
                                        for m in &column.matches {
                                            ui.label(
                                                RichText::new(m)
                                                    .size(12.0)
                                                    .family(FontFamily::Monospace),
                                            );
                                        }
                                    });
                                }
                                if let Some(note) = &column.note {
                                    small(ui, note, fill(palette.text_muted));
                                }
                            });
                        }
                        ui.end_row();
                        for row in &view.differences {
                            ui.label(
                                RichText::new(&row.field)
                                    .size(12.0)
                                    .family(FontFamily::Monospace)
                                    .color(fill(palette.text)),
                            );
                            let base = row.values.first().cloned().flatten();
                            for value in &row.values {
                                let differs = value.is_some() && *value != base;
                                ui.label(
                                    RichText::new(value.as_deref().unwrap_or("—"))
                                        .size(12.0)
                                        .family(FontFamily::Monospace)
                                        .color(fill(if differs {
                                            palette.danger
                                        } else {
                                            palette.text
                                        }))
                                        .strong(),
                                );
                            }
                            ui.end_row();
                        }
                    });
                if view.differences.is_empty() {
                    small(
                        ui,
                        tr_review(locale, R::CompareNoDifferences),
                        fill(palette.text_muted),
                    );
                }
                if !view.same.is_empty() {
                    small(
                        ui,
                        &tr_review_n(locale, R::CompareSame, view.same.join(", ")),
                        fill(palette.text_muted),
                    );
                }
                if let Some(check) = &self.review.compare_check {
                    ui.add_space(6.0);
                    small(ui, tr_review(locale, R::ComparePropose), fill(palette.text));
                    let text = serde_json::to_string(check).unwrap_or_default();
                    ui.horizontal_wrapped(|ui| {
                        ui.add(
                            egui::Label::new(
                                RichText::new(&text)
                                    .size(12.0)
                                    .family(FontFamily::Monospace)
                                    .color(fill(palette.text)),
                            )
                            .wrap(),
                        );
                        if tool_button(
                            ui,
                            None,
                            tr_review(locale, R::CopyCheck),
                            false,
                            true,
                            tr_review(locale, R::CopyCheck),
                            palette,
                            false,
                        )
                        .clicked()
                        {
                            ui.ctx().copy_text(text.clone());
                        }
                    });
                }
            });
    }
}

/// «Abrir evidencia»: the plain export (timeline + portable report), the agent's path.
fn evidence_command(space: &str) -> Command {
    serde_json::from_value(json!({
        "method": "evidence", "params": {"space": space, "action": "export"}
    }))
    .expect("a valid evidence export")
}
