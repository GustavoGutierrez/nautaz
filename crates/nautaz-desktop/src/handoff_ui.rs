//! Spec 053 (H07, H08): handoffs in the window — the strip of a space waiting for a
//! person («Tomar el control», «Devolver al agente»), the notice after it ends, the
//! optional system notification and the `ui.handoff` hook.
//!
//! Taking and returning change the host's shared board directly
//! ([`nautaz_runtime::HostEngine::handoffs_handle`]) with the window's provenance, so they
//! work at once even while a command task holds the engine; the host drains the
//! transitions into the activity log and the evidence on its next tick. Taking control
//! turns on the 042-B «Control manual» of the space; returning turns it off.
//!
//! The notification (`org.freedesktop.Notifications.Notify` over the session bus with the
//! `zbus` already in the tree) runs on its own thread: the UI thread never waits on D-Bus.

use crate::handoff_i18n::{HandKey, tr_hand, tr_hand_n};
use crate::handoff_model::{self as model, Banner, StripState};
use crate::i18n::Locale;
use crate::shell::tool_button;
use crate::{FAMILY_REGULAR, FAMILY_SEMIBOLD, Viewer, family, fill};
use eframe::egui::{self, FontId, Margin, Rect, RichText, Sense, Stroke, Ui, pos2, vec2};
use nautaz_protocol::{ActivitySource, Response, respond, unix_time_ms};
use nautaz_theme as theme;
use serde_json::{Value, json};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// Notifications kept for the hook's report.
const SENT_KEPT: usize = 16;

/// One notification attempt (the hook reports them; never the reason's page context).
#[derive(Debug, Clone)]
pub(crate) struct Sent {
    pub space: String,
    pub id: u64,
    pub summary: String,
    pub body: String,
    /// `Ok(notification id)` from the server, or the D-Bus error.
    pub result: Option<Result<u32, String>>,
}

/// State of the handoff UI (memory only).
pub(crate) struct HandoffUi {
    notifier: model::Notifier,
    /// Last take/return error, per space.
    pub error: Option<(String, String)>,
    sent: Vec<Sent>,
    done_tx: mpsc::Sender<(u64, Result<u32, String>)>,
    done_rx: mpsc::Receiver<(u64, Result<u32, String>)>,
    /// Test hook: treat the window as focused (`true`) or not (`false`).
    pub focus_override: Option<bool>,
    pub focused: bool,
}

impl Default for HandoffUi {
    fn default() -> Self {
        let (done_tx, done_rx) = mpsc::channel();
        Self {
            notifier: model::Notifier::default(),
            error: None,
            sent: Vec::new(),
            done_tx,
            done_rx,
            focus_override: None,
            focused: false,
        }
    }
}

/// H08: `Notify` on the session bus; the server's notification id.
#[cfg(all(unix, not(target_os = "macos")))]
fn notify(summary: &str, body: &str) -> Result<u32, String> {
    use std::collections::HashMap;
    zbus::block_on(async {
        let connection = zbus::Connection::session().await?;
        let mut hints: HashMap<&str, zbus::Variant<'_>> = HashMap::new();
        // Normal urgency; the desktop entry lets the server show Nautaz's icon and name.
        hints.insert("urgency", zbus::Variant::from(1u8));
        hints.insert("desktop-entry", zbus::Variant::from("nautaz"));
        let reply = connection
            .call_method(
                Some("org.freedesktop.Notifications"),
                "/org/freedesktop/Notifications",
                Some("org.freedesktop.Notifications"),
                "Notify",
                &(
                    "Nautaz",
                    0u32,
                    "nautaz",
                    summary,
                    body,
                    Vec::<&str>::new(),
                    hints,
                    -1i32,
                ),
            )
            .await?;
        reply.body().deserialize::<u32>()
    })
    .map_err(|e: zbus::Error| e.to_string())
}

#[cfg(not(all(unix, not(target_os = "macos"))))]
fn notify(_summary: &str, _body: &str) -> Result<u32, String> {
    Err("system notifications are Linux-only for now".into())
}

impl Viewer {
    /// `status.handoff` of a space from the shared board (`null` without one).
    pub(crate) fn handoff_view(&self, space: &str) -> Value {
        self.engine_view
            .handoffs
            .as_ref()
            .and_then(|board| board.lock().ok().map(|b| b.view(space, unix_time_ms())))
            .unwrap_or(Value::Null)
    }

    /// Spec 054: the person holds this space in a handoff (the glow stays off).
    pub(crate) fn handoff_taken(&self, space: &str) -> bool {
        model::glow_paused(&self.handoff_view(space))
    }

    fn window_provenance() -> nautaz_protocol::Provenance {
        nautaz_protocol::provenance(ActivitySource::Ui, None)
    }

    /// «Tomar el control»: the handoff is taken and the manual control turns on.
    pub(crate) fn handoff_take(&mut self, space: &str) -> Result<Value, String> {
        let Some(board) = self.engine_view.handoffs.clone() else {
            return Err("no handoff board yet".into());
        };
        let taken = board
            .lock()
            .map_err(|_| "handoff board poisoned".to_owned())?
            .take(space, &Self::window_provenance(), unix_time_ms())
            .map_err(|e| format!("{}: {}", e.code, e.message));
        match &taken {
            Ok(_) => {
                self.handoff.error = None;
                self.supervision.control = Some(space.to_owned());
                self.supervision.control_error = None;
                self.view.selected = Some(space.to_owned());
            }
            Err(message) => self.handoff.error = Some((space.to_owned(), message.clone())),
        }
        taken
    }

    /// «Devolver al agente»: the handoff ends and the manual control turns off.
    pub(crate) fn handoff_return(&mut self, space: &str) -> Result<Value, String> {
        let Some(board) = self.engine_view.handoffs.clone() else {
            return Err("no handoff board yet".into());
        };
        let returned = board
            .lock()
            .map_err(|_| "handoff board poisoned".to_owned())?
            .return_control(space, &Self::window_provenance(), unix_time_ms())
            .map_err(|e| format!("{}: {}", e.code, e.message));
        match &returned {
            Ok(_) => {
                self.handoff.error = None;
                if self.supervision.control.as_deref() == Some(space) {
                    self.supervision.control = None;
                }
            }
            Err(message) => self.handoff.error = Some((space.to_owned(), message.clone())),
        }
        returned
    }

    /// Once per frame: notifications of new requests (H08), finished D-Bus calls, the
    /// manual control of a handoff that ended elsewhere, and repaints for the timers.
    pub(crate) fn handoff_tick(&mut self, ctx: &egui::Context, locale: Locale, ids: &[String]) {
        while let Ok((id, result)) = self.handoff.done_rx.try_recv() {
            if let Some(sent) = self.handoff.sent.iter_mut().find(|s| s.id == id) {
                sent.result = Some(result);
            }
        }
        let now = unix_time_ms();
        let views: Vec<(String, Value)> = ids
            .iter()
            .map(|id| (id.clone(), self.handoff_view(id)))
            .collect();
        let requested: Vec<(String, u64)> = views
            .iter()
            .filter(|(_, v)| v["state"] == "requested")
            .filter_map(|(space, v)| Some((space.clone(), v["id"].as_u64()?)))
            .collect();
        let focused = self
            .handoff
            .focus_override
            .unwrap_or_else(|| ctx.input(|i| i.viewport().focused).unwrap_or(false));
        self.handoff.focused = focused;
        let enabled = self.prefs.settings().handoff_notifications;
        for (space, id) in self.handoff.notifier.arrivals(&requested, focused, enabled) {
            let reason = views
                .iter()
                .find(|(s, _)| *s == space)
                .and_then(|(_, v)| v["reason"].as_str())
                .unwrap_or_default()
                .to_owned();
            let label = self.space_label(&space);
            let (summary, body) = model::notification(locale, &label, &reason);
            self.handoff.sent.push(Sent {
                space: space.clone(),
                id,
                summary: summary.clone(),
                body: body.clone(),
                result: None,
            });
            if self.handoff.sent.len() > SENT_KEPT {
                self.handoff.sent.remove(0);
            }
            let tx = self.handoff.done_tx.clone();
            let repaint = ctx.clone();
            let spawned = std::thread::Builder::new()
                .name("nautaz-notify".into())
                .spawn(move || {
                    let _ = tx.send((id, notify(&summary, &body)));
                    repaint.request_repaint();
                });
            if let Err(e) = spawned
                && let Some(sent) = self.handoff.sent.last_mut()
            {
                sent.result = Some(Err(e.to_string()));
            }
        }
        // A handoff that ended (returned by the CLI, cancelled, withdrawn) leaves the
        // manual control it turned on.
        if let Some(space) = self.supervision.control.clone()
            && let Some((_, view)) = views.iter().find(|(s, _)| *s == space)
            && matches!(
                view["state"].as_str(),
                Some("returned" | "cancelled" | "withdrawn")
            )
            && view["endedAt"]
                .as_u64()
                .is_some_and(|at| now.saturating_sub(at) < model::NOTICE_MS)
            && view["takenBy"].is_object()
        {
            self.supervision.control = None;
        }
        // The elapsed time ticks each second; a notice fades smoothly.
        let mut wake: Option<Duration> = None;
        for (_, view) in &views {
            match model::banner(locale, view, now) {
                Some(Banner::Strip(_)) => {
                    wake =
                        Some(wake.map_or(Duration::from_secs(1), |w| w.min(Duration::from_secs(1))))
                }
                Some(Banner::Notice(_)) => wake = Some(Duration::from_millis(50)),
                None => {}
            }
        }
        if let Some(wake) = wake {
            ctx.request_repaint_after(wake);
        }
    }

    /// A space's name (N01) or its short id, for the notification.
    fn space_label(&self, space: &str) -> String {
        self.engine_view
            .names
            .get(space)
            .cloned()
            .unwrap_or_else(|| crate::observe::short_id(space).to_owned())
    }

    /// The notice of an ended handoff over the top of the page (it fades in seconds).
    pub(crate) fn paint_handoff_notice(
        &mut self,
        ui: &mut Ui,
        surface: Rect,
        space: &str,
        locale: Locale,
        palette: &theme::Theme,
    ) {
        let view = self.handoff_view(space);
        if let Some(Banner::Notice(notice)) = model::banner(locale, &view, unix_time_ms()) {
            paint_notice(ui, surface, &notice, palette);
        }
    }

    /// The strip of a space waiting for a person, as a band at the top of the page area;
    /// returns the height it takes (0 without one).
    pub(crate) fn paint_handoff(
        &mut self,
        ui: &mut Ui,
        surface: Rect,
        space: &str,
        locale: Locale,
        palette: &theme::Theme,
    ) -> f32 {
        let view = self.handoff_view(space);
        let Some(Banner::Strip(strip)) = model::banner(locale, &view, unix_time_ms()) else {
            return 0.0;
        };
        let error = self
            .handoff
            .error
            .as_ref()
            .filter(|(s, _)| s == space)
            .map(|(_, e)| e.clone());
        let mut take = false;
        let mut give_back = false;
        let area = surface.shrink(6.0);
        if area.width() < 60.0 || area.height() < 40.0 {
            return 0.0;
        }
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(area)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        child.set_clip_rect(surface.intersect(ui.clip_rect()));
        let frame = egui::Frame::new()
            .fill(fill(palette.surface))
            .stroke(Stroke::new(1.5_f32, fill(palette.warning)))
            .corner_radius(egui::CornerRadius::same(theme::RADIUS_CONTROL))
            .inner_margin(Margin::symmetric(10, 8));
        let shown = frame.show(&mut child, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
            // Line 1: whose text this is, then the agent's own words.
            ui.horizontal_wrapped(|ui| {
                let (icon, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
                paint_hand(ui, icon, fill(palette.warning));
                ui.label(
                    RichText::new(tr_hand(locale, HandKey::AgentAsks))
                        .size(13.0)
                        .family(family(FAMILY_SEMIBOLD))
                        .color(fill(palette.text)),
                );
                ui.add(
                    egui::Label::new(
                        RichText::new(format!("«{}»", strip.reason))
                            .size(13.0)
                            .family(family(FAMILY_REGULAR))
                            .color(fill(palette.text)),
                    )
                    .wrap(),
                );
            });
            // Line 2: who asked (042-B mark + name) and for how long.
            ui.horizontal_wrapped(|ui| {
                let (icon, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                crate::agent_icons::paint(ui, icon, strip.kind, fill(palette.text_muted));
                let mut meta = format!(
                    "{} · {}",
                    tr_hand_n(locale, HandKey::RequestedBy, &strip.who),
                    tr_hand_n(locale, HandKey::Waiting, &strip.elapsed)
                );
                if strip.state == StripState::Taken {
                    meta.push_str(" · ");
                    meta.push_str(tr_hand(locale, HandKey::YouHaveControl));
                }
                ui.label(
                    RichText::new(meta)
                        .size(12.0)
                        .family(family(FAMILY_REGULAR))
                        .color(fill(palette.text_muted)),
                );
            });
            if strip.headless {
                ui.add(
                    egui::Label::new(
                        RichText::new(tr_hand(locale, HandKey::HeadlessHint))
                            .size(12.0)
                            .family(family(FAMILY_REGULAR))
                            .color(fill(palette.text_muted)),
                    )
                    .wrap(),
                );
            }
            if let Some(error) = &error {
                ui.add(
                    egui::Label::new(
                        RichText::new(error)
                            .size(12.0)
                            .family(family(FAMILY_REGULAR))
                            .color(fill(palette.danger)),
                    )
                    .wrap(),
                );
            }
            ui.horizontal_wrapped(|ui| {
                if strip.can_take
                    && tool_button(
                        ui,
                        None,
                        tr_hand(locale, HandKey::Take),
                        true,
                        true,
                        tr_hand(locale, HandKey::TakeTooltip),
                        palette,
                        true,
                    )
                    .on_hover_text(tr_hand(locale, HandKey::TakeTooltip))
                    .clicked()
                {
                    take = true;
                }
                if strip.can_return
                    && tool_button(
                        ui,
                        None,
                        tr_hand(locale, HandKey::Return),
                        true,
                        true,
                        tr_hand(locale, HandKey::ReturnTooltip),
                        palette,
                        strip.state == StripState::Taken,
                    )
                    .on_hover_text(tr_hand(locale, HandKey::ReturnTooltip))
                    .clicked()
                {
                    give_back = true;
                }
            });
        });
        let name = tr_hand_n(locale, HandKey::StripName, &strip.reason);
        shown
            .response
            .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, &name));
        self.view
            .handoff_rects
            .insert(space.to_owned(), shown.response.rect);
        if take {
            let _ = self.handoff_take(space);
        }
        if give_back {
            let _ = self.handoff_return(space);
        }
        // Never more than half the page area: the page stays reachable.
        (shown.response.rect.height() + 12.0).min(surface.height() / 2.0)
    }

    /// `ui.view` `handoff` per drawn panel: the board's view and what the strip shows.
    pub(crate) fn handoff_report(&self, locale: Locale) -> Value {
        let now = unix_time_ms();
        self.view
            .placed
            .iter()
            .map(|(space, _)| {
                let view = self.handoff_view(space);
                let banner = match model::banner(locale, &view, now) {
                    Some(Banner::Strip(strip)) => json!({
                        "kind": "strip",
                        "state": match strip.state { StripState::Requested => "requested", StripState::Taken => "taken" },
                        "reason": strip.reason,
                        "who": strip.who,
                        "mark": strip.kind.id(),
                        "elapsed": strip.elapsed,
                        "canTake": strip.can_take,
                        "canReturn": strip.can_return,
                        "headless": strip.headless,
                        "rect": self.view.handoff_rects.get(space).map(|r| json!([r.left(), r.top(), r.width(), r.height()])),
                    }),
                    Some(Banner::Notice(notice)) => json!({
                        "kind": "notice", "text": notice.text, "alpha": notice.alpha,
                    }),
                    None => Value::Null,
                };
                (
                    space.clone(),
                    json!({
                        "name": self.engine_view.names.get(space),
                        "handoff": view,
                        "banner": banner,
                        "glowPaused": model::glow_paused(&view),
                    }),
                )
            })
            .collect::<serde_json::Map<String, Value>>()
            .into()
    }

    fn handoff_hook_report(&self) -> Value {
        json!({
            "panels": self.handoff_report(self.prefs.locale()),
            "control": self.supervision.control,
            "error": self.handoff.error.as_ref().map(|(s, e)| json!({"space": s, "message": e})),
            "notifications": {
                "enabled": self.prefs.settings().handoff_notifications,
                "focused": self.handoff.focused,
                "focusOverride": self.handoff.focus_override,
                "sent": self.handoff.sent.iter().map(|s| json!({
                    "space": s.space,
                    "id": s.id,
                    "summary": s.summary,
                    "body": s.body,
                    "result": match &s.result {
                        None => json!("pending"),
                        Some(Ok(id)) => json!({"ok": id}),
                        Some(Err(e)) => json!({"error": e}),
                    },
                })).collect::<Vec<_>>(),
            },
        })
    }

    /// Desktop-only stdin hook (tests and demos; not protocol). `{"method":"ui.handoff",
    /// "params":{...}}` with at most one of:
    /// - `take: space` — «Tomar el control» (and the manual control turns on);
    /// - `return: space` — «Devolver al agente» (and the manual control turns off);
    /// - `notifications: bool` — the Settings switch (saved in `desktop.json`);
    /// - `focus: bool | null` — treat the window as focused or not (null = real focus).
    ///
    /// Without params it reports (per drawn panel: name, `status.handoff`, the banner and
    /// the glow pause; the manual control; the notifications sent and their result).
    pub(crate) fn ui_handoff_command(&mut self, line: &[u8], start: Instant) -> Option<Response> {
        let value: Value = serde_json::from_slice(line).ok()?;
        if value.get("method")?.as_str()? != "ui.handoff" {
            return None;
        }
        let id = value["id"].as_str().unwrap_or("invalid").to_owned();
        let params = value.get("params").cloned().unwrap_or_default();
        let mut result = Ok(Value::Null);
        if let Some(space) = params["take"].as_str() {
            result = self.handoff_take(space);
        } else if let Some(space) = params["return"].as_str() {
            result = self.handoff_return(space);
        } else if let Some(on) = params["notifications"].as_bool() {
            if let Err(e) = self.prefs.set_handoff_notifications(on) {
                result = Err(format!("cannot save preferences: {e}"));
            }
        } else if let Some(focus) = params.get("focus") {
            self.handoff.focus_override = focus.as_bool();
        }
        Some(respond(
            id,
            start,
            result.map(|extra| {
                let mut report = self.handoff_hook_report();
                if !extra.is_null() {
                    report["result"] = extra;
                }
                report
            }),
        ))
    }

    /// Settings «Agentes» › «Cesiones de control»: the notification switch.
    pub(crate) fn handoff_settings(&mut self, ui: &mut Ui, locale: Locale, palette: &theme::Theme) {
        crate::prefs_ui::subheading(ui, tr_hand(locale, HandKey::SettingsHeading), palette);
        if std::mem::take(&mut self.view.prefs_reveal_handoff) {
            ui.scroll_to_cursor(Some(egui::Align::TOP));
        }
        let mut on = self.prefs.settings().handoff_notifications;
        Self::glow_switch(
            ui,
            tr_hand(locale, HandKey::SettingsNotify),
            Some(tr_hand(locale, HandKey::SettingsNotifyHint)),
            "nautaz-handoff-notify",
            &mut on,
            palette,
        );
        if on != self.prefs.settings().handoff_notifications
            && let Err(e) = self.prefs.set_handoff_notifications(on)
        {
            eprintln!("nautaz desktop: warning: cannot save preferences: {e}");
        }
    }
}

/// A raised hand (the strip's glyph: a person is asked, not the page).
fn paint_hand(ui: &Ui, rect: Rect, ink: egui::Color32) {
    let painter = ui.painter();
    let stroke = Stroke::new(1.4_f32, ink);
    let c = rect.center();
    // Palm and four fingers, thumb to the side.
    painter.rect_stroke(
        Rect::from_center_size(c + vec2(0.0, 3.0), vec2(8.0, 6.0)),
        egui::CornerRadius::same(2),
        stroke,
        egui::StrokeKind::Middle,
    );
    for dx in [-3.0, -1.0, 1.0, 3.0] {
        painter.line_segment([c + vec2(dx, 0.0), c + vec2(dx, -6.0)], stroke);
    }
    painter.line_segment([c + vec2(-4.0, 3.0), c + vec2(-7.0, 0.0)], stroke);
}

/// The notice of an ended handoff: a small label that fades at the top of the page.
fn paint_notice(ui: &mut Ui, surface: Rect, notice: &model::Notice, palette: &theme::Theme) {
    let painter = ui.painter().with_clip_rect(surface);
    let ink = fill(palette.text).gamma_multiply(notice.alpha);
    let galley = painter.layout_no_wrap(
        notice.text.clone(),
        FontId::new(12.0, family(FAMILY_SEMIBOLD)),
        ink,
    );
    let size = galley.size() + vec2(20.0, 10.0);
    let rect = Rect::from_min_size(
        pos2(surface.center().x - size.x / 2.0, surface.top() + 8.0),
        size,
    );
    painter.rect(
        rect,
        egui::CornerRadius::same(theme::RADIUS_CONTROL),
        fill(palette.surface).gamma_multiply(notice.alpha),
        Stroke::new(1.0_f32, fill(palette.border).gamma_multiply(notice.alpha)),
        egui::StrokeKind::Inside,
    );
    painter.galley(rect.min + vec2(10.0, 5.0), galley, ink);
}
