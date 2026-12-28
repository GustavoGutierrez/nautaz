//! Spec 052 (C03, C10, C13): stored credentials in the window — the «Credenciales»
//! settings section (list, add, edit, delete with an inline confirmation), the space
//! menu's toggle of `policy credentials`, the panel chip «Sesión: <name>» and the
//! `ui.credentials` stdin hook.
//!
//! The section writes the sealed vault in-process, exactly like `nautaz credentials`:
//! the person's own channel, never the socket nor MCP. Every vault operation runs on a
//! worker thread (the Secret Service answers over D-Bus) and hands its result back
//! through a channel polled each frame. Values never reach the screen, the hook or a
//! log: the password and TOTP fields are masked, an edit starts them empty (the stored
//! value stays unless a new one is typed), and the typed text is wiped after saving or
//! cancelling, together with the text fields' egui state (their undo history).
//!
//! The policy toggle runs `policy {credentials}` through the host like the other menu
//! actions of spec 042-B (`source:"ui"`, leases honoured): only the person enables it.

use crate::credentials_i18n::{CredKey, tr_cred, tr_cred_n};
use crate::credentials_model::{self as model, CredentialRow, Form, FormError};
use crate::i18n::{Key, Locale, tr};
use crate::shell::tool_button;
use crate::supervision_ui::Purpose;
use crate::{FAMILY_REGULAR, FAMILY_SEMIBOLD, Viewer, family, fill};
use eframe::egui::{self, FontFamily, Margin, RichText, Ui};
use nautaz_import::credentials::CredentialStore;
use nautaz_protocol::{Command, CommandError, Response, respond};
use nautaz_theme as theme;
use serde_json::{Value, json};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// Exact egui ids of the secret fields (their state is dropped after use).
const PASSWORD_ID: &str = "credentials-password";
const TOTP_ID: &str = "credentials-totp";
/// The section re-reads the vault at most this often while it shows (CLI edits).
const REFRESH: Duration = Duration::from_secs(10);

/// One vault operation of the worker.
enum Work {
    List,
    Load(String),
    Save(Box<Form>),
    Delete(String),
}

impl Work {
    fn label(&self) -> &'static str {
        match self {
            Work::List => "list",
            Work::Load(_) => "load",
            Work::Save(_) => "save",
            Work::Delete(_) => "delete",
        }
    }
}

/// What the worker hands back (never a value except the edit form, which carries no
/// secret).
enum Outcome {
    Listed {
        rows: Vec<CredentialRow>,
        path: String,
    },
    Loaded(Box<Form>),
    Saved {
        name: String,
        rows: Vec<CredentialRow>,
        path: String,
    },
    Deleted {
        name: String,
        rows: Vec<CredentialRow>,
        path: String,
    },
    FormFailed(FormError),
    Failed(CommandError),
}

/// Runs one operation against the user's vault (worker thread).
fn run(work: Work, version: &str) -> Outcome {
    let store = match CredentialStore::open_default(&|name| std::env::var(name).ok(), version) {
        Ok(store) => store,
        Err(error) => return Outcome::Failed(error),
    };
    let path = store.path().display().to_string();
    let listed = |store: &CredentialStore| -> Result<Vec<CredentialRow>, CommandError> {
        Ok(model::rows(&store.load()?, &store.last_used()))
    };
    let result = (|| -> Result<Outcome, CommandError> {
        Ok(match work {
            Work::List => Outcome::Listed {
                rows: listed(&store)?,
                path,
            },
            Work::Load(name) => {
                let vault = store.load()?;
                match vault.get(&name) {
                    Some(credential) => Outcome::Loaded(Box::new(Form::edit(credential))),
                    None => Outcome::Failed(nautaz_protocol::credential_not_found(&name)),
                }
            }
            Work::Save(form) => {
                let mut vault = store.load()?;
                let credential = match model::build(&form, &vault) {
                    Ok(credential) => credential,
                    Err(error) => return Ok(Outcome::FormFailed(error)),
                };
                let name = credential.name.clone();
                if let Err(error) = vault.upsert(credential) {
                    return Ok(Outcome::FormFailed(FormError::Other(error.message)));
                }
                store.save(&vault)?;
                Outcome::Saved {
                    name,
                    rows: model::rows(&vault, &store.last_used()),
                    path,
                }
            }
            Work::Delete(name) => {
                let mut vault = store.load()?;
                if !vault.remove(&name) {
                    return Ok(Outcome::Failed(nautaz_protocol::credential_not_found(
                        &name,
                    )));
                }
                store.save(&vault)?;
                store.forget_use(&name)?;
                Outcome::Deleted {
                    name,
                    rows: model::rows(&vault, &store.last_used()),
                    path,
                }
            }
        })
    })();
    result.unwrap_or_else(Outcome::Failed)
}

/// State of the «Credenciales» section (memory only).
#[derive(Default)]
pub(crate) struct CredentialsUi {
    pub rows: Vec<CredentialRow>,
    pub path: Option<String>,
    /// `CREDENTIALS_UNAVAILABLE` (or an unreadable vault): its reason.
    pub unavailable: Option<String>,
    /// The last failed operation.
    pub error: Option<String>,
    /// The last finished change («Credencial … guardada»).
    pub notice: Option<String>,
    pub form: Option<Form>,
    pub form_error: Option<FormError>,
    pub confirm_delete: Option<String>,
    /// `(space, message)` of a failed policy toggle.
    pub policy_error: Option<(String, String)>,
    /// The operation the worker runs (`list`, `load`, `save`, `delete`).
    busy: Option<&'static str>,
    loaded: Option<Instant>,
    rx: Option<mpsc::Receiver<Outcome>>,
    /// Drop the secret fields' egui state on the next frame.
    forget_fields: bool,
    /// Bring a new form error into view.
    scroll_to_error: bool,
}

/// What a `ui.credentials` line asks.
#[allow(clippy::large_enum_variant)] // one per stdin line; short-lived
pub(crate) enum CredentialsHook {
    Reply(Response),
    /// Run the policy toggle as a task; the response (the report) is printed right away.
    Run(Command, Purpose, Response),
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

fn field_label(ui: &mut Ui, text: &str, palette: &theme::Theme) {
    ui.add_space(6.0);
    ui.label(
        RichText::new(text)
            .size(13.0)
            .family(family(FAMILY_SEMIBOLD))
            .color(fill(palette.text)),
    );
}

impl Viewer {
    /// Starts a vault operation unless one runs (`false` then).
    fn start_credentials(&mut self, ctx: &egui::Context, work: Work) -> bool {
        if self.credentials.busy.is_some() {
            return false;
        }
        self.credentials.busy = Some(work.label());
        let (tx, rx) = mpsc::channel();
        self.credentials.rx = Some(rx);
        let version = crate::prefs_ui::version();
        let ctx = ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("nautaz-credentials".into())
            .spawn(move || {
                let _ = tx.send(run(work, version));
                ctx.request_repaint();
            });
        if spawned.is_err() {
            self.credentials.busy = None;
            self.credentials.rx = None;
            self.credentials.error = Some("cannot start the credentials worker".into());
            return false;
        }
        true
    }

    /// Applies a finished vault operation (every frame).
    pub(crate) fn poll_credentials(&mut self, ctx: &egui::Context) {
        if std::mem::take(&mut self.credentials.forget_fields) {
            for id in [PASSWORD_ID, TOTP_ID] {
                ctx.data_mut(|data| {
                    data.remove::<egui::text_edit::TextEditState>(egui::Id::new(id))
                });
            }
        }
        let Some(rx) = &self.credentials.rx else {
            return;
        };
        let outcome = match rx.try_recv() {
            Ok(outcome) => outcome,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.credentials.rx = None;
                self.credentials.busy = None;
                return;
            }
        };
        self.credentials.rx = None;
        self.credentials.busy = None;
        self.credentials.loaded = Some(Instant::now());
        let locale = self.prefs.locale();
        let ui = &mut self.credentials;
        match outcome {
            Outcome::Listed { rows, path } => {
                ui.rows = rows;
                ui.path = Some(path);
                ui.unavailable = None;
            }
            Outcome::Loaded(form) => {
                ui.form = Some(*form);
                ui.form_error = None;
                ui.error = None;
                ui.notice = None;
                ui.confirm_delete = None;
            }
            Outcome::Saved { name, rows, path } => {
                ui.rows = rows;
                ui.path = Some(path);
                ui.unavailable = None;
                ui.error = None;
                ui.form = None; // wiped on drop
                ui.form_error = None;
                ui.forget_fields = true;
                ui.notice = Some(tr_cred_n(locale, CredKey::Saved, &name));
            }
            Outcome::Deleted { name, rows, path } => {
                ui.rows = rows;
                ui.path = Some(path);
                ui.error = None;
                ui.confirm_delete = None;
                ui.notice = Some(tr_cred_n(locale, CredKey::Deleted, &name));
            }
            Outcome::FormFailed(error) => {
                ui.form_error = Some(error);
                ui.scroll_to_error = true;
            }
            Outcome::Failed(error) => {
                if matches!(
                    error.code.as_str(),
                    "CREDENTIALS_UNAVAILABLE" | "CREDENTIALS_FILE_INVALID"
                ) {
                    ui.unavailable = Some(error.message);
                    ui.rows.clear();
                } else {
                    ui.error = Some(format!("{}: {}", error.code, error.message));
                }
            }
        }
        ctx.request_repaint();
    }

    /// Closes the form and wipes what was typed in it.
    fn close_credentials_form(&mut self) {
        self.credentials.form = None;
        self.credentials.form_error = None;
        self.credentials.forget_fields = true;
    }

    fn save_credentials_form(&mut self, ctx: &egui::Context) -> bool {
        let Some(form) = self.credentials.form.clone() else {
            return false;
        };
        self.credentials.form_error = None;
        self.credentials.notice = None;
        self.start_credentials(ctx, Work::Save(Box::new(form)))
    }

    /// Settings «Credenciales».
    pub(crate) fn credentials_section(
        &mut self,
        ui: &mut Ui,
        locale: Locale,
        palette: &theme::Theme,
    ) {
        let ctx = ui.ctx().clone();
        let stale = self
            .credentials
            .loaded
            .is_none_or(|at| at.elapsed() > REFRESH);
        if stale && self.credentials.busy.is_none() && self.credentials.form.is_none() {
            self.start_credentials(&ctx, Work::List);
        }
        let muted = fill(palette.text_muted);
        small(ui, tr_cred(locale, CredKey::Intro), muted);
        ui.add_space(4.0);
        crate::session_ui::warning_line(ui, tr_cred(locale, CredKey::TestOnly), palette);
        ui.add_space(8.0);
        if let Some(reason) = &self.credentials.unavailable {
            crate::session_ui::warning_line(ui, tr_cred(locale, CredKey::Unavailable), palette);
            ui.add(
                egui::Label::new(
                    RichText::new(format!("CREDENTIALS_UNAVAILABLE: {reason}"))
                        .size(12.0)
                        .family(FontFamily::Monospace)
                        .color(muted),
                )
                .wrap(),
            );
            return;
        }
        if let Some(error) = &self.credentials.error {
            crate::session_ui::warning_line(ui, error, palette);
        }
        if let Some(notice) = &self.credentials.notice {
            small(ui, notice, fill(palette.text));
        }
        if self.credentials.form.is_some() {
            self.credentials_form(ui, locale, palette);
        } else {
            let enabled = self.credentials.busy.is_none();
            let add = tool_button(
                ui,
                None,
                tr_cred(locale, CredKey::Add),
                enabled,
                enabled,
                tr_cred(locale, CredKey::Add),
                palette,
                true,
            );
            self.claim_first_focus(&add);
            if add.clicked() {
                self.credentials.form = Some(Form::add());
                self.credentials.notice = None;
                self.credentials.confirm_delete = None;
            }
        }
        ui.add_space(8.0);
        if self.credentials.rows.is_empty() {
            let text = if self.credentials.busy == Some("list") {
                CredKey::Loading
            } else {
                CredKey::Empty
            };
            small(ui, tr_cred(locale, text), muted);
        }
        let now = nautaz_protocol::unix_time_ms();
        let mut edit: Option<String> = None;
        let mut delete: Option<(String, bool)> = None;
        let free = self.credentials.busy.is_none() && self.credentials.form.is_none();
        for row in self.credentials.rows.clone() {
            crate::prefs_ui::row_divider(ui, palette);
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.set_width((ui.available_width() - 190.0).max(120.0));
                    ui.add(
                        egui::Label::new(
                            RichText::new(&row.name)
                                .size(14.0)
                                .family(family(FAMILY_SEMIBOLD))
                                .color(fill(palette.text)),
                        )
                        .truncate(),
                    );
                    ui.add(
                        egui::Label::new(
                            RichText::new(row.origins.join("  "))
                                .size(12.0)
                                .family(FontFamily::Monospace)
                                .color(muted),
                        )
                        .wrap(),
                    );
                    small(ui, &model::row_detail(locale, &row, now), muted);
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let label = tr_cred(locale, CredKey::Delete);
                    if tool_button(ui, None, label, false, free, label, palette, false).clicked() {
                        delete = Some((row.name.clone(), false));
                    }
                    let label = tr_cred(locale, CredKey::Edit);
                    if tool_button(ui, None, label, false, free, label, palette, false).clicked() {
                        edit = Some(row.name.clone());
                    }
                });
            });
            if self.credentials.confirm_delete.as_deref() == Some(row.name.as_str()) {
                ui.add_space(4.0);
                crate::session_ui::warning_line(
                    ui,
                    &tr_cred_n(locale, CredKey::DeleteConfirm, &row.name),
                    palette,
                );
                ui.horizontal(|ui| {
                    let label = tr_cred(locale, CredKey::Delete);
                    if tool_button(ui, None, label, true, true, label, palette, true).clicked() {
                        delete = Some((row.name.clone(), true));
                    }
                    let label = tr(locale, Key::ConfirmCancel);
                    if tool_button(ui, None, label, false, true, label, palette, false).clicked() {
                        self.credentials.confirm_delete = None;
                    }
                });
            }
            ui.add_space(8.0);
        }
        if let Some(path) = &self.credentials.path {
            ui.add_space(6.0);
            small(ui, &tr_cred_n(locale, CredKey::FilePath, path), muted);
        }
        if let Some(name) = edit {
            self.credentials.notice = None;
            self.start_credentials(&ctx, Work::Load(name));
        }
        match delete {
            Some((name, true)) => {
                self.credentials.notice = None;
                self.start_credentials(&ctx, Work::Delete(name));
            }
            Some((name, false)) => self.credentials.confirm_delete = Some(name),
            None => {}
        }
    }

    fn credentials_form(&mut self, ui: &mut Ui, locale: Locale, palette: &theme::Theme) {
        let ctx = ui.ctx().clone();
        let muted = fill(palette.text_muted);
        let busy = self.credentials.busy.is_some();
        let Some(form) = self.credentials.form.as_mut() else {
            return;
        };
        let editing = form.editing();
        ui.label(
            RichText::new(if editing {
                tr_cred_n(locale, CredKey::EditTitle, &form.name)
            } else {
                tr_cred(locale, CredKey::AddTitle).to_owned()
            })
            .size(15.0)
            .family(family(crate::FAMILY_BOLD))
            .color(fill(palette.text)),
        );
        let width = ui.available_width().min(420.0);
        field_label(ui, tr_cred(locale, CredKey::Name), palette);
        let name = ui.add_enabled(
            !editing,
            egui::TextEdit::singleline(&mut form.name)
                .id_salt("credentials-name")
                .hint_text("staging-admin")
                .desired_width(width)
                .margin(Margin::symmetric(8, 5)),
        );
        small(ui, tr_cred(locale, CredKey::NameRule), muted);
        field_label(ui, tr_cred(locale, CredKey::Origins), palette);
        ui.add(
            egui::TextEdit::multiline(&mut form.origins)
                .id_salt("credentials-origins")
                .hint_text("https://staging.example.com")
                .font(egui::TextStyle::Monospace)
                .desired_rows(2)
                .desired_width(width)
                .margin(Margin::symmetric(8, 5)),
        );
        small(ui, tr_cred(locale, CredKey::OriginsHint), muted);
        field_label(ui, tr_cred(locale, CredKey::Username), palette);
        ui.add(
            egui::TextEdit::singleline(&mut form.username)
                .id_salt("credentials-username")
                .desired_width(width)
                .margin(Margin::symmetric(8, 5)),
        );
        field_label(ui, tr_cred(locale, CredKey::Password), palette);
        let mut password = egui::TextEdit::singleline(&mut form.password)
            .id(egui::Id::new(PASSWORD_ID))
            .password(true)
            .desired_width(width)
            .margin(Margin::symmetric(8, 5));
        if editing {
            password = password.hint_text(tr_cred(locale, CredKey::PasswordKeep));
        }
        ui.add(password);
        small(ui, tr_cred(locale, CredKey::PasswordHint), muted);
        field_label(ui, tr_cred(locale, CredKey::TotpSecret), palette);
        let mut totp = egui::TextEdit::singleline(&mut form.totp_secret)
            .id(egui::Id::new(TOTP_ID))
            .password(true)
            .desired_width(width)
            .margin(Margin::symmetric(8, 5));
        if form.has_totp {
            totp = totp.hint_text(tr_cred(locale, CredKey::TotpKeep));
        }
        ui.add_enabled(!form.remove_totp, totp);
        if form.has_totp {
            ui.checkbox(&mut form.remove_totp, tr_cred(locale, CredKey::RemoveTotp));
        }
        small(ui, tr_cred(locale, CredKey::TotpHint), muted);
        field_label(ui, tr_cred(locale, CredKey::Note), palette);
        ui.add(
            egui::TextEdit::multiline(&mut form.note)
                .id_salt("credentials-note")
                .desired_rows(2)
                .desired_width(width)
                .margin(Margin::symmetric(8, 5)),
        );
        small(ui, tr_cred(locale, CredKey::NoteHint), muted);
        ui.add_space(6.0);
        small(
            ui,
            tr_cred(
                locale,
                if form.has_recipe {
                    CredKey::RecipeKept
                } else {
                    CredKey::RecipeNone
                },
            ),
            muted,
        );
        let ready = form.ready() && !busy;
        if let Some(error) = &self.credentials.form_error {
            ui.add_space(4.0);
            let shown = ui
                .scope(|ui| crate::session_ui::warning_line(ui, &error.text(locale), palette))
                .response;
            // A failed save shows its reason (it may sit below the fold).
            if std::mem::take(&mut self.credentials.scroll_to_error) {
                shown.scroll_to_me(Some(egui::Align::Center));
            }
        }
        ui.add_space(8.0);
        let mut save = false;
        let mut cancel = false;
        ui.horizontal(|ui| {
            let label = if self.credentials.busy == Some("save") {
                tr_cred(locale, CredKey::Saving)
            } else {
                tr_cred(locale, CredKey::Save)
            };
            save = tool_button(ui, None, label, ready, ready, label, palette, true).clicked();
            let label = tr(locale, Key::ConfirmCancel);
            cancel = tool_button(ui, None, label, false, true, label, palette, false).clicked();
        });
        if !editing {
            self.claim_first_focus(&name);
        }
        if save {
            self.save_credentials_form(&ctx);
        } else if cancel {
            self.close_credentials_form();
        }
    }

    /// The panel chip of a space's latest sign-in (`status.credentialSession`).
    pub(crate) fn credentials_chip(
        &self,
        space: &crate::shell::SpaceView,
        locale: Locale,
    ) -> Option<model::LoginChip> {
        model::chip(
            locale,
            space.credential_session.as_ref(),
            nautaz_protocol::unix_time_ms(),
        )
    }

    /// The space menu's toggle: `policy {space, credentials}` as the person's action.
    pub(crate) fn submit_credentials_policy(&mut self, space: String, allow: bool) {
        if let Some(command) = policy_command(&space, allow) {
            self.credentials.policy_error = None;
            self.submit_supervision(command, Purpose::CredentialsPolicy(space));
        }
    }

    /// Result of the toggle (an error shows in that space's menu).
    pub(crate) fn finish_credentials_policy(
        &mut self,
        space: String,
        result: &Result<Value, CommandError>,
    ) {
        self.credentials.policy_error = result
            .as_ref()
            .err()
            .map(|error| (space, format!("{}: {}", error.code, error.message)));
    }

    /// The policy error of `space`, if its last toggle failed.
    pub(crate) fn credentials_policy_error(&self, space: &str) -> Option<String> {
        self.credentials
            .policy_error
            .as_ref()
            .filter(|(s, _)| s == space)
            .map(|(_, message)| message.clone())
    }

    /// Per drawn panel: the sign-in chip and whether the policy allows credentials
    /// (`ui.view`).
    pub(crate) fn credentials_view(&self, locale: Locale) -> Value {
        let now = nautaz_protocol::unix_time_ms();
        let map: serde_json::Map<String, Value> = self
            .view
            .placed
            .iter()
            .map(|(space, _)| {
                let found = self.engine_view.surfaces.iter().find_map(|shared| {
                    let surface = shared.lock().unwrap();
                    (surface.state().id == *space).then(|| {
                        (
                            surface.state().credential_session.clone(),
                            surface.state().policies.credentials
                                == nautaz_protocol::CredentialsPolicy::Allow,
                        )
                    })
                });
                let (session, allowed) = found.unwrap_or((None, false));
                let chip = model::chip(locale, session.as_ref(), now).map(
                    |c| json!({"label": c.label, "tooltip": c.tooltip, "verified": c.verified}),
                );
                (space.clone(), json!({"allowed": allowed, "chip": chip}))
            })
            .collect();
        Value::Object(map)
    }

    /// What the `ui.credentials` hook reports: names, origins and flags, never a value.
    pub(crate) fn credentials_report(&self) -> Value {
        let locale = self.prefs.locale();
        let c = &self.credentials;
        json!({
            "rows": c.rows.iter().map(|r| json!({
                "name": r.name,
                "origins": r.origins,
                "totp": r.totp,
                "recipe": r.recipe,
                "lastUsedMs": r.last_used,
            })).collect::<Vec<_>>(),
            "path": c.path,
            "unavailable": c.unavailable,
            "error": c.error,
            "notice": c.notice,
            "busy": c.busy,
            "form": c.form.as_ref().map(|f| f.report(locale, c.form_error.as_ref())),
            "confirmDelete": c.confirm_delete,
            "policyError": c.policy_error.as_ref().map(|(space, message)| json!({"space": space, "message": message})),
        })
    }

    /// Desktop-only stdin hook (tests and demos; not protocol).
    /// `{"method":"ui.credentials","params":{...}}` with at most one of:
    /// - `open: true` — opens Settings on «Credenciales»; `refresh: true` — re-reads the vault;
    /// - `add: true` — «Añadir credencial»; `edit: name` — the row's «Editar»;
    /// - `set: {name?, origins?: [..] | "text", username?, password?, totp?, removeTotp?,
    ///   note?}` — types into the open form (the values never come back);
    /// - `save: true` — «Guardar»; `cancel: true` — «Cancelar»;
    /// - `delete: name` — the row's «Eliminar» (opens the confirmation); `confirmDelete:
    ///   name` — the confirmation's «Eliminar»; `cancelDelete: true`;
    /// - `policy: {space, allow}` — the space menu's credentials toggle (a task).
    ///
    /// Without params it reports. Vault operations run on the worker: poll until `busy`
    /// is `null`.
    pub(crate) fn ui_credentials_command(
        &mut self,
        ctx: &egui::Context,
        line: &[u8],
        start: Instant,
    ) -> Option<CredentialsHook> {
        let value: Value = serde_json::from_slice(line).ok()?;
        if value.get("method")?.as_str()? != "ui.credentials" {
            return None;
        }
        let id = value["id"].as_str().unwrap_or("invalid").to_owned();
        let params = value.get("params").cloned().unwrap_or_default();
        let result = self.credentials_hook(ctx, &params);
        if let Ok(Some((command, purpose))) = result {
            let mut report = self.credentials_report();
            report["submitted"] = json!(true);
            return Some(CredentialsHook::Run(
                command,
                purpose,
                respond(id, start, Ok::<_, String>(report)),
            ));
        }
        let reply = result.map(|_| self.credentials_report());
        Some(CredentialsHook::Reply(respond(id, start, reply)))
    }

    fn credentials_hook(
        &mut self,
        ctx: &egui::Context,
        params: &Value,
    ) -> Result<Option<(Command, Purpose)>, String> {
        let started = |ok: bool| {
            if ok {
                Ok(None)
            } else {
                Err("busy: a vault operation is running".to_owned())
            }
        };
        if params["open"].as_bool() == Some(true) {
            self.view.prefs_section = crate::settings_nav::Section::Credentials;
            self.view.prefs_search.clear();
            self.view.prefs_request = Some(true);
            return Ok(None);
        }
        if params["refresh"].as_bool() == Some(true) {
            return started(self.start_credentials(ctx, Work::List));
        }
        if params["add"].as_bool() == Some(true) {
            self.close_credentials_form();
            self.credentials.form = Some(Form::add());
            self.credentials.notice = None;
            return Ok(None);
        }
        if let Some(name) = params["edit"].as_str() {
            self.credentials.notice = None;
            return started(self.start_credentials(ctx, Work::Load(name.to_owned())));
        }
        if let Some(set) = params.get("set") {
            let Some(form) = self.credentials.form.as_mut() else {
                return Err("no form is open (add or edit first)".into());
            };
            if let Some(name) = set["name"].as_str()
                && !form.editing()
            {
                form.name = name.to_owned();
            }
            match &set["origins"] {
                Value::String(text) => form.origins = text.clone(),
                Value::Array(list) => {
                    form.origins = list
                        .iter()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join("\n")
                }
                _ => {}
            }
            if let Some(username) = set["username"].as_str() {
                form.username = username.to_owned();
            }
            if let Some(password) = set["password"].as_str() {
                form.password.clear();
                form.password.push_str(password);
            }
            if let Some(totp) = set["totp"].as_str() {
                form.totp_secret.clear();
                form.totp_secret.push_str(totp);
            }
            if let Some(remove) = set["removeTotp"].as_bool() {
                form.remove_totp = remove;
            }
            if let Some(note) = set["note"].as_str() {
                form.note = note.to_owned();
            }
            self.credentials.form_error = None;
            return Ok(None);
        }
        if params["save"].as_bool() == Some(true) {
            if self.credentials.form.is_none() {
                return Err("no form is open".into());
            }
            return started(self.save_credentials_form(ctx));
        }
        if params["cancel"].as_bool() == Some(true) {
            self.close_credentials_form();
            return Ok(None);
        }
        if let Some(name) = params["delete"].as_str() {
            self.credentials.confirm_delete = Some(name.to_owned());
            return Ok(None);
        }
        if params["cancelDelete"].as_bool() == Some(true) {
            self.credentials.confirm_delete = None;
            return Ok(None);
        }
        if let Some(name) = params["confirmDelete"].as_str() {
            if self.credentials.confirm_delete.as_deref() != Some(name) {
                return Err("press delete on that row first (the confirmation is not open)".into());
            }
            self.credentials.notice = None;
            return started(self.start_credentials(ctx, Work::Delete(name.to_owned())));
        }
        if let Some(policy) = params.get("policy") {
            let space = policy["space"].as_str().unwrap_or_default().to_owned();
            let allow = policy["allow"].as_bool() != Some(false);
            let command = policy_command(&space, allow).ok_or("invalid policy params")?;
            self.credentials.policy_error = None;
            return Ok(Some((command, Purpose::CredentialsPolicy(space))));
        }
        Ok(None)
    }
}

fn policy_command(space: &str, allow: bool) -> Option<Command> {
    serde_json::from_value(json!({
        "method": "policy",
        "params": model::policy_params(space, allow),
    }))
    .ok()
}
