//! Spec 019: «Grabaciones y capturas» section of the preferences panel.
//!
//! Two folder rows (Capturas, Grabaciones: effective path, where it comes from, a field
//! with «Aplicar», «Abrir carpeta» and «Restablecer») and the default recording format.
//! Every change is an `artifacts` command run through the host engine as a cooperative
//! task with `source:"ui"` (spec 016), the same path an agent's command takes; ffmpeg's
//! state comes from `capabilities`. The window never writes the folders or the settings
//! file itself. The pure decisions live in [`crate::artifacts_model`] (TDD).
//!
//! The «Archivos adjuntos» section (upload size limits: per file and per upload, with
//! «Aplicar» and «Restablecer») shares this state and the same `artifacts` view; its pure
//! decisions live in [`crate::upload_limits_model`] (TDD).

use crate::artifacts_model::{self as model, ApplyInput, DirsView, Ffmpeg};
use crate::i18n::{Key, Locale, tr, tr_n};
use crate::shell::{focus_ring, tool_button};
use crate::upload_limits_model::{self as uploads, UploadApply, UploadField, UploadLimitsView};
use crate::{FAMILY_REGULAR, FAMILY_SEMIBOLD, Viewer, family, fill};
use eframe::egui::{self, CornerRadius, FontId, Margin, RichText, Sense, Stroke, Ui, pos2, vec2};
use nautaz_protocol::{ArtifactKind, ArtifactsAction, ArtifactsQuery, CommandError, Response};
use nautaz_theme as theme;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

/// The view is read again when the panel opens after this long.
const VIEW_TTL: Duration = Duration::from_secs(30);

/// What a section task runs.
#[derive(Debug, Clone)]
pub(crate) enum ArtifactsRequest {
    /// An `artifacts` command (dirs, setDirs, reset, setDefaults).
    Query(Box<ArtifactsQuery>),
    /// `capabilities`, for `recording.ffmpeg`.
    Capabilities,
}

/// A refused change, shown under its row (`kind`) or under the format list (`None`).
#[derive(Debug, Clone)]
pub(crate) struct LastError {
    pub kind: Option<ArtifactKind>,
    pub code: String,
    pub text: String,
}

/// A refused upload-limits change, shown under its field (`None`: under the buttons).
#[derive(Debug, Clone)]
pub(crate) struct UploadError {
    pub field: Option<UploadField>,
    pub code: String,
    pub text: String,
}

/// Last «Abrir carpeta»: the argv and whether it was spawned (or why not).
#[derive(Debug, Clone)]
pub(crate) struct LastOpen {
    pub argv: Vec<String>,
    pub spawned: bool,
    pub error: Option<String>,
}

/// Window state of the section (the folders themselves live in the host).
#[derive(Debug, Default)]
pub(crate) struct ArtifactsUi {
    view: Option<Result<DirsView, String>>,
    view_at: Option<Instant>,
    view_pending: bool,
    ffmpeg: Option<Ffmpeg>,
    caps_pending: bool,
    /// Text of each folder field and the fields the person edited since the last load.
    inputs: HashMap<ArtifactKind, String>,
    edited: HashSet<ArtifactKind>,
    /// Effective folders that exist (checked when the view arrives, not every frame).
    exists: HashMap<ArtifactKind, bool>,
    /// Changes running (buttons wait).
    busy: usize,
    error: Option<LastError>,
    last_open: Option<LastOpen>,
    /// «Archivos adjuntos»: the `uploadLimits` block, the two fields and their error.
    uploads: Option<UploadLimitsView>,
    upload_inputs: [String; 2],
    upload_edited: bool,
    upload_error: Option<UploadError>,
}

impl ArtifactsUi {
    fn view_stale(&self) -> bool {
        !self.view_pending && self.view_at.is_none_or(|at| at.elapsed() > VIEW_TTL)
    }

    fn ffmpeg(&self) -> Ffmpeg {
        self.ffmpeg.clone().unwrap_or(Ffmpeg::Unknown)
    }

    fn loaded(&self) -> Option<&DirsView> {
        self.view.as_ref().and_then(|v| v.as_ref().ok())
    }
}

/// What the `ui.artifacts` hook does with the engine.
pub(crate) enum ArtifactsHook {
    /// Answered now (report, dry run or invalid params).
    Reply(Response),
    /// Run this as a task; the reply is printed when it finishes.
    Run(ArtifactsRequest, String),
}

/// Painted radio row of a default format (44 px; disabled rows say why).
fn format_row(
    ui: &mut Ui,
    id: egui::Id,
    option: &model::FormatOption,
    selected: bool,
    enabled: bool,
    palette: &theme::Theme,
) -> egui::Response {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::hover());
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let response = ui.interact(rect, id, sense);
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::RadioButton,
            enabled,
            selected,
            &option.label,
        )
    });
    let radius = CornerRadius::same(theme::RADIUS_CONTROL);
    let painter = ui.painter();
    if selected {
        painter.rect(
            rect,
            radius,
            fill(palette.surface),
            Stroke::new(1.0_f32, fill(palette.action)),
            egui::StrokeKind::Inside,
        );
    } else if enabled && response.is_pointer_button_down_on() {
        painter.rect_filled(rect, radius, fill(palette.border));
    } else if enabled && response.hovered() {
        painter.rect_filled(rect, radius, fill(palette.surface_muted));
    }
    // Radio indicator.
    let center = pos2(rect.left() + 20.0, rect.center().y);
    let ring = if !enabled {
        fill(palette.text_muted)
    } else if selected {
        fill(palette.action)
    } else {
        fill(palette.text)
    };
    painter.circle_stroke(center, 7.0, Stroke::new(1.5_f32, ring));
    if selected {
        painter.circle_filled(center, 3.5, fill(palette.action));
    }
    let x = rect.left() + 40.0;
    painter.text(
        pos2(x, rect.top() + 7.0),
        egui::Align2::LEFT_TOP,
        &option.label,
        FontId::new(13.0, family(FAMILY_SEMIBOLD)),
        if enabled {
            fill(palette.text)
        } else {
            fill(palette.text_muted)
        },
    );
    let subtitle = model::ellipsize_middle(&option.subtitle, 48);
    painter.text(
        pos2(x, rect.top() + 25.0),
        egui::Align2::LEFT_TOP,
        subtitle,
        FontId::new(11.0, family(FAMILY_REGULAR)),
        fill(palette.text_muted),
    );
    focus_ring(ui, &response, fill(palette.focus));
    if enabled && response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if option.reason.is_some() {
        response.on_hover_text(&option.subtitle)
    } else {
        response
    }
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

impl Viewer {
    /// Queues a section task (spec 016: in arrival order; `source:"ui"`).
    pub(crate) fn submit_artifacts(&mut self, request: ArtifactsRequest, reply: Option<String>) {
        match &request {
            ArtifactsRequest::Capabilities => self.artifacts.caps_pending = true,
            ArtifactsRequest::Query(query) if query.action == ArtifactsAction::Dirs => {
                self.artifacts.view_pending = true;
            }
            ArtifactsRequest::Query(_) => self.artifacts.busy += 1,
        }
        self.submit_ui(crate::commands::UiJob::Artifacts { request, reply });
    }

    /// Reads the folders (and ffmpeg once) when the section is shown and they are stale.
    pub(crate) fn refresh_artifacts(&mut self) {
        if self.artifacts.view_stale() {
            self.submit_artifacts(ArtifactsRequest::Query(Box::new(model::dirs_query())), None);
        }
        if self.artifacts.ffmpeg.is_none() && !self.artifacts.caps_pending {
            self.submit_artifacts(ArtifactsRequest::Capabilities, None);
        }
    }

    /// A finished section task: update the section and, for the hook, print its reply.
    pub(crate) fn finish_artifacts(
        &mut self,
        request: ArtifactsRequest,
        reply: Option<String>,
        result: Result<Value, CommandError>,
        took_ms: f64,
    ) {
        let locale = self.prefs.locale();
        let data = &mut self.artifacts;
        match &request {
            ArtifactsRequest::Capabilities => {
                data.caps_pending = false;
                data.ffmpeg = Some(match &result {
                    Ok(capabilities) => model::ffmpeg_from_capabilities(capabilities),
                    Err(error) => Ffmpeg::Unavailable(error.message.clone()),
                });
            }
            ArtifactsRequest::Query(query) => {
                let dirs = query.action == ArtifactsAction::Dirs;
                if dirs {
                    data.view_pending = false;
                } else {
                    data.busy = data.busy.saturating_sub(1);
                }
                match &result {
                    Ok(value) => match model::parse_view(value) {
                        Some(view) => {
                            // Fields the change touched show the new effective folder.
                            let touched: Vec<ArtifactKind> = match query.action {
                                ArtifactsAction::SetDirs => {
                                    query.dirs().into_iter().map(|(k, _)| k).collect()
                                }
                                ArtifactsAction::Reset => query.reset_kinds(),
                                _ => Vec::new(),
                            };
                            for kind in touched {
                                data.edited.remove(&kind);
                            }
                            for row in &view.rows {
                                if !data.edited.contains(&row.kind) {
                                    data.inputs.insert(row.kind, row.path.clone());
                                }
                                data.exists
                                    .insert(row.kind, std::path::Path::new(&row.path).is_dir());
                            }
                            let upload_change = query.action == ArtifactsAction::SetUploadLimits;
                            if upload_change {
                                data.upload_edited = false;
                                data.upload_error = None;
                            } else if !dirs {
                                data.error = None;
                            }
                            data.uploads = uploads::parse_upload_view(value);
                            if let Some(limits) = &data.uploads
                                && !data.upload_edited
                            {
                                let configured = limits.configured();
                                data.upload_inputs = [
                                    uploads::size_text(locale, configured.max_file_bytes),
                                    uploads::size_text(locale, configured.max_total_bytes),
                                ];
                            }
                            data.view = Some(Ok(view));
                            data.view_at = Some(Instant::now());
                        }
                        None => {
                            data.view = Some(Err(tr_n(
                                locale,
                                Key::ArtifactsErrorGeneric,
                                "unexpected artifacts view",
                            )));
                        }
                    },
                    Err(error) if dirs => {
                        data.view = Some(Err(model::error_text(locale, error)));
                        data.view_at = Some(Instant::now());
                    }
                    Err(error) if query.action == ArtifactsAction::SetUploadLimits => {
                        let field = match error.details.as_ref().and_then(|d| d["field"].as_str()) {
                            Some("maxFileBytes") => Some(UploadField::File),
                            Some("maxTotalBytes") => Some(UploadField::Total),
                            _ => None,
                        };
                        data.upload_error = Some(UploadError {
                            field,
                            code: error.code.clone(),
                            text: uploads::error_text(locale, error),
                        });
                    }
                    Err(error) => {
                        let kind = match query.action {
                            ArtifactsAction::SetDirs => query.dirs().first().map(|(k, _)| *k),
                            ArtifactsAction::Reset => query.reset_kinds().first().copied(),
                            _ => None,
                        };
                        data.error = Some(LastError {
                            kind,
                            code: error.code.clone(),
                            text: model::error_text(locale, error),
                        });
                    }
                }
            }
        }
        if let Err(error) = &result
            && reply.is_none()
        {
            eprintln!("nautaz desktop: artifacts: {}", error.code);
        }
        if let Some(id) = reply {
            let section = self.artifacts_report();
            let started = Instant::now() - Duration::from_secs_f64(took_ms.max(0.0) / 1000.0);
            let result = match result {
                Ok(value) => Ok(json!({"artifacts": value, "section": section})),
                Err(error) => Err(with_section(error, section)),
            };
            print_response(&nautaz_protocol::respond(id, started, result));
        }
    }

    /// «Abrir carpeta» of `kind`: `xdg-open <path>` (argv, never a shell), or only the
    /// argv with `dry_run`. Nothing is created.
    fn open_artifact_folder(&mut self, kind: ArtifactKind, dry_run: bool) -> Option<LastOpen> {
        let path = self.artifacts.loaded()?.row(kind)?.path.clone();
        let argv = model::open_folder_argv(&path);
        let error = if dry_run {
            None
        } else {
            crate::about_ui::spawn_detached(&argv[0], &[argv[1].as_str()])
                .err()
                .map(|e| format!("{}: {e}", argv[0]))
        };
        let open = LastOpen {
            argv,
            spawned: !dry_run && error.is_none(),
            error: error.clone(),
        };
        if let Some(error) = error {
            let locale = self.prefs.locale();
            self.artifacts.error = Some(LastError {
                kind: Some(kind),
                code: "OPEN_FAILED".into(),
                text: tr_n(locale, Key::ArtifactsErrorOpen, error),
            });
        }
        self.artifacts.last_open = Some(open.clone());
        Some(open)
    }

    /// «Aplicar» of `kind` with the field's text, checked with the protocol's syntax
    /// rules: a refused path becomes the row's inline error and nothing is sent.
    fn check_artifact_dir(&mut self, kind: ArtifactKind) -> ApplyInput {
        let locale = self.prefs.locale();
        let text = self
            .artifacts
            .inputs
            .get(&kind)
            .cloned()
            .unwrap_or_default();
        let input = model::apply_input(locale, kind, &text);
        if let ApplyInput::Invalid(text) = &input {
            self.artifacts.error = Some(LastError {
                kind: Some(kind),
                code: "INVALID_ARGUMENT".into(),
                text: text.clone(),
            });
        }
        input
    }

    /// «Aplicar» of the upload limits with the two fields' text, checked with the
    /// protocol's rules: a refused size becomes the field's inline error and nothing is
    /// sent.
    fn check_upload_limits(&mut self) -> Option<UploadApply> {
        let locale = self.prefs.locale();
        let view = self.artifacts.uploads.clone()?;
        let [file, total] = &self.artifacts.upload_inputs;
        let input = uploads::upload_input(locale, &view, file, total);
        match &input {
            UploadApply::Invalid(field, text) => {
                self.artifacts.upload_error = Some(UploadError {
                    field: Some(*field),
                    code: "INVALID_ARGUMENT".into(),
                    text: text.clone(),
                });
            }
            _ => self.artifacts.upload_error = None,
        }
        Some(input)
    }

    /// «Archivos adjuntos» state (the `uploads` part of the `ui.artifacts` report).
    fn uploads_report(&self) -> Value {
        let locale = self.prefs.locale();
        let data = &self.artifacts;
        let Some(view) = &data.uploads else {
            return json!({"loaded": false});
        };
        json!({
            "loaded": true,
            "maxFileBytes": view.limits.max_file_bytes,
            "maxTotalBytes": view.limits.max_total_bytes,
            "maxFileText": uploads::size_text(locale, view.limits.max_file_bytes),
            "maxTotalText": uploads::size_text(locale, view.limits.max_total_bytes),
            "via": {"maxFileBytes": view.file_via.as_str(), "maxTotalBytes": view.total_via.as_str()},
            "viaText": {
                "maxFileBytes": uploads::via_text(locale, view.file_via, &view.env_file),
                "maxTotalBytes": uploads::via_text(locale, view.total_via, &view.env_total),
            },
            "saved": view.saved,
            "default": view.default,
            "defaultText": uploads::default_text(locale, view.default),
            "overrideText": uploads::override_text(locale, view),
            "inputs": {"maxFile": data.upload_inputs[0], "maxTotal": data.upload_inputs[1]},
            "resetEnabled": view.saved.is_some(),
            "lastError": data.upload_error.as_ref().map(|e| json!({
                "field": e.field.map(UploadField::as_str),
                "code": e.code,
                "text": e.text,
            })),
        })
    }

    /// State of the section (reported to `ui.artifacts`).
    pub(crate) fn artifacts_report(&self) -> Value {
        let locale = self.prefs.locale();
        let data = &self.artifacts;
        let view = data.loaded();
        let ffmpeg = data.ffmpeg();
        let options = model::format_options(locale, &ffmpeg);
        let rows: Vec<Value> = view
            .map(|view| {
                view.rows
                    .iter()
                    .map(|row| {
                        json!({
                            "kind": row.kind.as_str(),
                            "label": model::kind_label(locale, row.kind),
                            "path": row.path,
                            "display": model::ellipsize_middle(&row.path, model::PATH_CHARS),
                            "via": row.via.as_str(),
                            "viaText": model::via_text(locale, row.kind, row.via),
                            "saved": row.saved,
                            "overriddenBy": row.overridden_by.map(|v| v.as_str()),
                            "overrideText": model::override_text(locale, row),
                            "default": row.default,
                            "exists": data.exists.get(&row.kind).copied().unwrap_or(false),
                            "input": data.inputs.get(&row.kind),
                            "resetEnabled": row.saved.is_some(),
                            "group": if model::MEDIA_KINDS.contains(&row.kind) { "media" } else { "data" },
                            "note": model::kind_note(locale, row.kind),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        json!({
            "open": self.view.prefs_open,
            "loaded": view.is_some(),
            "pending": data.view_pending,
            "busy": data.busy > 0,
            "loadError": data.view.as_ref().and_then(|v| v.as_ref().err()),
            "rows": rows,
            "defaults": view.map(|v| json!({
                "format": v.defaults.format.as_str(),
                "codec": v.defaults.codec.as_str(),
                "via": v.defaults_via.as_str(),
            })),
            "options": options.iter().map(|o| json!({
                "id": o.id,
                "format": o.defaults.format.as_str(),
                "codec": o.defaults.codec.as_str(),
                "label": o.label,
                "subtitle": o.subtitle,
                "enabled": o.enabled,
                "reason": o.reason,
                "builtin": o.builtin,
                "selected": view.is_some_and(|v| v.defaults == o.defaults),
            })).collect::<Vec<_>>(),
            "ffmpeg": match &ffmpeg {
                Ffmpeg::Unknown => json!({"loaded": false, "available": false, "reason": null}),
                Ffmpeg::Available => json!({"loaded": true, "available": true, "reason": null}),
                Ffmpeg::Unavailable(why) => json!({"loaded": true, "available": false, "reason": why}),
            },
            "lastError": data.error.as_ref().map(|e| json!({
                "kind": e.kind.map(|k| k.as_str()),
                "code": e.code,
                "text": e.text,
            })),
            "uploads": self.uploads_report(),
            "lastOpen": data.last_open.as_ref().map(|o| json!({
                "argv": o.argv,
                "spawned": o.spawned,
                "error": o.error,
            })),
        })
    }

    /// Desktop-only stdin hook for tests (not protocol): `{"method":"ui.artifacts",
    /// "params":{...}}`. `{}` reports the section; `{open:bool}` opens/closes the
    /// preferences on it (and reads the folders and ffmpeg); `{set:{kind, path}}` types the
    /// path in that row's field and presses «Aplicar» (a path the protocol refuses is shown
    /// inline and nothing is sent; an empty one does nothing); `{reset:kind}` presses
    /// «Restablecer»; `{defaults:{format, codec}|"reset"}` picks a default format (refused
    /// with `OPTION_DISABLED` and the reason while it is disabled); `{openFolder:kind,
    /// dryRun?:bool}` presses «Abrir carpeta» (`dryRun` reports the argv without spawning).
    /// `{uploads:{maxFile?, maxTotal?}}` types sizes (`"500 MB"`, `"4 GB"`) in the
    /// «Archivos adjuntos» fields and presses «Aplicar»; `{uploads:"reset"}` presses its
    /// «Restablecer».
    /// `kind` is `screenshots`, `recordings`, `state`, `har` or `traces` (spec 039). Engine actions run as tasks with
    /// `source:"ui"` and the reply (`artifacts` result + `section`) is printed when they
    /// finish.
    pub(crate) fn ui_artifacts_command(
        &mut self,
        line: &[u8],
        start: Instant,
    ) -> Option<ArtifactsHook> {
        let value: Value = serde_json::from_slice(line).ok()?;
        if value.get("method")?.as_str()? != "ui.artifacts" {
            return None;
        }
        let id = value
            .get("id")
            .and_then(|v| v.as_str())
            .unwrap_or("invalid")
            .to_owned();
        let params = value.get("params").cloned().unwrap_or_default();
        let reply = |id: String, result: Result<Value, CommandError>| {
            Some(ArtifactsHook::Reply(nautaz_protocol::respond(
                id, start, result,
            )))
        };
        let invalid = |id: String, message: &str| {
            reply(id, Err(CommandError::invalid_argument(message.to_owned())))
        };
        let kind_of = |value: Option<&Value>| {
            value
                .and_then(Value::as_str)
                .and_then(ArtifactKind::parse)
                .filter(|kind| model::UI_KINDS.contains(kind))
        };
        let not_ready = || {
            Err(CommandError::new(
                "UI_NOT_READY",
                "folders not loaded yet: send {open:true} and wait for loaded",
            ))
        };
        if let Some(open) = params.get("open") {
            let Some(open) = open.as_bool() else {
                return invalid(id, "open must be a boolean");
            };
            self.view.prefs_request = Some(open);
            if open {
                // Opens on «Grabaciones y capturas» (the search would hide it otherwise).
                self.view.prefs_section = crate::settings_nav::Section::Recordings;
                self.view.prefs_search.clear();
                self.refresh_artifacts();
            }
        }
        if let Some(set) = params.get("set") {
            let Some(kind) = kind_of(set.get("kind")) else {
                return invalid(
                    id,
                    "set.kind must be screenshots, recordings, state, har or traces",
                );
            };
            let Some(path) = set.get("path").and_then(Value::as_str) else {
                return invalid(id, "set.path must be a string");
            };
            if self.artifacts.loaded().is_none() {
                return reply(id, not_ready());
            }
            // As a person would: type in the field, then press «Aplicar».
            self.artifacts.inputs.insert(kind, path.to_owned());
            self.artifacts.edited.insert(kind);
            return match self.check_artifact_dir(kind) {
                ApplyInput::Empty => reply(
                    id,
                    Ok(json!({"sent": false, "section": self.artifacts_report()})),
                ),
                ApplyInput::Invalid(text) => reply(
                    id,
                    Err(with_section(
                        CommandError::invalid_argument(text),
                        self.artifacts_report(),
                    )),
                ),
                ApplyInput::Ready(query) => {
                    self.artifacts.busy += 1;
                    Some(ArtifactsHook::Run(ArtifactsRequest::Query(query), id))
                }
            };
        }
        if let Some(kind) = params.get("reset") {
            let Some(kind) = kind_of(Some(kind)) else {
                return invalid(
                    id,
                    "reset must be screenshots, recordings, state, har or traces",
                );
            };
            self.artifacts.busy += 1;
            return Some(ArtifactsHook::Run(
                ArtifactsRequest::Query(Box::new(model::reset_query(kind))),
                id,
            ));
        }
        if let Some(defaults) = params.get("defaults") {
            let locale = self.prefs.locale();
            let options = model::format_options(locale, &self.artifacts.ffmpeg());
            let option = if defaults.as_str() == Some("reset") {
                options.iter().find(|o| o.builtin)
            } else {
                let format = defaults.get("format").and_then(Value::as_str);
                let codec = defaults.get("codec").and_then(Value::as_str);
                options.iter().find(|o| {
                    Some(o.defaults.format.as_str()) == format
                        && Some(o.defaults.codec.as_str()) == codec
                })
            };
            let Some(option) = option.cloned() else {
                return invalid(
                    id,
                    "defaults must be {format, codec} of an option or \"reset\"",
                );
            };
            if !option.enabled {
                return reply(
                    id,
                    Err(with_section(
                        CommandError::new(
                            "OPTION_DISABLED",
                            option.reason.clone().unwrap_or_default(),
                        ),
                        self.artifacts_report(),
                    )),
                );
            }
            self.artifacts.busy += 1;
            return Some(ArtifactsHook::Run(
                ArtifactsRequest::Query(Box::new(model::defaults_query(option.defaults))),
                id,
            ));
        }
        if let Some(limits) = params.get("uploads") {
            if self.artifacts.uploads.is_none() {
                return reply(id, not_ready());
            }
            if limits.as_str() == Some("reset") {
                self.artifacts.busy += 1;
                return Some(ArtifactsHook::Run(
                    ArtifactsRequest::Query(Box::new(uploads::upload_reset_query())),
                    id,
                ));
            }
            if !limits.is_object() {
                return invalid(id, "uploads must be {maxFile?, maxTotal?} or \"reset\"");
            }
            // As a person would: type in the fields, then press «Aplicar».
            for (index, name) in ["maxFile", "maxTotal"].into_iter().enumerate() {
                if let Some(text) = limits.get(name) {
                    let Some(text) = text.as_str() else {
                        return invalid(id, "uploads.maxFile/maxTotal must be strings");
                    };
                    self.artifacts.upload_inputs[index] = text.to_owned();
                    self.artifacts.upload_edited = true;
                }
            }
            return match self.check_upload_limits() {
                None => reply(id, not_ready()),
                Some(UploadApply::Unchanged) => reply(
                    id,
                    Ok(json!({"sent": false, "section": self.artifacts_report()})),
                ),
                Some(UploadApply::Invalid(_, text)) => reply(
                    id,
                    Err(with_section(
                        CommandError::invalid_argument(text),
                        self.artifacts_report(),
                    )),
                ),
                Some(UploadApply::Ready(query)) => {
                    self.artifacts.busy += 1;
                    Some(ArtifactsHook::Run(ArtifactsRequest::Query(query), id))
                }
            };
        }
        if let Some(kind) = params.get("openFolder") {
            let Some(kind) = kind_of(Some(kind)) else {
                return invalid(
                    id,
                    "openFolder must be screenshots, recordings, state, har or traces",
                );
            };
            let dry_run = params.get("dryRun").and_then(Value::as_bool) == Some(true);
            return match self.open_artifact_folder(kind, dry_run) {
                None => reply(id, not_ready()),
                Some(open) => reply(
                    id,
                    Ok(json!({
                        "argv": open.argv,
                        "spawned": open.spawned,
                        "error": open.error,
                        "section": self.artifacts_report(),
                    })),
                ),
            };
        }
        reply(id, Ok(self.artifacts_report()))
    }

    /// The loaded folders view, or a loading / error line in its place.
    fn artifacts_view(
        &mut self,
        ui: &mut Ui,
        locale: Locale,
        palette: &theme::Theme,
    ) -> Option<DirsView> {
        self.refresh_artifacts();
        match &self.artifacts.view {
            Some(Ok(view)) => Some(view.clone()),
            Some(Err(text)) => {
                small(ui, text, fill(palette.danger));
                None
            }
            None => {
                small(
                    ui,
                    tr(locale, Key::ArtifactsLoading),
                    fill(palette.text_muted),
                );
                None
            }
        }
    }

    /// «Grabaciones y capturas» section of the settings modal: the default recording
    /// format, then the screenshot and recording folders.
    pub(crate) fn recording_rows(&mut self, ui: &mut Ui, locale: Locale, palette: &theme::Theme) {
        crate::prefs_ui::subheading(ui, tr(locale, Key::ArtifactsFormatHeading), palette);
        let Some(view) = self.artifacts_view(ui, locale, palette) else {
            return;
        };
        let busy = self.artifacts.busy > 0;
        let options = model::format_options(locale, &self.artifacts.ffmpeg());
        let mut chosen = None;
        for option in &options {
            let selected = view.defaults == option.defaults;
            let response = format_row(
                ui,
                ui.id().with(("artifacts-format", option.id.as_str())),
                option,
                selected,
                option.enabled && !busy,
                palette,
            );
            if selected {
                self.claim_first_focus(&response);
            }
            if response.clicked() && !selected {
                chosen = Some(option.defaults);
            }
        }
        if let Some(error) = self.artifacts.error.as_ref().filter(|e| e.kind.is_none()) {
            small(ui, &error.text.clone(), fill(palette.danger));
        }
        if let Some(defaults) = chosen {
            self.submit_artifacts(
                ArtifactsRequest::Query(Box::new(model::defaults_query(defaults))),
                None,
            );
        }
        crate::prefs_ui::subheading(ui, tr(locale, Key::SettingsFoldersHeading), palette);
        self.dir_rows(ui, locale, palette, &view, &model::MEDIA_KINDS, busy);
    }

    /// Spec 039 (R3): state files, HAR files and traces («Datos y archivos»).
    pub(crate) fn data_dir_rows(&mut self, ui: &mut Ui, locale: Locale, palette: &theme::Theme) {
        let Some(view) = self.artifacts_view(ui, locale, palette) else {
            return;
        };
        let busy = self.artifacts.busy > 0;
        self.dir_rows(ui, locale, palette, &view, &model::DATA_KINDS, busy);
    }

    fn dir_rows(
        &mut self,
        ui: &mut Ui,
        locale: Locale,
        palette: &theme::Theme,
        view: &DirsView,
        kinds: &[ArtifactKind],
        busy: bool,
    ) {
        let rows: Vec<model::DirRow> = view
            .rows
            .iter()
            .filter(|row| kinds.contains(&row.kind))
            .cloned()
            .collect();
        for (index, row) in rows.iter().enumerate() {
            if index > 0 {
                crate::prefs_ui::row_divider(ui, palette);
                ui.add_space(8.0);
            }
            self.artifact_dir_row(ui, locale, palette, row, busy);
        }
    }

    /// One folder row: name and origin, effective path, override warning, field,
    /// «Aplicar» / «Abrir carpeta» / «Restablecer» and its refused change.
    fn artifact_dir_row(
        &mut self,
        ui: &mut Ui,
        locale: Locale,
        palette: &theme::Theme,
        row: &model::DirRow,
        busy: bool,
    ) {
        let muted = fill(palette.text_muted);
        let kind = row.kind;
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(model::kind_label(locale, kind))
                    .size(13.0)
                    .family(family(FAMILY_SEMIBOLD))
                    .color(fill(palette.text)),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new(model::via_text(locale, kind, row.via))
                        .size(11.0)
                        .family(family(FAMILY_REGULAR))
                        .color(muted),
                );
            });
        });
        ui.add(
            egui::Label::new(
                RichText::new(model::ellipsize_middle(&row.path, model::PATH_CHARS))
                    .size(12.0)
                    .family(family(FAMILY_REGULAR))
                    .color(fill(palette.text)),
            )
            .truncate(),
        )
        .on_hover_text(&row.path);
        if let Some(note) = model::kind_note(locale, kind) {
            small(ui, note, muted);
        }
        if let Some(text) = model::override_text(locale, row) {
            crate::session_ui::warning_line(ui, &text, palette);
        }
        let input = self.artifacts.inputs.entry(kind).or_default();
        let field = ui.add(
            egui::TextEdit::singleline(input)
                .id_salt(("artifacts-dir", kind.as_str()))
                .hint_text(tr(locale, Key::ArtifactsPathHint))
                .desired_width(f32::INFINITY)
                .margin(Margin::symmetric(8, 5)),
        );
        self.claim_first_focus(&field);
        if field.changed() {
            self.artifacts.edited.insert(kind);
        }
        let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let exists = self.artifacts.exists.get(&kind).copied().unwrap_or(false);
        let mut apply = enter && !busy;
        let mut open = false;
        let mut reset = false;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            apply |= tool_button(
                ui,
                None,
                tr(locale, Key::ArtifactsApply),
                !busy,
                !busy,
                tr(locale, Key::ArtifactsApplyTooltip),
                palette,
                true,
            )
            .clicked();
            open = tool_button(
                ui,
                None,
                tr(locale, Key::ArtifactsOpenFolder),
                false,
                exists,
                tr(
                    locale,
                    if exists {
                        Key::ArtifactsOpenTooltip
                    } else {
                        Key::ArtifactsMissingFolder
                    },
                ),
                palette,
                false,
            )
            .clicked();
            let can_reset = row.saved.is_some() && !busy;
            let reset_tip = if row.saved.is_some() {
                tr_n(locale, Key::ArtifactsResetTooltip, &row.default)
            } else {
                tr(locale, Key::ArtifactsResetNothing).to_owned()
            };
            reset = tool_button(
                ui,
                None,
                tr(locale, Key::ArtifactsReset),
                false,
                can_reset,
                &reset_tip,
                palette,
                false,
            )
            .clicked();
        });
        if apply && let ApplyInput::Ready(query) = self.check_artifact_dir(kind) {
            self.submit_artifacts(ArtifactsRequest::Query(query), None);
        }
        if open {
            self.open_artifact_folder(kind, false);
        }
        if reset {
            self.submit_artifacts(
                ArtifactsRequest::Query(Box::new(model::reset_query(kind))),
                None,
            );
        }
        if let Some(error) = self
            .artifacts
            .error
            .as_ref()
            .filter(|e| e.kind == Some(kind))
        {
            small(ui, &error.text.clone(), fill(palette.danger));
        }
        ui.add_space(8.0);
    }
}

impl Viewer {
    /// «Archivos adjuntos» rows of the preferences panel: two size fields (per file, per
    /// upload) with where each limit comes from, the defaults, «Aplicar» and
    /// «Restablecer».
    pub(crate) fn upload_limit_rows(
        &mut self,
        ui: &mut Ui,
        locale: Locale,
        palette: &theme::Theme,
    ) {
        let muted = fill(palette.text_muted);
        small(ui, tr(locale, Key::UploadsIntro), muted);
        let Some(view) = self.artifacts.uploads.clone() else {
            if self.artifacts.loaded().is_none() {
                small(ui, tr(locale, Key::ArtifactsLoading), muted);
            }
            return;
        };
        let busy = self.artifacts.busy > 0;
        let mut enter = false;
        for (index, field, label, via, env) in [
            (
                0,
                UploadField::File,
                Key::UploadsPerFile,
                view.file_via,
                &view.env_file,
            ),
            (
                1,
                UploadField::Total,
                Key::UploadsTotal,
                view.total_via,
                &view.env_total,
            ),
        ] {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(tr(locale, label))
                        .size(13.0)
                        .family(family(FAMILY_SEMIBOLD))
                        .color(fill(palette.text)),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        RichText::new(uploads::via_text(locale, via, env))
                            .size(11.0)
                            .family(family(FAMILY_REGULAR))
                            .color(muted),
                    );
                });
            });
            let input = &mut self.artifacts.upload_inputs[index];
            let response = ui.add(
                egui::TextEdit::singleline(input)
                    .id_salt(("upload-limit", field.as_str()))
                    .hint_text(tr(locale, Key::UploadsSizeHint))
                    .desired_width(f32::INFINITY)
                    .margin(Margin::symmetric(8, 5)),
            );
            if response.changed() {
                self.artifacts.upload_edited = true;
            }
            enter |= response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if let Some(error) = self
                .artifacts
                .upload_error
                .as_ref()
                .filter(|e| e.field == Some(field))
            {
                small(ui, &error.text.clone(), fill(palette.danger));
            }
        }
        if let Some(text) = uploads::override_text(locale, &view) {
            crate::session_ui::warning_line(ui, &text, palette);
        }
        small(ui, &uploads::default_text(locale, view.default), muted);
        let mut apply = enter && !busy;
        let mut reset = false;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            apply |= tool_button(
                ui,
                None,
                tr(locale, Key::ArtifactsApply),
                !busy,
                !busy,
                tr(locale, Key::UploadsApplyTooltip),
                palette,
                true,
            )
            .clicked();
            let can_reset = view.saved.is_some() && !busy;
            let reset_tip = if view.saved.is_some() {
                tr_n(
                    locale,
                    Key::UploadsResetTooltip,
                    format!(
                        "{} / {}",
                        uploads::size_text(locale, view.default.max_file_bytes),
                        uploads::size_text(locale, view.default.max_total_bytes)
                    ),
                )
            } else {
                tr(locale, Key::UploadsResetNothing).to_owned()
            };
            reset = tool_button(
                ui,
                None,
                tr(locale, Key::ArtifactsReset),
                false,
                can_reset,
                &reset_tip,
                palette,
                false,
            )
            .clicked();
        });
        if apply && let Some(UploadApply::Ready(query)) = self.check_upload_limits() {
            self.submit_artifacts(ArtifactsRequest::Query(query), None);
        }
        if reset {
            self.submit_artifacts(
                ArtifactsRequest::Query(Box::new(uploads::upload_reset_query())),
                None,
            );
        }
        if let Some(error) = self
            .artifacts
            .upload_error
            .as_ref()
            .filter(|e| e.field.is_none())
        {
            small(ui, &error.text.clone(), fill(palette.danger));
        }
    }
}

fn with_section(mut error: CommandError, section: Value) -> CommandError {
    let mut details = error.details.take().unwrap_or_else(|| json!({}));
    if let Some(map) = details.as_object_mut() {
        map.insert("section".into(), section);
    }
    error.with_details(details)
}

fn print_response(response: &Response) {
    if let Ok(line) = serde_json::to_string(response) {
        println!("{line}");
    }
}
