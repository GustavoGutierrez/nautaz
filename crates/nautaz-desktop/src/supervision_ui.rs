//! Spec 042-B: supervision in the window — the «who acts» chip of each space, the
//! «Agentes» settings section (pause, resume, revoke), the «Perfiles de QA» section, the
//! per-space manual control used to sign in on a profile, and the `ui.supervision` hook.
//!
//! Pause/resume/revoke change the host's connection registry directly (in memory, the
//! same state the `connections` command changes). Everything that touches a space or the
//! profile store runs as a cooperative task through the host with `source:"ui"`, so leases
//! are honoured and the activity log says «user».

use crate::agent_identity::AgentKind;
use crate::i18n::{Key, Locale, tr, tr_n};
use crate::shell::tool_button;
use crate::supervision_model::{self as model, ActorChip, ProfileRow, RowAction};
use crate::{FAMILY_REGULAR, FAMILY_SEMIBOLD, Viewer, family, fill};
use eframe::egui::{self, FontId, Margin, Rect, RichText, Sense, Stroke, Ui, pos2, vec2};
use nautaz_protocol::{Command, CommandError, ConnectionState, Response, respond};
use nautaz_theme as theme;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

/// What a supervision task is for (decides what its result updates).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Purpose {
    /// `profiles list|create|delete`.
    Profiles,
    /// `space.create {profile}`.
    OpenSpace(String),
    /// Manual control input on a space.
    Input(String),
    /// `space.close` from the space menu.
    CloseSpace(String),
    /// Spec 052 (C10): `policy {credentials}` from the space menu.
    CredentialsPolicy(String),
}

impl Purpose {
    pub(crate) fn space(&self) -> Option<&str> {
        match self {
            Purpose::Input(space)
            | Purpose::CloseSpace(space)
            | Purpose::CredentialsPolicy(space) => Some(space),
            Purpose::Profiles | Purpose::OpenSpace(_) => None,
        }
    }

    pub(crate) fn method(&self) -> &'static str {
        match self {
            Purpose::Profiles => "ui.profiles",
            Purpose::OpenSpace(_) => "ui.space.create",
            Purpose::Input(_) => "ui.input",
            Purpose::CloseSpace(_) => "ui.space.close",
            Purpose::CredentialsPolicy(_) => "ui.policy",
        }
    }
}

/// A space menu action of spec 042-B.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MenuAction {
    ToggleControl,
    Close,
    /// Spec 052 (C10): allow (`true`) or stop allowing stored credentials.
    Credentials(bool),
}

/// State of the supervision UI (memory only).
#[derive(Debug, Default)]
pub(crate) struct SupervisionUi {
    pub profiles: Vec<ProfileRow>,
    profiles_loaded: Option<Instant>,
    pub profiles_error: Option<String>,
    profiles_busy: bool,
    pub new_name: String,
    pub confirm_revoke: Option<String>,
    pub confirm_delete: Option<String>,
    /// Space under manual control (one at a time).
    pub control: Option<String>,
    pub control_error: Option<String>,
    /// Space opened last from «Perfiles de QA» (selected when it appears).
    pub opened: Option<String>,
    /// Pending wheel delta of the manual control (page pixels).
    wheel: f32,
}

/// What a `ui.supervision` line asks.
#[allow(clippy::large_enum_variant)] // one per stdin line; short-lived
pub(crate) enum SupervisionHook {
    Reply(Response),
    /// Run the task; the response (the report at submission) is printed right away.
    Run(Command, Purpose, Response),
}

/// A protocol command from its wire shape (the window builds only valid ones).
fn command(method: &str, params: Value) -> Option<Command> {
    serde_json::from_value(json!({"method": method, "params": params})).ok()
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

fn row_title(ui: &mut Ui, text: &str, palette: &theme::Theme) {
    ui.add(
        egui::Label::new(
            RichText::new(text)
                .size(14.0)
                .family(family(FAMILY_SEMIBOLD))
                .color(fill(palette.text)),
        )
        .truncate(),
    );
}

/// Width of a header chip for `label`.
pub(crate) fn chip_width(ui: &Ui, label: &str) -> f32 {
    let galley = ui.painter().layout_no_wrap(
        label.to_owned(),
        FontId::new(12.0, family(FAMILY_SEMIBOLD)),
        egui::Color32::WHITE,
    );
    galley.size().x + 32.0
}

/// Glyph of a header chip: the mark of the client that acts (spec 042) or a stack (QA
/// profile).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ChipGlyph {
    Agent(AgentKind),
    Profile,
}

/// A header chip ending at `right`; empty label = glyph only (narrow panels). `stopped`
/// draws the warning border (paused/revoked connection).
#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_chip(
    ui: &mut Ui,
    id: egui::Id,
    right: f32,
    mid: f32,
    label: &str,
    tooltip: &str,
    glyph: ChipGlyph,
    stopped: bool,
    palette: &theme::Theme,
) -> egui::Response {
    let ink = fill(palette.text);
    let galley = ui.painter().layout_no_wrap(
        label.to_owned(),
        FontId::new(12.0, family(FAMILY_SEMIBOLD)),
        ink,
    );
    let width = if label.is_empty() {
        24.0
    } else {
        galley.size().x + 30.0
    };
    let rect = Rect::from_min_max(pos2(right - width, mid - 10.0), pos2(right, mid + 10.0));
    let response = ui.interact(rect, id, Sense::hover());
    let border = if stopped {
        palette.warning
    } else {
        palette.border
    };
    let painter = ui.painter();
    painter.rect(
        rect,
        egui::CornerRadius::same(theme::RADIUS_CONTROL),
        fill(palette.surface_muted),
        Stroke::new(1.0_f32, fill(border)),
        egui::StrokeKind::Inside,
    );
    let c = pos2(rect.left() + 12.0, mid);
    let glyph_ink = fill(if stopped {
        palette.warning
    } else {
        palette.text_muted
    });
    let stroke = Stroke::new(1.3_f32, glyph_ink);
    match glyph {
        ChipGlyph::Agent(kind) => {
            let icon = Rect::from_center_size(c, vec2(14.0, 14.0));
            crate::agent_icons::paint(ui, icon, kind, glyph_ink);
        }
        ChipGlyph::Profile => {
            for dy in [-3.0, 0.0, 3.0] {
                painter.line_segment([c + vec2(-4.5, dy), c + vec2(4.5, dy)], stroke);
            }
        }
    }
    if !label.is_empty() {
        painter.galley(
            pos2(rect.left() + 23.0, mid - galley.size().y / 2.0),
            galley,
            ink,
        );
    }
    let name = tooltip.to_owned();
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, &name));
    response.on_hover_text(tooltip)
}

impl Viewer {
    /// The «who acts» chip of a space, from the host's registry.
    pub(crate) fn actor_chip(&self, space: &str, locale: Locale) -> Option<ActorChip> {
        let registry = self.engine_view.connections.as_ref()?;
        let registry = registry.lock().ok()?;
        let actor = registry.actor(space)?;
        let state = actor
            .provenance
            .connection
            .as_deref()
            .and_then(|id| registry.state(id));
        model::actor_chip(locale, Some(actor), state, nautaz_protocol::unix_time_ms())
    }

    /// Pause, resume or revoke a connection (the same state `connections` changes).
    pub(crate) fn set_connection(
        &mut self,
        id: &str,
        action: RowAction,
    ) -> Result<Value, CommandError> {
        let Some(registry) = self.engine_view.connections.as_ref() else {
            return Err(CommandError::new(
                "CONNECTION_NOT_FOUND",
                "no connection registry yet",
            ));
        };
        let mut registry = registry.lock().unwrap_or_else(|e| e.into_inner());
        registry.set_state(id, action.action(), nautaz_protocol::unix_time_ms())
    }

    pub(crate) fn submit_supervision(&mut self, command: Command, purpose: Purpose) {
        if purpose == Purpose::Profiles {
            self.supervision.profiles_busy = true;
        }
        self.submit_ui(crate::commands::UiJob::Supervision { command, purpose });
    }

    fn submit_profiles(&mut self, params: Value) {
        if let Some(command) = command("profiles", params) {
            self.submit_supervision(command, Purpose::Profiles);
        }
    }

    /// Lists the profiles when the section shows them stale (at most every 2 s).
    fn refresh_profiles(&mut self) {
        let stale = self
            .supervision
            .profiles_loaded
            .is_none_or(|at| at.elapsed() > Duration::from_secs(2));
        if stale && !self.supervision.profiles_busy {
            self.supervision.profiles_loaded = Some(Instant::now());
            self.submit_profiles(json!({}));
        }
    }

    pub(crate) fn finish_supervision(
        &mut self,
        purpose: Purpose,
        result: Result<Value, CommandError>,
    ) {
        match purpose {
            Purpose::Profiles => {
                self.supervision.profiles_busy = false;
                match result {
                    Ok(value) => {
                        self.supervision.profiles = model::profile_rows(&value);
                        self.supervision.profiles_error = None;
                        if value.get("created").is_some() {
                            self.supervision.new_name.clear();
                        }
                        self.supervision.profiles_loaded = Some(Instant::now());
                    }
                    Err(error) => self.supervision.profiles_error = Some(error.message),
                }
            }
            Purpose::OpenSpace(_) => {
                match result {
                    Ok(value) => {
                        let space = value["space"].as_str().map(str::to_owned);
                        self.view.selected = space.clone();
                        self.supervision.opened = space;
                        self.supervision.profiles_error = None;
                    }
                    Err(error) => self.supervision.profiles_error = Some(error.message),
                }
                self.supervision.profiles_loaded = None;
            }
            Purpose::Input(_) => {
                self.supervision.control_error = result.err().map(|e| e.message);
            }
            Purpose::CloseSpace(space) => {
                if result.is_ok() && self.supervision.control.as_deref() == Some(&space) {
                    self.supervision.control = None;
                }
                self.supervision.profiles_loaded = None;
            }
            Purpose::CredentialsPolicy(space) => self.finish_credentials_policy(space, &result),
        }
    }

    /// A space menu action (manual control on/off, close).
    pub(crate) fn space_menu_action(&mut self, space: String, action: MenuAction) {
        match action {
            MenuAction::ToggleControl => {
                if self.supervision.control.as_deref() == Some(&space) {
                    self.supervision.control = None;
                } else {
                    self.supervision.control = Some(space);
                    self.supervision.control_error = None;
                }
            }
            MenuAction::Close => {
                if let Some(command) = command("space.close", json!({"space": space})) {
                    self.submit_supervision(command, Purpose::CloseSpace(space));
                }
            }
            MenuAction::Credentials(allow) => self.submit_credentials_policy(space, allow),
        }
    }

    /// Manual control keyboard: text → `type`, editing keys → `press`, Esc leaves.
    /// Only while no egui text field has the focus and no modal is open.
    pub(crate) fn manual_control_keys(&mut self, ctx: &egui::Context, modal: bool) {
        let Some(space) = self.supervision.control.clone() else {
            return;
        };
        if modal || ctx.wants_keyboard_input() {
            return;
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.supervision.control = None;
            return;
        }
        let events = ctx.input(|i| i.events.clone());
        let mut text = String::new();
        let mut presses = Vec::new();
        for event in events {
            match event {
                egui::Event::Text(t) => text.push_str(&t),
                egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } if !modifiers.command && !modifiers.alt => {
                    if let Some(name) = model::press_key(key.name()) {
                        if !text.is_empty() {
                            presses.push((true, std::mem::take(&mut text)));
                        }
                        presses.push((false, name.to_owned()));
                    }
                }
                _ => {}
            }
        }
        if !text.is_empty() {
            presses.push((true, text));
        }
        for (is_text, value) in presses {
            let built = if is_text {
                command("type", json!({"space": space, "text": value}))
            } else {
                command("press", json!({"space": space, "key": value}))
            };
            if let Some(c) = built {
                self.submit_supervision(c, Purpose::Input(space.clone()));
            }
        }
    }

    /// Manual control pointer over the drawn page `image` (fit mode): click → `click`,
    /// wheel → `scrollBy`. Draws the action ring and the banner.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn manual_control_surface(
        &mut self,
        ui: &mut Ui,
        image: Rect,
        space: &str,
        viewport: (u32, u32),
        locale: Locale,
        palette: &theme::Theme,
    ) {
        if self.supervision.control.as_deref() != Some(space) {
            return;
        }
        let response = ui.interact(image, ui.id().with(("manual", space)), Sense::click());
        if response.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Default);
        }
        let point = |pos: egui::Pos2| {
            model::page_point(
                (image.min.x, image.min.y),
                (image.width(), image.height()),
                viewport,
                (pos.x, pos.y),
            )
        };
        if response.clicked()
            && let Some((x, y)) = response.interact_pointer_pos().and_then(point)
            && let Some(c) = command("click", json!({"space": space, "x": x, "y": y}))
        {
            self.submit_supervision(c, Purpose::Input(space.to_owned()));
        }
        if response.hovered() {
            let scale = image.width() / viewport.0.max(1) as f32;
            let delta = ui.input(|i| i.raw_scroll_delta.y);
            self.supervision.wheel += -delta / scale.max(0.01);
            if self.supervision.wheel.abs() >= 1.0 {
                let dy = self.supervision.wheel as i32;
                self.supervision.wheel = 0.0;
                if let Some(c) = command("scrollBy", json!({"space": space, "deltaY": dy})) {
                    self.submit_supervision(c, Purpose::Input(space.to_owned()));
                }
            }
        }
        let painter = ui.painter();
        painter.rect_stroke(
            image,
            0.0,
            Stroke::new(2.0_f32, fill(palette.action)),
            egui::StrokeKind::Inside,
        );
        let banner = match &self.supervision.control_error {
            Some(error) => format!("{} · {error}", tr(locale, Key::ManualControlBanner)),
            None => tr(locale, Key::ManualControlBanner).to_owned(),
        };
        let galley = painter.layout_no_wrap(
            banner,
            FontId::new(12.0, family(FAMILY_SEMIBOLD)),
            fill(palette.on_action),
        );
        let rect = Rect::from_min_size(image.min + vec2(8.0, 8.0), galley.size() + vec2(16.0, 8.0))
            .intersect(image);
        painter.rect_filled(
            rect,
            egui::CornerRadius::same(theme::RADIUS_CONTROL),
            fill(palette.action),
        );
        painter.with_clip_rect(rect).galley(
            rect.min + vec2(8.0, 4.0),
            galley,
            fill(palette.on_action),
        );
    }

    /// Settings «Agentes».
    pub(crate) fn agents_section(&mut self, ui: &mut Ui, locale: Locale, palette: &theme::Theme) {
        let muted = fill(palette.text_muted);
        // Spec 042-A: «Conectar mi agente» and the per-host summary come first.
        self.agents_connect_block(ui, locale, palette);
        crate::prefs_ui::subheading(ui, tr(locale, Key::SettingsNavAgents), palette);
        if std::mem::take(&mut self.view.prefs_reveal_agents) {
            ui.scroll_to_cursor(Some(egui::Align::TOP));
        }
        small(ui, tr(locale, Key::AgentsHint), muted);
        ui.add_space(8.0);
        let rows = match self.engine_view.connections.as_ref() {
            Some(registry) => {
                let registry = registry.lock().unwrap_or_else(|e| e.into_inner());
                model::connection_rows(
                    locale,
                    &registry.connections(),
                    nautaz_protocol::unix_time_ms(),
                )
            }
            None => Vec::new(),
        };
        if rows.is_empty() {
            small(ui, tr(locale, Key::AgentsEmpty), muted);
        }
        let mut pressed: Option<(String, RowAction)> = None;
        let mut confirmed: Option<String> = None;
        let mut take_focus = std::mem::take(&mut self.view.prefs_focus_first);
        for row in &rows {
            crate::prefs_ui::row_divider(ui, palette);
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let buttons = 92.0 * row.actions.len() as f32;
                ui.vertical(|ui| {
                    ui.set_width((ui.available_width() - buttons).max(120.0));
                    // Spec 042: the client's mark, its product name and the raw clientInfo.
                    crate::agent_icons::icon_label(
                        ui,
                        row.kind,
                        &row.label,
                        FontId::new(14.0, family(FAMILY_SEMIBOLD)),
                        fill(palette.text),
                        Some(&row.identity),
                    );
                    small(ui, &row.detail, muted);
                    if let Some(notice) = &row.notice {
                        crate::session_ui::warning_line(ui, notice, palette);
                    }
                    small(ui, &tr_n(locale, Key::ConnectionsId, &row.id), muted);
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    for action in row.actions.iter().rev() {
                        let response = tool_button(
                            ui,
                            None,
                            tr(locale, action.key()),
                            false,
                            true,
                            tr(locale, action.key()),
                            palette,
                            false,
                        );
                        if std::mem::take(&mut take_focus) {
                            response.request_focus();
                        }
                        if response.clicked() {
                            pressed = Some((row.id.clone(), *action));
                        }
                    }
                });
            });
            if row.state == ConnectionState::Paused {
                small(ui, tr(locale, Key::AgentsPausedNote), fill(palette.warning));
            }
            if self.supervision.confirm_revoke.as_deref() == Some(row.id.as_str()) {
                ui.add_space(4.0);
                crate::session_ui::warning_line(
                    ui,
                    &tr_n(locale, Key::AgentsRevokeConfirm, &row.label),
                    palette,
                );
                ui.horizontal(|ui| {
                    if tool_button(
                        ui,
                        None,
                        tr(locale, Key::AgentsRevoke),
                        true,
                        true,
                        tr(locale, Key::AgentsRevoke),
                        palette,
                        true,
                    )
                    .clicked()
                    {
                        confirmed = Some(row.id.clone());
                    }
                    if tool_button(
                        ui,
                        None,
                        tr(locale, Key::ConfirmCancel),
                        false,
                        true,
                        tr(locale, Key::ConfirmCancel),
                        palette,
                        false,
                    )
                    .clicked()
                    {
                        self.supervision.confirm_revoke = None;
                    }
                });
            }
            ui.add_space(8.0);
        }
        let run = match (confirmed, pressed) {
            (Some(id), _) => Some((id, RowAction::Revoke)),
            // Revoking asks first (inline confirmation).
            (None, Some((id, RowAction::Revoke))) => {
                self.supervision.confirm_revoke = Some(id);
                None
            }
            (None, other) => other,
        };
        if let Some((id, action)) = run {
            self.supervision.confirm_revoke = None;
            if let Err(error) = self.set_connection(&id, action) {
                eprintln!("nautaz desktop: connections: {}", error.message);
            }
        }
        // Spec 053 (H08): the handoff notification switch.
        ui.add_space(12.0);
        self.handoff_settings(ui, locale, palette);
    }

    /// Settings «Perfiles de QA».
    pub(crate) fn profiles_section(&mut self, ui: &mut Ui, locale: Locale, palette: &theme::Theme) {
        self.refresh_profiles();
        let muted = fill(palette.text_muted);
        small(ui, tr(locale, Key::ProfilesHint), muted);
        small(ui, tr(locale, Key::ProfilesSteps), muted);
        ui.add_space(10.0);
        // Create.
        ui.label(
            RichText::new(tr(locale, Key::ProfilesNameLabel))
                .size(14.0)
                .family(family(FAMILY_SEMIBOLD))
                .color(fill(palette.text)),
        );
        let mut create = false;
        ui.horizontal(|ui| {
            let field = ui.add(
                egui::TextEdit::singleline(&mut self.supervision.new_name)
                    .id_salt("qa-profile-name")
                    .hint_text("qa-shop")
                    .desired_width(220.0)
                    .margin(Margin::symmetric(8, 5)),
            );
            self.claim_first_focus(&field);
            let ready = model::can_create(&self.supervision.new_name, &self.supervision.profiles);
            create |= ready && field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            create |= tool_button(
                ui,
                None,
                tr(locale, Key::ProfilesCreate),
                ready,
                ready,
                tr(locale, Key::ProfilesNameRule),
                palette,
                true,
            )
            .clicked();
        });
        small(ui, tr(locale, Key::ProfilesNameRule), muted);
        if create {
            let name = self.supervision.new_name.clone();
            self.submit_profiles(json!({"action": "create", "name": name}));
        }
        if let Some(error) = &self.supervision.profiles_error {
            crate::session_ui::warning_line(ui, error, palette);
        }
        ui.add_space(8.0);
        if self.supervision.profiles.is_empty() {
            small(ui, tr(locale, Key::ProfilesEmpty), muted);
        }
        let now = nautaz_protocol::unix_time_ms();
        let missing = self.engine_missing(locale);
        let mut open: Option<String> = None;
        let mut delete: Option<(String, bool)> = None;
        for row in self.supervision.profiles.clone() {
            crate::prefs_ui::row_divider(ui, palette);
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.set_width((ui.available_width() - 200.0).max(120.0));
                    row_title(ui, &row.name, palette);
                    let mut detail = vec![match row.last_used {
                        Some(at) => {
                            tr_n(locale, Key::ProfilesLastUsed, model::age(locale, now, at))
                        }
                        None => tr(locale, Key::ProfilesNeverUsed).to_owned(),
                    }];
                    if row.space.is_some() {
                        detail.push(tr(locale, Key::ProfilesInUse).to_owned());
                    } else if row.busy_elsewhere {
                        detail.push(tr(locale, Key::ProfilesBusyElsewhere).to_owned());
                    }
                    small(ui, &detail.join(" · "), muted);
                });
                let free = row.space.is_none() && !row.busy_elsewhere;
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if tool_button(
                        ui,
                        None,
                        tr(locale, Key::ProfilesDelete),
                        false,
                        free,
                        tr(locale, Key::ProfilesDelete),
                        palette,
                        false,
                    )
                    .clicked()
                    {
                        delete = Some((row.name.clone(), false));
                    }
                    if tool_button(
                        ui,
                        None,
                        tr(locale, Key::ProfilesOpen),
                        false,
                        free && missing.is_none(),
                        missing.unwrap_or(tr(locale, Key::ProfilesOpen)),
                        palette,
                        false,
                    )
                    .clicked()
                    {
                        open = Some(row.name.clone());
                    }
                });
            });
            if self.supervision.confirm_delete.as_deref() == Some(row.name.as_str()) {
                ui.add_space(4.0);
                crate::session_ui::warning_line(
                    ui,
                    &tr_n(locale, Key::ProfilesDeleteConfirm, &row.name),
                    palette,
                );
                ui.horizontal(|ui| {
                    if tool_button(
                        ui,
                        None,
                        tr(locale, Key::ProfilesDelete),
                        true,
                        true,
                        tr(locale, Key::ProfilesDelete),
                        palette,
                        true,
                    )
                    .clicked()
                    {
                        delete = Some((row.name.clone(), true));
                    }
                    if tool_button(
                        ui,
                        None,
                        tr(locale, Key::ConfirmCancel),
                        false,
                        true,
                        tr(locale, Key::ConfirmCancel),
                        palette,
                        false,
                    )
                    .clicked()
                    {
                        self.supervision.confirm_delete = None;
                    }
                });
            }
            ui.add_space(8.0);
        }
        if let Some(name) = open {
            self.open_profile_space(&name);
        }
        match delete {
            Some((name, true)) => {
                self.supervision.confirm_delete = None;
                self.submit_profiles(json!({"action": "delete", "name": name, "confirm": true}));
            }
            Some((name, false)) => self.supervision.confirm_delete = Some(name),
            None => {}
        }
    }

    fn open_profile_space(&mut self, name: &str) {
        if let Some(c) = command("space.create", json!({"profile": name})) {
            self.submit_supervision(c, Purpose::OpenSpace(name.to_owned()));
        }
    }

    fn submitted(&self, id: &str, start: Instant) -> Response {
        let mut report = self.supervision_report();
        report["submitted"] = json!(true);
        respond(id.to_owned(), start, Ok::<_, String>(report))
    }

    /// What the `ui.supervision` hook and `ui.view` report (names, states, never values).
    pub(crate) fn supervision_report(&self) -> Value {
        let locale = self.prefs.locale();
        let connections: Vec<Value> = match self.engine_view.connections.as_ref() {
            Some(registry) => {
                let registry = registry.lock().unwrap_or_else(|e| e.into_inner());
                model::connection_rows(
                    locale,
                    &registry.connections(),
                    nautaz_protocol::unix_time_ms(),
                )
                .into_iter()
                .map(|row| {
                    json!({
                        "id": row.id,
                        "label": row.label,
                        "kind": row.kind.id(),
                        "identity": row.identity,
                        "detail": row.detail,
                        "notice": row.notice,
                        "state": row.state,
                        "actions": row.actions.iter().map(|a| a.action()).collect::<Vec<_>>(),
                    })
                })
                .collect()
            }
            None => Vec::new(),
        };
        json!({
            "connections": connections,
            "profiles": self.supervision.profiles.iter().map(|p| json!({
                "name": p.name, "space": p.space, "busyElsewhere": p.busy_elsewhere,
            })).collect::<Vec<_>>(),
            "profilesError": self.supervision.profiles_error,
            "confirmRevoke": self.supervision.confirm_revoke,
            "confirmDelete": self.supervision.confirm_delete,
            "control": self.supervision.control,
            "controlError": self.supervision.control_error,
            "opened": self.supervision.opened,
        })
    }

    /// Desktop-only stdin hook (tests and demos; not protocol). `{"method":"ui.supervision",
    /// "params":{...}}` with at most one of:
    /// - `connection: {id, action: pause|resume|revoke}` — the section's buttons (revoke is
    ///   the confirmed press; `confirm: "revoke"` only opens the inline confirmation);
    /// - `profiles: {action: list|create|delete, name?}` — runs like the buttons (delete is
    ///   the confirmed press); `profiles: {confirmDelete: name}` opens the confirmation;
    /// - `open: name` — «Abrir espacio» of a profile;
    /// - `control: {space, on}` — the menu's «Control manual»; `close: space` — «Cerrar
    ///   espacio»; `input: {space, click:[x,y] | text | key}` — the manual control's input.
    ///
    /// Without params it reports. Task-backed presses answer with the report right away;
    /// poll for their result.
    pub(crate) fn ui_supervision_command(
        &mut self,
        line: &[u8],
        start: Instant,
    ) -> Option<SupervisionHook> {
        let value: Value = serde_json::from_slice(line).ok()?;
        if value.get("method")?.as_str()? != "ui.supervision" {
            return None;
        }
        let id = value["id"].as_str().unwrap_or("invalid").to_owned();
        let params = value.get("params").cloned().unwrap_or_default();
        let reply = |viewer: &Viewer, result: Result<Value, String>| {
            SupervisionHook::Reply(respond(
                id.clone(),
                start,
                result.map(|extra| {
                    let mut report = viewer.supervision_report();
                    if !extra.is_null() {
                        report["result"] = extra;
                    }
                    report
                }),
            ))
        };
        if let Some(connection) = params.get("connection") {
            let target = connection["id"].as_str().unwrap_or_default().to_owned();
            if connection["confirm"].as_str() == Some("revoke") {
                self.supervision.confirm_revoke = Some(target);
                return Some(reply(self, Ok(Value::Null)));
            }
            let Some(action) = connection["action"].as_str().and_then(RowAction::parse) else {
                return Some(reply(
                    self,
                    Err("connection.action must be pause|resume|revoke".into()),
                ));
            };
            self.supervision.confirm_revoke = None;
            let result = self
                .set_connection(&target, action)
                .map_err(|e| format!("{}: {}", e.code, e.message));
            return Some(reply(self, result));
        }
        if let Some(profiles) = params.get("profiles") {
            if let Some(name) = profiles["confirmDelete"].as_str() {
                self.supervision.confirm_delete = Some(name.to_owned());
                return Some(reply(self, Ok(Value::Null)));
            }
            let mut query = profiles.clone();
            if query["action"] == "delete" {
                query["confirm"] = json!(true);
                self.supervision.confirm_delete = None;
            }
            return match command("profiles", query) {
                Some(c) => {
                    self.supervision.profiles_busy = true;
                    Some(SupervisionHook::Run(
                        c,
                        Purpose::Profiles,
                        self.submitted(&id, start),
                    ))
                }
                None => Some(reply(self, Err("invalid profiles params".into()))),
            };
        }
        if let Some(name) = params["open"].as_str() {
            return match command("space.create", json!({"profile": name})) {
                Some(c) => Some(SupervisionHook::Run(
                    c,
                    Purpose::OpenSpace(name.to_owned()),
                    self.submitted(&id, start),
                )),
                None => Some(reply(self, Err("invalid profile name".into()))),
            };
        }
        if let Some(control) = params.get("control") {
            let space = control["space"].as_str().unwrap_or_default().to_owned();
            self.supervision.control = (control["on"].as_bool() != Some(false)).then_some(space);
            self.supervision.control_error = None;
            return Some(reply(self, Ok(Value::Null)));
        }
        if let Some(space) = params["close"].as_str() {
            return command("space.close", json!({"space": space})).map(|c| {
                SupervisionHook::Run(
                    c,
                    Purpose::CloseSpace(space.to_owned()),
                    self.submitted(&id, start),
                )
            });
        }
        if let Some(input) = params.get("input") {
            let space = input["space"].as_str().unwrap_or_default().to_owned();
            if self.supervision.control.as_deref() != Some(space.as_str()) {
                return Some(reply(
                    self,
                    Err("manual control is off for this space".into()),
                ));
            }
            let built = if let Some([x, y]) = input["click"]
                .as_array()
                .and_then(|a| Some([a.first()?.as_i64()?, a.get(1)?.as_i64()?]))
            {
                command("click", json!({"space": space, "x": x, "y": y}))
            } else if let Some(text) = input["text"].as_str() {
                command("type", json!({"space": space, "text": text}))
            } else if let Some(key) = input["key"].as_str() {
                model::press_key(key)
                    .and_then(|k| command("press", json!({"space": space, "key": k})))
            } else {
                None
            };
            return match built {
                Some(c) => {
                    let response = self.submitted(&id, start);
                    Some(SupervisionHook::Run(c, Purpose::Input(space), response))
                }
                None => Some(reply(
                    self,
                    Err("input needs click [x,y], text or key".into()),
                )),
            };
        }
        Some(reply(self, Ok(Value::Null)))
    }
}
