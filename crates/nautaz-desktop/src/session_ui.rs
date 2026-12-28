//! Spec 018: imported browser sessions in the desktop window.
//!
//! The "Sesión" section of the panel "…" menu (browser/profile picker, domains, "Todos los
//! dominios", confirmation of the sign-out warning, "Conectar", connected sessions with
//! "Desconectar"), the session chip of the panel header and the default profile of the
//! preferences panel. Every action is a `cookies` command run through the host engine as
//! a cooperative task with `source:"ui"` (spec 016): the same path an agent's command
//! takes, so the import reads the profile on a worker and the window keeps painting.
//! The pure decisions live in [`crate::session_model`] (TDD).

use crate::i18n::{Key, Locale, tr, tr_n};
use crate::session_model::{self as model, ConnectForm, Picker, Risk};
use crate::{FAMILY_SEMIBOLD, Viewer, family, fill};
use eframe::egui::{self, Color32, FontId, Rect, RichText, Sense, Stroke, Ui, pos2, vec2};
use nautaz_protocol::{
    CommandError, CookieSession, CookiesAction, CookiesQuery, ImportSource, Response,
    SensitivityCategory,
};
use nautaz_theme as theme;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

/// Sources older than this are read again when the section or preferences open.
const SOURCES_TTL: Duration = Duration::from_secs(30);
/// How long a result or error stays in the section.
const NOTICE_TTL: Duration = Duration::from_secs(12);

/// What a click in the section asks for.
#[derive(Debug, Clone)]
pub(crate) enum SessionAction {
    /// Run this `cookies` command (import, clear, setDefault, sources, default).
    Run(Box<CookiesQuery>),
    /// Spec 042-C: import does not run here; open «Perfiles de QA» to sign in by hand.
    OpenQaProfiles,
}

/// A finished action's message for a space's section.
#[derive(Debug, Clone)]
pub(crate) struct Notice {
    pub error: bool,
    pub text: String,
    pub at: Instant,
}

/// Window state of the sessions UI (local presentation; the sessions themselves live in
/// the engine, `status.cookieSessions`).
#[derive(Debug, Default)]
pub(crate) struct SessionUi {
    /// Last `cookies sources` report, or the error text.
    pub sources: Option<Result<Value, String>>,
    pub picker: Picker,
    pub sources_at: Option<Instant>,
    pub sources_pending: bool,
    /// Last `cookies default` / `setDefault` report, or the error text.
    pub default_report: Option<Result<Value, String>>,
    pub default_at: Option<Instant>,
    pub default_pending: bool,
    pub forms: HashMap<String, ConnectForm>,
    /// Risk shown last frame per space: a different risk asks for a new confirmation.
    pub shown_risk: HashMap<String, Option<Risk>>,
    /// Spaces with an import or clear running.
    pub busy: HashSet<String>,
    pub notices: HashMap<String, Notice>,
    /// `warnings` of the last import per space (reported to `ui.session`).
    pub last_warnings: HashMap<String, Value>,
}

impl SessionUi {
    fn sources_stale(&self) -> bool {
        !self.sources_pending && self.sources_at.is_none_or(|at| at.elapsed() > SOURCES_TTL)
    }

    fn default_stale(&self) -> bool {
        !self.default_pending && self.default_at.is_none_or(|at| at.elapsed() > SOURCES_TTL)
    }

    /// The form of `space`, preselecting the default source once sources are known.
    pub fn form(&mut self, space: &str) -> &mut ConnectForm {
        let preselected = self.picker.preselected;
        let form = self.forms.entry(space.to_owned()).or_default();
        if form.source.is_none() {
            form.source = preselected;
        }
        form
    }

    /// Keeps the confirmation only while the warning it confirmed is unchanged.
    fn track_risk(&mut self, space: &str) -> Option<Risk> {
        let risk = model::risk(self.form(space));
        let previous = self.shown_risk.insert(space.to_owned(), risk.clone());
        if previous.is_some_and(|previous| previous != risk) {
            self.form(space).confirmed = false;
        }
        risk
    }

    fn notice(&mut self, space: &str) -> Option<Notice> {
        let fresh = self
            .notices
            .get(space)
            .is_some_and(|n| n.at.elapsed() < NOTICE_TTL);
        if !fresh {
            self.notices.remove(space);
        }
        self.notices.get(space).cloned()
    }
}

/// Small "link" glyph (two joined rings), 14 × 14, painted in `ink`.
fn paint_link_glyph(painter: &egui::Painter, center: egui::Pos2, ink: Color32) {
    let stroke = Stroke::new(1.4_f32, ink);
    painter.circle_stroke(pos2(center.x - 2.5, center.y), 3.5, stroke);
    painter.circle_stroke(pos2(center.x + 2.5, center.y), 3.5, stroke);
}

/// Small warning triangle, 12 × 12.
pub(crate) fn paint_warning_glyph(painter: &egui::Painter, rect: Rect, ink: Color32) {
    let c = rect.center();
    let points = vec![
        pos2(c.x, c.y - 5.0),
        pos2(c.x + 5.5, c.y + 4.5),
        pos2(c.x - 5.5, c.y + 4.5),
    ];
    painter.add(egui::Shape::closed_line(points, Stroke::new(1.4_f32, ink)));
    painter.line_segment(
        [pos2(c.x, c.y - 1.5), pos2(c.x, c.y + 1.2)],
        Stroke::new(1.4_f32, ink),
    );
    painter.circle_filled(pos2(c.x, c.y + 3.0), 0.8, ink);
}

pub(crate) fn warning_line(ui: &mut Ui, text: &str, palette: &theme::Theme) {
    ui.horizontal_top(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(12.0, 14.0), Sense::hover());
        paint_warning_glyph(ui.painter(), rect, fill(palette.warning));
        ui.add(
            egui::Label::new(RichText::new(text).size(12.0).color(fill(palette.warning))).wrap(),
        );
    });
}

/// Width of the chip for `label`, so the title row can make room.
pub(crate) fn chip_width(ui: &Ui, label: &str) -> f32 {
    let galley = ui.painter().layout_no_wrap(
        label.to_owned(),
        FontId::new(12.0, family(FAMILY_SEMIBOLD)),
        Color32::WHITE,
    );
    galley.size().x + 32.0
}

/// Draws the session chip ending at `right` and returns its response (click = open the
/// menu on the "Sesión" section). Hover lists every session.
pub(crate) fn paint_chip(
    ui: &mut Ui,
    id: egui::Id,
    right: f32,
    mid: f32,
    chip: &model::SessionChip,
    palette: &theme::Theme,
) -> egui::Response {
    let ink = fill(palette.text);
    let galley = ui.painter().layout_no_wrap(
        chip.label.clone(),
        FontId::new(12.0, family(FAMILY_SEMIBOLD)),
        ink,
    );
    let width = if chip.label.is_empty() {
        24.0
    } else {
        galley.size().x + 30.0
    };
    let rect = Rect::from_min_max(pos2(right - width, mid - 10.0), pos2(right, mid + 10.0));
    let response = ui.interact(rect, id, Sense::click());
    let painter = ui.painter();
    painter.rect(
        rect,
        egui::CornerRadius::same(theme::RADIUS_CONTROL),
        fill(if response.hovered() {
            palette.border
        } else {
            palette.surface_muted
        }),
        Stroke::new(1.0_f32, fill(palette.action)),
        egui::StrokeKind::Inside,
    );
    paint_link_glyph(painter, pos2(rect.left() + 12.0, mid), fill(palette.action));
    if !chip.label.is_empty() {
        painter.galley(
            pos2(rect.left() + 23.0, mid - galley.size().y / 2.0),
            galley,
            ink,
        );
    }
    let name = chip.tooltip.clone();
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &name));
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    response.on_hover_text(&chip.tooltip)
}

/// "Sesión" section of the panel menu. Returns the action the person picked, if any.
pub(crate) fn menu_section(
    ui: &mut Ui,
    space: &str,
    sessions: &[CookieSession],
    data: &mut SessionUi,
    offset: i64,
    locale: Locale,
    palette: &theme::Theme,
) -> Option<SessionAction> {
    let muted = fill(palette.text_muted);
    let mut picked = None;
    if data.sources_stale() {
        data.sources_pending = true;
        picked = Some(SessionAction::Run(Box::new(model::action_query(
            CookiesAction::Sources,
        ))));
    }
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
        paint_link_glyph(ui.painter(), rect.center(), fill(palette.text));
        ui.label(
            RichText::new(tr(locale, Key::SessionMenuHeading)).family(family(FAMILY_SEMIBOLD)),
        );
    });
    ui.add(
        egui::Label::new(
            RichText::new(tr(locale, Key::SessionMenuNote))
                .size(12.0)
                .color(muted),
        )
        .wrap(),
    );
    // Connected sessions first: what this space already has.
    if sessions.is_empty() {
        ui.label(
            RichText::new(tr(locale, Key::SessionNone))
                .size(12.0)
                .color(muted),
        );
    } else {
        ui.label(
            RichText::new(tr(locale, Key::SessionConnected))
                .size(12.0)
                .family(family(FAMILY_SEMIBOLD))
                .color(muted),
        );
        let busy = data.busy.contains(space);
        for session in sessions {
            ui.horizontal_top(|ui| {
                let row = model::session_row(locale, session, &data.picker, offset);
                let button_w = 96.0;
                ui.allocate_ui_with_layout(
                    vec2((ui.available_width() - button_w).max(80.0), 18.0),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.add(egui::Label::new(RichText::new(row).size(12.0)).wrap());
                    },
                );
                let button = ui
                    .add_enabled(!busy, egui::Button::new(tr(locale, Key::SessionDisconnect)))
                    .on_hover_text(tr(locale, Key::SessionDisconnectTooltip));
                if button.clicked() {
                    picked = Some(SessionAction::Run(Box::new(model::disconnect_query(
                        space,
                        &session.id,
                    ))));
                }
            });
        }
    }
    ui.add_space(4.0);
    // Spec 042-C: where importing does not run, say why and offer the QA profiles (a
    // persistent profile signed in by hand) instead of a form that cannot work.
    if let Some(reason) = data.picker.import_unavailable.clone() {
        warning_line(
            ui,
            &model::Blocker::ImportUnavailable(reason).text(locale),
            palette,
        );
        if ui.button(tr(locale, Key::SessionOpenQaProfiles)).clicked() {
            picked = Some(SessionAction::OpenQaProfiles);
        }
        return picked;
    }
    if data.picker.import_preview {
        warning_line(ui, tr(locale, Key::SessionImportPreview), palette);
    }
    // Source picker.
    ui.label(
        RichText::new(tr(locale, Key::SessionSource))
            .size(12.0)
            .family(family(FAMILY_SEMIBOLD))
            .color(muted),
    );
    match &data.sources {
        None => {
            ui.label(
                RichText::new(tr(locale, Key::SessionLoadingSources))
                    .size(12.0)
                    .color(muted),
            );
        }
        Some(Err(text)) => {
            ui.label(RichText::new(text).size(12.0).color(fill(palette.danger)));
        }
        Some(Ok(_)) if data.picker.options.is_empty() => {
            ui.add(
                egui::Label::new(
                    RichText::new(tr(locale, Key::SessionNoSources))
                        .size(12.0)
                        .color(muted),
                )
                .wrap(),
            );
        }
        Some(Ok(_)) => {
            let labels: Vec<String> = data
                .picker
                .options
                .iter()
                .map(|o| model::option_label(locale, o, &data.picker))
                .collect();
            let form = data.form(space);
            let selected = form
                .source
                .and_then(|i| labels.get(i))
                .cloned()
                .unwrap_or_default();
            egui::ComboBox::from_id_salt(("session-source", space))
                .width(ui.available_width())
                .selected_text(selected)
                .show_ui(ui, |ui| {
                    for (index, label) in labels.iter().enumerate() {
                        ui.selectable_value(&mut form.source, Some(index), label);
                    }
                });
        }
    }
    // Domains or all.
    let all = data.form(space).all_domains;
    ui.label(
        RichText::new(tr(locale, Key::SessionDomains))
            .size(12.0)
            .family(family(FAMILY_SEMIBOLD))
            .color(muted),
    );
    ui.add_enabled(
        !all,
        egui::TextEdit::singleline(&mut data.form(space).domains)
            .hint_text(tr(locale, Key::SessionDomainsHint))
            .desired_width(f32::INFINITY),
    );
    ui.checkbox(
        &mut data.form(space).all_domains,
        tr(locale, Key::SessionAllDomains),
    );
    ui.checkbox(
        &mut data.form(space).include_session,
        tr(locale, Key::SessionIncludeSession),
    );
    // Sensitive sites: one unticked checkbox per category the form touches (spec 017 R19);
    // unticked categories are skipped by the import, never silently copied.
    let choices = model::sensitive_choices(data.form(space));
    if !choices.is_empty() {
        ui.add(
            egui::Label::new(
                RichText::new(tr(locale, Key::SessionSensitiveHeading))
                    .size(12.0)
                    .family(family(FAMILY_SEMIBOLD))
                    .color(muted),
            )
            .wrap(),
        );
        for category in choices {
            let form = data.form(space);
            let mut on = form.allowed.contains(&category);
            if ui
                .checkbox(&mut on, model::category_label(locale, category))
                .changed()
            {
                if on {
                    form.allowed.insert(category);
                } else {
                    form.allowed.remove(&category);
                }
            }
            let color = if on { fill(palette.warning) } else { muted };
            ui.horizontal_top(|ui| {
                ui.add_space(24.0);
                ui.add(
                    egui::Label::new(
                        RichText::new(model::category_warning(locale, category))
                            .size(11.5)
                            .color(color),
                    )
                    .wrap(),
                );
            });
        }
    }
    // Warning and its explicit confirmation.
    let risk = data.track_risk(space);
    if let Some(risk) = &risk {
        if risk.all_domains {
            warning_line(ui, tr(locale, Key::SessionAllDomainsWarning), palette);
        }
        if !risk.signout.is_empty() {
            warning_line(
                ui,
                &tr_n(locale, Key::SessionSignoutWarning, risk.signout.join(", ")),
                palette,
            );
        }
        ui.checkbox(
            &mut data.form(space).confirmed,
            tr(locale, Key::SessionConfirm),
        );
    }
    let busy = data.busy.contains(space);
    let form = data.form(space).clone();
    let ready = model::connect_query(space, &form, &data.picker);
    ui.horizontal(|ui| {
        let label = if busy {
            tr(locale, Key::SessionConnecting)
        } else {
            tr(locale, Key::SessionConnect)
        };
        let button = ui.add_enabled(ready.is_ok() && !busy, egui::Button::new(label));
        if busy {
            ui.spinner();
        }
        if button.clicked()
            && let Ok(query) = &ready
        {
            picked = Some(SessionAction::Run(Box::new(query.clone())));
        }
    });
    if let Err(blocker) = &ready
        && data.sources.as_ref().is_some_and(|s| s.is_ok())
    {
        ui.label(RichText::new(blocker.text(locale)).size(12.0).color(muted));
    }
    if let Some(notice) = data.notice(space) {
        let color = if notice.error {
            fill(palette.danger)
        } else {
            fill(palette.text)
        };
        ui.add(egui::Label::new(RichText::new(notice.text).size(12.0).color(color)).wrap());
    }
    picked
}

/// What the `ui.session` hook does with the engine.
pub(crate) enum SessionHook {
    /// Answered now (report or invalid params).
    Reply(Response),
    /// Run this command as a task; the reply is printed when it finishes.
    Run(CookiesQuery, String),
}

impl Viewer {
    /// Queues a session action (spec 016: a task in arrival order; `source:"ui"`).
    pub(crate) fn submit_session(&mut self, query: CookiesQuery, reply: Option<String>) {
        if let Some(space) = &query.space {
            self.sessions.busy.insert(space.clone());
        }
        self.submit_ui(crate::commands::UiJob::Session { query, reply });
    }

    /// Reads sources and the default for the preferences panel when they are stale.
    pub(crate) fn refresh_session_defaults(&mut self) {
        if self.sessions.sources_stale() {
            self.sessions.sources_pending = true;
            self.submit_session(model::action_query(CookiesAction::Sources), None);
        }
        if self.sessions.default_stale() {
            self.sessions.default_pending = true;
            self.submit_session(model::action_query(CookiesAction::Default), None);
        }
    }

    /// A finished session task: update the section and, for the hook, print its reply.
    pub(crate) fn finish_session(
        &mut self,
        query: CookiesQuery,
        reply: Option<String>,
        result: Result<Value, CommandError>,
        took_ms: f64,
    ) {
        let locale = self.prefs.locale();
        let data = &mut self.sessions;
        match query.action {
            CookiesAction::Sources => {
                data.sources_pending = false;
                data.sources_at = Some(Instant::now());
                data.sources = Some(match &result {
                    Ok(report) => {
                        data.picker = model::picker(report);
                        Ok(report.clone())
                    }
                    Err(error) => Err(model::error_text(locale, error)),
                });
                // A form made before the sources were known gets the default now.
                let preselected = data.picker.preselected;
                for form in data.forms.values_mut() {
                    if form.source.is_none_or(|i| i >= data.picker.options.len()) {
                        form.source = preselected;
                    }
                }
            }
            CookiesAction::Default | CookiesAction::SetDefault => {
                data.default_pending = false;
                data.default_at = Some(Instant::now());
                data.default_report =
                    Some(result.clone().map_err(|e| model::error_text(locale, &e)));
                if query.action == CookiesAction::SetDefault && result.is_ok() {
                    // The default mark of the picker changes: read the sources again.
                    data.sources_at = None;
                }
            }
            CookiesAction::Import | CookiesAction::Clear | CookiesAction::List => {
                let space = query.space.clone().unwrap_or_default();
                data.busy.remove(&space);
                let notice = match &result {
                    Ok(value) if query.action == CookiesAction::Import => {
                        data.last_warnings
                            .insert(space.clone(), value["warnings"].clone());
                        if let Some(form) = data.forms.get_mut(&space) {
                            form.confirmed = false;
                        }
                        Some(Notice {
                            error: false,
                            text: model::import_summary(locale, value),
                            at: Instant::now(),
                        })
                    }
                    Ok(_) => None,
                    Err(error) => Some(Notice {
                        error: true,
                        text: model::error_text(locale, error),
                        at: Instant::now(),
                    }),
                };
                match notice {
                    Some(notice) => {
                        data.notices.insert(space, notice);
                    }
                    None => {
                        data.notices.remove(&space);
                    }
                }
            }
        }
        if let Err(error) = &result
            && reply.is_none()
        {
            eprintln!(
                "nautaz desktop: cookies {}: {}",
                query.action.as_str(),
                error.code
            );
        }
        if let Some(id) = reply {
            let report = query
                .space
                .as_deref()
                .map(|space| self.session_report(space))
                .unwrap_or(Value::Null);
            let started = Instant::now() - Duration::from_secs_f64(took_ms.max(0.0) / 1000.0);
            let result = match result {
                Ok(value) => Ok(json!({"cookies": value, "section": report})),
                Err(mut error) => {
                    let mut details = error.details.take().unwrap_or_else(|| json!({}));
                    if let Some(map) = details.as_object_mut() {
                        map.insert("section".into(), report);
                    }
                    Err(error.with_details(details))
                }
            };
            let response = nautaz_protocol::respond(id, started, result);
            if let Ok(line) = serde_json::to_string(&response) {
                println!("{line}");
            }
        }
    }

    /// The sessions of `space` as the engine has them now (`status.cookieSessions`).
    pub(crate) fn space_sessions(&self, space: &str) -> Vec<CookieSession> {
        self.engine_view
            .surfaces
            .iter()
            .find_map(|shared| {
                let surface = shared.lock().unwrap();
                (surface.state().id == space)
                    .then(|| surface.state().cookie_sessions.sessions().to_vec())
            })
            .unwrap_or_default()
    }

    /// State of the "Sesión" section of `space` (reported to `ui.session`).
    pub(crate) fn session_report(&mut self, space: &str) -> Value {
        let locale = self.prefs.locale();
        let offset = self.clock_offset;
        let sessions = self.space_sessions(space);
        let open = self
            .view
            .menu_open
            .as_ref()
            .is_some_and(|(id, _)| id == space);
        let data = &mut self.sessions;
        let form = data.form(space).clone();
        let risk = model::risk(&form);
        let ready = model::connect_query(space, &form, &data.picker);
        let picker = &data.picker;
        let chip = model::chip(locale, &sessions, picker);
        json!({
            "space": space,
            "open": open,
            "sources": {
                "loaded": matches!(data.sources, Some(Ok(_))),
                "pending": data.sources_pending,
                "error": data.sources.as_ref().and_then(|s| s.as_ref().err()),
                "defaultError": picker.default_error,
                // Spec 042-C: why import does not run here (`null` = it runs).
                "importUnavailable": picker.import_unavailable,
                "importPreview": picker.import_preview,
                "preselected": picker.preselected,
                "options": picker.options.iter().map(|o| json!({
                    "label": model::option_label(locale, o, picker),
                    "from": o.from,
                    "browser": o.browser,
                    "dir": o.dir,
                    "name": o.name,
                    "default": o.is_default,
                    "lastUsed": o.last_used,
                })).collect::<Vec<_>>(),
            },
            "form": {
                "source": form.source,
                "domains": form.domains,
                "allDomains": form.all_domains,
                "includeSession": form.include_session,
                "confirmed": form.confirmed,
            },
            "warning": risk.as_ref().map(|r| json!({"allDomains": r.all_domains, "signout": r.signout, "allowed": r.allowed})),
            "sensitive": model::sensitive_choices(&form).into_iter().map(|c| json!({
                "category": c,
                "label": model::category_label(locale, c),
                "warning": model::category_warning(locale, c),
                "allowed": form.allowed.contains(&c),
            })).collect::<Vec<_>>(),
            "connectEnabled": ready.is_ok() && !data.busy.contains(space),
            "blocker": ready.as_ref().err().map(|b| b.text(locale)),
            "busy": data.busy.contains(space),
            "notice": data.notices.get(space).map(|n| json!({"error": n.error, "text": n.text})),
            "lastWarnings": data.last_warnings.get(space),
            "sessions": sessions.iter().map(|s| json!({
                "id": s.id,
                "browser": s.browser,
                "profile": s.profile,
                "domains": s.domains,
                "allDomains": s.all_domains,
                "imported": s.imported,
                "cookies": s.cookies,
                "row": model::session_row(locale, s, picker, offset),
            })).collect::<Vec<_>>(),
            "chip": chip.map(|c| json!({"label": c.label, "tooltip": c.tooltip})),
        })
    }

    /// Desktop-only stdin hook for tests (not protocol): `{"method":"ui.session","params":
    /// {...}}`. `{space}` reports the section; `{space, open:bool}` opens/closes that
    /// panel's "…" menu (and reads the sources when stale); `{space, connect:{from?,
    /// domains:[..]|"a.com, b.com", allDomains?, includeSession?, allowSensitive?:
    /// true|[categories], confirm?}}` fills the form
    /// as a person would and presses "Conectar" (refused with `CONNECT_DISABLED` and the
    /// blocker while the button is disabled, e.g. an unconfirmed Google warning);
    /// `{space, disconnect:"<session id>"}` presses "Desconectar"; `{default:{browser,
    /// profile}|"auto"}` picks the preferences default. Engine actions run as tasks and the
    /// reply (`cookies` result + `section`) is printed when they finish.
    pub(crate) fn ui_session_command(
        &mut self,
        line: &[u8],
        start: Instant,
    ) -> Option<SessionHook> {
        let value: Value = serde_json::from_slice(line).ok()?;
        if value.get("method")?.as_str()? != "ui.session" {
            return None;
        }
        let id = value
            .get("id")
            .and_then(|v| v.as_str())
            .unwrap_or("invalid")
            .to_owned();
        let params = value.get("params").cloned().unwrap_or_default();
        let reply = |id: String, result: Result<Value, CommandError>| {
            Some(SessionHook::Reply(nautaz_protocol::respond(
                id, start, result,
            )))
        };
        let invalid = |id: String, message: &str| {
            reply(id, Err(CommandError::invalid_argument(message.to_owned())))
        };
        if let Some(default) = params.get("default") {
            // The settings modal shows this choice in «Sesiones».
            self.view.prefs_section = crate::settings_nav::Section::Sessions;
            let from = if default.as_str() == Some("auto") {
                None
            } else {
                match serde_json::from_value::<ImportSource>(default.clone()) {
                    Ok(from) => Some(from),
                    Err(e) => return invalid(id, &format!("default: {e}")),
                }
            };
            let query = match from {
                None => model::set_default_query(None),
                Some(from) => CookiesQuery {
                    from: Some(from),
                    ..model::action_query(CookiesAction::SetDefault)
                },
            };
            self.sessions.default_pending = true;
            return Some(SessionHook::Run(query, id));
        }
        let Some(space) = params
            .get("space")
            .and_then(|v| v.as_str())
            .map(str::to_owned)
        else {
            return invalid(id, "ui.session needs params.space (or params.default)");
        };
        if !self
            .engine_view
            .surfaces
            .iter()
            .any(|s| s.lock().unwrap().state().id == space)
        {
            return reply(id, Err(CommandError::new("UNKNOWN_SPACE", "no such space")));
        }
        if let Some(open) = params.get("open") {
            let Some(open) = open.as_bool() else {
                return invalid(id, "open must be a boolean");
            };
            self.view.menu_request = Some((space.clone(), open));
            if open && self.sessions.sources_stale() {
                self.sessions.sources_pending = true;
                self.submit_session(model::action_query(CookiesAction::Sources), None);
            }
        }
        if let Some(session) = params.get("disconnect") {
            let Some(session) = session.as_str() else {
                return invalid(id, "disconnect must be a session id");
            };
            return Some(SessionHook::Run(
                model::disconnect_query(&space, session),
                id,
            ));
        }
        if let Some(connect) = params.get("connect") {
            if !matches!(self.sessions.sources, Some(Ok(_))) {
                return reply(
                    id,
                    Err(CommandError::new(
                        "UI_NOT_READY",
                        "sources not loaded yet: send {space, open:true} and wait for sources.loaded",
                    )),
                );
            }
            let source = match connect.get("from") {
                None => self.sessions.picker.preselected,
                Some(from) => {
                    let Ok(from) = serde_json::from_value::<ImportSource>(from.clone()) else {
                        return invalid(id, "connect.from must be {browser, profile}");
                    };
                    match self
                        .sessions
                        .picker
                        .options
                        .iter()
                        .position(|o| o.from.as_ref() == Some(&from))
                    {
                        Some(index) => Some(index),
                        None => {
                            return reply(
                                id,
                                Err(CommandError::new(
                                    "NOT_IN_PICKER",
                                    "connect.from is not one of the picker options",
                                )),
                            );
                        }
                    }
                }
            };
            let domains = match connect.get("domains") {
                None => String::new(),
                Some(Value::String(text)) => text.clone(),
                Some(Value::Array(items)) => items
                    .iter()
                    .filter_map(|v| v.as_str())
                    .collect::<Vec<_>>()
                    .join(", "),
                Some(_) => return invalid(id, "connect.domains must be a string or a list"),
            };
            let flag = |name: &str, default: bool| {
                connect
                    .get(name)
                    .and_then(|v| v.as_bool())
                    .unwrap_or(default)
            };
            // Ticks the sensitive categories as a person would (`true` = every one shown).
            let allowed = match connect.get("allowSensitive") {
                None | Some(Value::Bool(false)) => Default::default(),
                Some(Value::Bool(true)) => SensitivityCategory::ALL.into_iter().collect(),
                Some(Value::Array(items)) => {
                    let mut set = std::collections::BTreeSet::new();
                    for item in items {
                        match item.as_str().and_then(SensitivityCategory::parse) {
                            Some(category) => {
                                set.insert(category);
                            }
                            None => {
                                return invalid(
                                    id,
                                    "connect.allowSensitive lists categories (google, microsoft, apple, social, email, identity, commerce, banking)",
                                );
                            }
                        }
                    }
                    set
                }
                Some(_) => return invalid(id, "connect.allowSensitive must be true or a list"),
            };
            let form = ConnectForm {
                source,
                domains,
                all_domains: flag("allDomains", false),
                include_session: flag("includeSession", true),
                allowed,
                confirmed: flag("confirm", false),
            };
            self.sessions
                .shown_risk
                .insert(space.clone(), model::risk(&form));
            self.sessions.forms.insert(space.clone(), form.clone());
            return match model::connect_query(&space, &form, &self.sessions.picker) {
                Ok(query) => {
                    self.sessions.busy.insert(space.clone());
                    Some(SessionHook::Run(query, id))
                }
                Err(blocker) => {
                    let report = self.session_report(&space);
                    reply(
                        id,
                        Err(CommandError::new(
                            "CONNECT_DISABLED",
                            blocker.text(crate::i18n::Locale::En),
                        )
                        .with_details(json!({"section": report}))),
                    )
                }
            };
        }
        let report = self.session_report(&space);
        reply(id, Ok(report))
    }

    /// "Perfil por defecto" rows of the preferences panel.
    pub(crate) fn session_default_rows(
        &mut self,
        ui: &mut Ui,
        locale: Locale,
        palette: &theme::Theme,
        choice: &mut dyn FnMut(&mut Ui, egui::Id, &str, &str, bool) -> bool,
    ) {
        self.refresh_session_defaults();
        let note = |ui: &mut Ui, text: &str, color: Color32| {
            ui.add(egui::Label::new(RichText::new(text).size(12.0).color(color)).wrap());
        };
        let muted = fill(palette.text_muted);
        let report = match &self.sessions.default_report {
            Some(Ok(report)) => report.clone(),
            Some(Err(text)) => {
                note(ui, text, fill(palette.danger));
                return;
            }
            None => {
                note(ui, tr(locale, Key::SessionLoadingSources), muted);
                return;
            }
        };
        let saved: Option<ImportSource> = serde_json::from_value(report["saved"].clone()).ok();
        let options: Vec<model::SourceOption> = self
            .sessions
            .picker
            .options
            .iter()
            .filter(|o| o.from.is_some())
            .cloned()
            .collect();
        let mut chosen: Option<Option<model::SourceOption>> = None;
        if choice(
            ui,
            ui.id().with("cookie-auto"),
            tr(locale, Key::PrefsCookieAuto),
            tr(locale, Key::PrefsCookieAutoHint),
            saved.is_none(),
        ) {
            chosen = Some(None);
        }
        for (index, option) in options.iter().enumerate() {
            let title = model::profile_text(
                option.browser,
                option.dir.as_deref().unwrap_or(""),
                option.name.as_deref(),
            );
            let subtitle = if option.last_used {
                tr(locale, Key::SessionLastUsedMark)
            } else {
                ""
            };
            let selected = saved.as_ref() == option.from.as_ref();
            if choice(
                ui,
                ui.id().with(("cookie-default", index)),
                &title,
                subtitle,
                selected,
            ) {
                chosen = Some(Some(option.clone()));
            }
        }
        if options.is_empty() && matches!(self.sessions.sources, Some(Ok(_))) {
            note(ui, tr(locale, Key::PrefsCookieNone), muted);
        }
        if let Some(effective) = report.get("effective").filter(|e| !e.is_null()) {
            let browser = effective["browser"]
                .as_str()
                .and_then(nautaz_protocol::BrowserKind::parse);
            let dir = effective["profile"].as_str().unwrap_or("");
            let name = browser.and_then(|b| self.sessions.picker.profile_name(Some(b), dir));
            let via = serde_json::from_value(effective["via"].clone())
                .unwrap_or(nautaz_protocol::SourceVia::Auto);
            let text = format!(
                "{} ({})",
                model::profile_text(browser, dir, name),
                model::via_text(locale, via)
            );
            note(ui, &tr_n(locale, Key::PrefsCookieEffective, text), muted);
        }
        let configured_via = report["configured"]["via"].as_str();
        if let Some(by) = match configured_via {
            Some("flag") => Some("--cookie-source"),
            Some("env") => Some("NAUTAZ_COOKIE_SOURCE"),
            _ => None,
        } {
            warning_line(ui, &tr_n(locale, Key::PrefsCookieOverride, by), palette);
        }
        if let Some(chosen) = chosen {
            let current = saved.clone();
            let next = chosen.as_ref().and_then(|o| o.from.clone());
            if current != next {
                self.sessions.default_pending = true;
                self.submit_session(model::set_default_query(chosen.as_ref()), None);
            }
        }
    }
}
