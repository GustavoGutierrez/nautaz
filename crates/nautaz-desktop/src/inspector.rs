//! Spec 012 §10: shared inspector docked below the workspace.
//!
//! It follows the selected space and shows copies of that space's own engine buffers
//! (console F28, resources F26, events) plus the commands this window answered. Data is
//! copied off the hot path: only while the inspector is open, at most every
//! `REFRESH_INTERVAL`, and only for the tab on screen. Lists are virtualized
//! (`ScrollArea::show_rows`), so a full buffer costs the visible rows only. Every page
//! string (messages, URLs, titles) is untrusted and rendered as plain text.

use crate::i18n::{Key, Locale, tr, tr_n};
use crate::inspector_model::{
    self as model, ActivityItem, ActivityKind, ConsoleLevel, ConsoleRow, InspectorTab, LevelFilter,
    NetworkRow, Outcome,
};
use crate::observe;
use crate::shell::{Icon, SpaceView, elided, focus_ring, icon_button, tool_button};
use crate::{FAMILY_SEMIBOLD, Viewer, family, fill};
use eframe::egui::{
    self, Color32, FontFamily, FontId, Rect, RichText, Sense, Stroke, Ui, pos2, vec2,
};
use nautaz_protocol::{ActivityDetail, ActivityEntry, ActivityQuery, ActivitySource};
use nautaz_runtime::window::{PageSurface, SharedSurface};
use nautaz_theme as theme;
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// Data copies at most four times a second (spec §11: favour events, modest cadence).
pub const REFRESH_INTERVAL: Duration = Duration::from_millis(250);
const HEADER_HEIGHT: f32 = 32.0;
const TOOLS_HEIGHT: f32 = 30.0;
const ROW_HEIGHT: f32 = 20.0;
const DETAIL_HEIGHT: f32 = 64.0;

/// Presentation state of the inspector (local; never reaches a browser).
#[derive(Debug)]
pub(crate) struct InspectorView {
    pub open: bool,
    pub collapsed: bool,
    pub tab: InspectorTab,
    /// Wanted height; the window may give less (`model::inspector_height`).
    pub height: f32,
    pub level: LevelFilter,
    pub console_text: String,
    pub failed_only: bool,
    pub network_text: String,
    pub activity_text: String,
    /// Spec 042-B: provenance label the Activity tab is filtered by (`None` = all).
    pub activity_from: Option<String>,
    /// Local "clear view" per space: first console `seq` still shown.
    pub cleared: HashMap<String, u64>,
    /// Console row whose full text is shown below the list (`seq`).
    pub expanded: Option<u64>,
    pub jump_latest: bool,
    /// Rows the active tab shows (reported to the `ui.view` test hook).
    pub shown_rows: usize,
    /// Spec 014: on-demand `meta`/`metrics` reads run so far (never per frame).
    pub seo_fetches: u64,
    pub perf_fetches: u64,
}

impl Default for InspectorView {
    fn default() -> Self {
        Self {
            open: false,
            collapsed: false,
            tab: InspectorTab::Console,
            height: model::INSPECTOR_DEFAULT_HEIGHT,
            level: LevelFilter::All,
            console_text: String::new(),
            failed_only: false,
            network_text: String::new(),
            activity_text: String::new(),
            activity_from: None,
            cleared: HashMap::new(),
            expanded: None,
            jump_latest: false,
            shown_rows: 0,
            seo_fetches: 0,
            perf_fetches: 0,
        }
    }
}

/// Details of the inspected space, copied at refresh.
#[derive(Debug, Clone, Default)]
pub(crate) struct Details {
    pub lease: Option<(String, u64)>,
    pub emulation: Vec<(String, String)>,
    pub policies: String,
    pub recording: Option<String>,
    pub opener: Option<String>,
    pub navigation_id: u64,
    pub dialog: Option<String>,
}

/// What the filtered row cache depends on (data generation, tab, filters, clear).
type VisibleKey = (
    u64,
    InspectorTab,
    LevelFilter,
    bool,
    String,
    u64,
    Option<String>,
);

/// Copies of the inspected space's buffers.
#[derive(Debug, Default)]
pub(crate) struct InspectorData {
    pub space: Option<String>,
    pub tab: Option<InspectorTab>,
    refreshed: Option<Instant>,
    pub console: Vec<ConsoleRow>,
    pub console_dropped: u64,
    console_sig: (usize, u64, u64),
    pub network: Vec<NetworkRow>,
    pub network_dropped: u64,
    network_sig: (usize, u64, usize, i64),
    pub activity: Vec<ActivityItem>,
    pub commands_dropped: u64,
    activity_sig: u64,
    pub details: Details,
    /// Bumped when copied rows change; invalidates the filtered index cache.
    pub generation: u64,
    visible: Vec<usize>,
    visible_key: Option<VisibleKey>,
}

impl InspectorData {
    /// Drops every copy (the inspected space changed or closed).
    fn reset(&mut self, space: Option<String>) {
        *self = InspectorData {
            space,
            generation: self.generation + 1,
            ..Default::default()
        };
    }
}

/// UTC offset of the local time zone, seconds east (read once at startup with
/// `date +%z`, which honours `TZ`; 0 = UTC when it cannot be read).
pub(crate) fn local_utc_offset() -> i64 {
    std::process::Command::new("date")
        .arg("+%z")
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .and_then(|z| model::parse_utc_offset(z.trim()))
        .unwrap_or(0)
}

fn level_key(level: ConsoleLevel) -> Key {
    match level {
        ConsoleLevel::Error => Key::LevelError,
        ConsoleLevel::Warning => Key::LevelWarning,
        ConsoleLevel::Info => Key::LevelInfo,
        ConsoleLevel::Log => Key::LevelLog,
        ConsoleLevel::Debug => Key::LevelDebug,
    }
}

fn level_color(level: ConsoleLevel, palette: &theme::Theme) -> Color32 {
    fill(match level {
        ConsoleLevel::Error => palette.danger,
        ConsoleLevel::Warning => palette.warning,
        ConsoleLevel::Info => palette.info,
        ConsoleLevel::Log | ConsoleLevel::Debug => palette.text_muted,
    })
}

/// Level icon (12 px): error = circle with a cross, warning = triangle, info = circle with
/// a stem, log/debug = small dot. Always next to its label.
pub(crate) fn level_color_pub(level: ConsoleLevel, palette: &theme::Theme) -> Color32 {
    level_color(level, palette)
}

pub(crate) fn paint_level_pub(
    painter: &egui::Painter,
    center: egui::Pos2,
    level: ConsoleLevel,
    color: Color32,
) {
    paint_level(painter, center, level, color)
}

fn paint_level(painter: &egui::Painter, center: egui::Pos2, level: ConsoleLevel, color: Color32) {
    let stroke = Stroke::new(1.4_f32, color);
    match level {
        ConsoleLevel::Error => {
            painter.circle_stroke(center, 5.0, stroke);
            painter.line_segment([center + vec2(-2.2, -2.2), center + vec2(2.2, 2.2)], stroke);
            painter.line_segment([center + vec2(-2.2, 2.2), center + vec2(2.2, -2.2)], stroke);
        }
        ConsoleLevel::Warning => {
            let points = vec![
                center + vec2(0.0, -5.5),
                center + vec2(5.5, 4.5),
                center + vec2(-5.5, 4.5),
            ];
            painter.add(egui::Shape::closed_line(points, stroke));
            painter.line_segment([center + vec2(0.0, -2.0), center + vec2(0.0, 1.2)], stroke);
            painter.circle_filled(center + vec2(0.0, 3.0), 0.8, color);
        }
        ConsoleLevel::Info => {
            painter.circle_stroke(center, 5.0, stroke);
            painter.line_segment([center + vec2(0.0, -0.5), center + vec2(0.0, 2.8)], stroke);
            painter.circle_filled(center + vec2(0.0, -2.6), 0.8, color);
        }
        ConsoleLevel::Log | ConsoleLevel::Debug => {
            painter.circle_filled(center, 2.0, color);
        }
    }
}

fn kind_key(kind: ActivityKind) -> Key {
    match kind {
        ActivityKind::Command => Key::KindCommand,
        ActivityKind::Navigation => Key::KindNavigation,
        ActivityKind::Dialog => Key::KindDialog,
        ActivityKind::Popup => Key::KindPopup,
        ActivityKind::Download => Key::KindDownload,
        ActivityKind::FileChooser => Key::KindFileChooser,
        ActivityKind::Consent => Key::KindConsent,
        ActivityKind::Login => Key::KindLogin,
        ActivityKind::Handoff => Key::KindHandoff,
    }
}

fn channel_key(source: ActivitySource) -> Key {
    match source {
        ActivitySource::Socket => Key::ChannelSocket,
        ActivitySource::Stdin => Key::ChannelStdin,
        ActivitySource::Ui => Key::ChannelWindow,
        ActivitySource::Group => Key::ChannelGroup,
    }
}

fn tab_label(locale: Locale, tab: InspectorTab) -> &'static str {
    use crate::review_i18n::{ReviewKey, tr_review};
    match tab {
        InspectorTab::Accessibility => tr_review(locale, ReviewKey::TabAccessibility),
        InspectorTab::Compare => tr_review(locale, ReviewKey::TabCompare),
        other => tr(locale, tab_key(other)),
    }
}

fn tab_key(tab: InspectorTab) -> Key {
    match tab {
        InspectorTab::Console => Key::TabConsole,
        InspectorTab::Network => Key::TabNetwork,
        InspectorTab::Activity => Key::TabActivity,
        InspectorTab::Seo => Key::TabSeo,
        InspectorTab::Performance => Key::TabPerformance,
        InspectorTab::Details => Key::TabDetails,
        InspectorTab::Accessibility | InspectorTab::Compare => unreachable!("review tabs"),
    }
}

/// Copies the console of `surface` (only when its buffer changed).
fn copy_console(data: &mut InspectorData, surface: &dyn PageSurface, clock: (u64, u64)) {
    let state = surface.state();
    let buffer = &state.console;
    let messages = buffer.messages();
    let sig = (
        messages.len(),
        buffer.dropped(),
        messages.last().map_or(0, |m| m.timestamp_ms),
    );
    if sig == data.console_sig && data.tab.is_some() {
        return;
    }
    data.console_sig = sig;
    data.console_dropped = buffer.dropped();
    data.console = messages
        .iter()
        .enumerate()
        .map(|(i, m)| ConsoleRow {
            seq: buffer.dropped() + i as u64,
            level: ConsoleLevel::from_engine(&m.level),
            message: m.message.clone(),
            source: m.source.clone(),
            line: m.line,
            at_ms: model::mono_to_unix(m.timestamp_ms, clock.0, clock.1),
            truncated: m.truncated,
        })
        .collect();
    data.generation += 1;
}

fn copy_network(data: &mut InspectorData, surface: &dyn PageSurface, clock: (u64, u64)) {
    let state = surface.state();
    let buffer = &state.resources;
    let records = buffer.records();
    let completed = records.iter().filter(|r| r.completed).count();
    let statuses: i64 = records.iter().map(|r| r.status.unwrap_or(0) as i64).sum();
    let sig = (records.len(), buffer.dropped(), completed, statuses);
    if sig == data.network_sig && data.tab.is_some() {
        return;
    }
    data.network_sig = sig;
    data.network_dropped = buffer.dropped();
    data.network = records
        .iter()
        .map(|r| NetworkRow {
            method: r.method.clone(),
            status: r.status,
            error: r.error.clone(),
            kind: r.resource_type.clone(),
            url: r.url.clone(),
            bytes: r.received_bytes,
            duration_ms: r.duration_ms,
            at_ms: model::mono_to_unix(r.started_at_ms, clock.0, clock.1),
            completed: r.completed,
        })
        .collect();
    data.generation += 1;
}
/// Spec 014: the Actividad rows are the host's activity log (the same source as the
/// `activity` command), mapped to localized text. Never parameters.
fn copy_activity(
    data: &mut InspectorData,
    entries: Vec<ActivityEntry>,
    more: bool,
    locale: Locale,
) {
    // The rows hold translated text (spec 052 sign-ins, file counts): a language change
    // rebuilds them.
    let sig = entries.last().map_or(0, |e| e.seq)
        ^ ((entries.len() as u64) << 40)
        ^ (u64::from(locale == Locale::En) << 63);
    if sig == data.activity_sig && data.tab.is_some() {
        return;
    }
    data.activity_sig = sig;
    data.commands_dropped = u64::from(more);
    let items = entries
        .into_iter()
        .map(|entry| {
            let from = match &entry.detail {
                ActivityDetail::Command { client, .. } => Some(client.clone()),
                _ => None,
            };
            let (kind, summary, detail, outcome) = match entry.detail {
                ActivityDetail::Command {
                    method,
                    ok,
                    code,
                    duration_ms,
                    source,
                    client,
                    ..
                } => {
                    // Spec 042-B: who acted (label) first, then the channel.
                    let who = model::client_label(locale, &client);
                    let mut detail = format!(
                        "{who} · {} · {duration_ms:.0} ms",
                        tr(locale, channel_key(source))
                    );
                    if let Some(code) = &code {
                        detail = format!("{code} · {detail}");
                    }
                    let outcome = if ok { Outcome::Ok } else { Outcome::Error };
                    (ActivityKind::Command, method, Some(detail), outcome)
                }
                ActivityDetail::Navigation {
                    navigation_id,
                    event_type,
                    url,
                    error,
                } => {
                    let label = match event_type.as_str() {
                        "start" => tr(locale, Key::NavStart),
                        "commit" => tr(locale, Key::NavCommit),
                        "finish" => tr(locale, Key::NavFinish),
                        _ => tr(locale, Key::NavFail),
                    };
                    let outcome = if error.is_some() {
                        Outcome::Error
                    } else {
                        Outcome::Info
                    };
                    let summary = format!("#{navigation_id} {label} {url}");
                    (ActivityKind::Navigation, summary, error, outcome)
                }
                ActivityDetail::Dialog {
                    event,
                    dialog_type,
                    policy,
                    outcome,
                } => {
                    let detail = match outcome {
                        Some(outcome) => format!("{policy} · {outcome}"),
                        None => policy,
                    };
                    let summary = format!("{event} {dialog_type}");
                    (ActivityKind::Dialog, summary, Some(detail), Outcome::Info)
                }
                ActivityDetail::Popup {
                    result,
                    url,
                    child_space,
                    reason,
                    ..
                } => {
                    let outcome = if result == "blocked" {
                        Outcome::Error
                    } else {
                        Outcome::Info
                    };
                    let detail = child_space
                        .as_deref()
                        .map(|c| observe::short_id(c).to_owned())
                        .or(reason);
                    (
                        ActivityKind::Popup,
                        format!("{result} {url}"),
                        detail,
                        outcome,
                    )
                }
                ActivityDetail::Download {
                    state,
                    url,
                    received_bytes,
                    reason,
                    ..
                } => {
                    let size = model::format_size(locale, received_bytes as i64);
                    let outcome = if reason.is_some() {
                        Outcome::Error
                    } else {
                        Outcome::Info
                    };
                    let detail = match reason {
                        Some(reason) => format!("{reason} · {size}"),
                        None => size,
                    };
                    (
                        ActivityKind::Download,
                        format!("{state} {url}"),
                        Some(detail),
                        outcome,
                    )
                }
                ActivityDetail::FileChooser {
                    mode,
                    result,
                    files,
                    reason,
                } => {
                    let outcome = if result == "cancelled" {
                        Outcome::Error
                    } else {
                        Outcome::Info
                    };
                    let detail = reason.or_else(|| Some(tr_n(locale, Key::FilesCount, files)));
                    (
                        ActivityKind::FileChooser,
                        format!("{mode} {result}"),
                        detail,
                        outcome,
                    )
                }
                ActivityDetail::Consent {
                    action,
                    target,
                    result,
                } => (
                    ActivityKind::Consent,
                    format!("{action} ({target})"),
                    Some(result),
                    Outcome::Info,
                ),
                // Spec 052 (C13): a sign-in with a stored credential: its name, origin and
                // result (never a value).
                ActivityDetail::Login {
                    credential,
                    origin,
                    verified,
                    code,
                } => {
                    let (summary, detail) = crate::credentials_model::activity_row(
                        locale,
                        &credential,
                        origin.as_deref(),
                        verified,
                        code.as_deref(),
                    );
                    (
                        ActivityKind::Login,
                        summary,
                        Some(detail),
                        if verified {
                            Outcome::Ok
                        } else {
                            Outcome::Error
                        },
                    )
                }
                // Spec 053: a handoff transition with its own row kind; the agent's reason
                // is shown quoted as its text, never as page text.
                ActivityDetail::Handoff {
                    state,
                    reason,
                    client,
                    duration_ms,
                    withdrawn_reason,
                    ..
                } => {
                    let (summary, detail) = crate::handoff_model::activity_row(
                        locale,
                        &state,
                        &reason,
                        &client,
                        duration_ms,
                        withdrawn_reason.as_deref(),
                    );
                    let outcome = match state.as_str() {
                        "returned" => Outcome::Ok,
                        "withdrawn" => Outcome::Error,
                        _ => Outcome::Info,
                    };
                    (ActivityKind::Handoff, summary, Some(detail), outcome)
                }
            };
            ActivityItem {
                at_ms: entry.at_ms,
                kind,
                summary,
                detail,
                outcome,
                from,
            }
        })
        .collect();
    data.activity = model::merge_activity(items);
    data.generation += 1;
}

fn copy_details(data: &mut InspectorData, surface: &dyn PageSurface, now_ms: u64) {
    let state = surface.state();
    let e = &state.emulation;
    let mut emulation = Vec::new();
    if let Some(dpr) = e.dpr {
        emulation.push(("dpr".to_owned(), format!("{dpr}")));
    }
    for (name, value) in [
        ("userAgent", &e.user_agent),
        ("acceptLanguage", &e.accept_language),
        ("timezone", &e.timezone),
        ("colorScheme", &e.color_scheme),
        ("reducedMotion", &e.reduced_motion),
    ] {
        if let Some(value) = value {
            emulation.push((name.to_owned(), value.clone()));
        }
    }
    if let Some(touch) = e.touch {
        emulation.push(("touch".to_owned(), touch.to_string()));
    }
    let p = &state.policies;
    let downloads = match p.downloads {
        nautaz_protocol::DownloadPolicy::Deny => "deny",
        nautaz_protocol::DownloadPolicy::Allow => "allow",
    };
    let (owner, expires) = state.lease_status(now_ms);
    data.details = Details {
        lease: owner.map(|o| (o.to_owned(), expires.unwrap_or(now_ms))),
        emulation,
        policies: format!(
            "dialogs {} ({} ms) · popups {} · downloads {downloads}",
            p.dialogs.as_str(),
            p.dialog_timeout_ms,
            p.popups.as_str()
        ),
        recording: state.recording.as_ref().map(|r| {
            format!(
                "{} · {} fps · {}×{} · {} ms",
                r.state, r.fps, r.width, r.height, r.elapsed_ms
            )
        }),
        opener: state.opener_space.clone(),
        navigation_id: state.navigation_id,
        dialog: state
            .dialog
            .as_ref()
            .map(|d| format!("{}: {}", d.kind, d.message)),
    };
}

impl Viewer {
    /// Copies the inspected space's data for the visible tab, at most every
    /// `REFRESH_INTERVAL` (immediately when the space or the tab changes).
    pub(crate) fn refresh_inspector(
        &mut self,
        inspected: Option<&str>,
        surfaces: &[SharedSurface],
        locale: Locale,
    ) {
        let view = &self.view.inspector;
        if !view.open || view.collapsed {
            return;
        }
        if self.inspector.space.as_deref() != inspected {
            self.inspector.reset(inspected.map(str::to_owned));
        }
        let Some(space) = inspected else { return };
        let tab = view.tab;
        let due = self.inspector.tab != Some(tab)
            || self
                .inspector
                .refreshed
                .is_none_or(|t| t.elapsed() >= REFRESH_INTERVAL);
        if !due {
            return;
        }
        let Some(shared) = surfaces
            .iter()
            .find(|s| s.lock().unwrap().state().id == space)
        else {
            return;
        };
        // Spec 014: the host's log (harvesting locks the surface: before our own lock).
        let activity = if tab == InspectorTab::Activity {
            // Spec 016: the host log is read when no task holds the engine (next frame).
            let Ok(mut engine) = self.engine.try_borrow_mut() else {
                return;
            };
            let query = ActivityQuery::new(Some(nautaz_protocol::MAX_ACTIVITY_LIMIT), None, None)
                .expect("valid query");
            Some(engine.activity_entries(space, &query).unwrap_or_default())
        } else {
            None
        };
        let clock = (
            nautaz_protocol::monotonic_ms(),
            nautaz_protocol::unix_time_ms(),
        );
        let surface = shared.lock().unwrap();
        let data = &mut self.inspector;
        if data.tab != Some(tab) {
            // Force a copy of the new tab even if its signature looks unchanged.
            data.tab = None;
        }
        match tab {
            InspectorTab::Console => copy_console(data, &*surface, clock),
            InspectorTab::Network => copy_network(data, &*surface, clock),
            InspectorTab::Activity => {
                let (entries, more) = activity.unwrap_or_default();
                copy_activity(data, entries, more, locale)
            }
            InspectorTab::Details => copy_details(data, &*surface, clock.1),
            // Spec 014: fetched on demand by `refresh_insights`, not copied here.
            InspectorTab::Seo
            | InspectorTab::Performance
            | InspectorTab::Accessibility
            | InspectorTab::Compare => {}
        }
        // Console counts stay on the tab label: keep them fresh on other tabs too.
        if tab != InspectorTab::Console {
            copy_console(data, &*surface, clock);
        }
        data.tab = Some(tab);
        data.refreshed = Some(Instant::now());
    }

    pub(crate) fn save_inspector_prefs_pub(&mut self) {
        self.save_inspector_prefs();
    }

    fn save_inspector_prefs(&mut self) {
        let v = &self.view.inspector;
        let prefs = crate::settings::InspectorPrefs {
            open: v.open,
            height: crate::settings::InspectorPrefs::clamp_height(v.height as f64),
            tab: v.tab,
            console_level: v.level,
            network_failed_only: v.failed_only,
        };
        if let Err(e) = self.prefs.set_inspector(prefs) {
            eprintln!("nautaz desktop: warning: cannot save preferences: {e}");
        }
    }

    /// Opens (or closes) the inspector; `tab` switches to that tab.
    pub(crate) fn set_inspector(&mut self, open: bool, tab: Option<InspectorTab>) {
        self.view.inspector.open = open;
        if open {
            self.view.inspector.collapsed = false;
        }
        if let Some(tab) = tab {
            self.view.inspector.tab = tab;
        }
        self.save_inspector_prefs();
    }

    /// Draws the inspector in `rect` for `space` (the selected one, if any).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn inspector_panel(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        space: Option<&SpaceView>,
        locale: Locale,
        palette: &theme::Theme,
    ) {
        let radius = egui::CornerRadius::same(theme::RADIUS_OBSERVATION_PANEL);
        ui.painter()
            .rect_filled(rect, radius, fill(palette.surface));
        let inner = rect.shrink(1.0);
        let header = Rect::from_min_size(inner.min, vec2(inner.width(), HEADER_HEIGHT));
        self.inspector_header(ui, header, space, locale, palette);
        if !self.view.inspector.collapsed {
            let body = Rect::from_min_max(pos2(inner.left(), header.bottom()), inner.max);
            ui.painter().line_segment(
                [body.left_top(), body.right_top()],
                Stroke::new(1.0_f32, fill(palette.border)),
            );
            let mut child = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(body.shrink2(vec2(8.0, 4.0)))
                    .id_salt("inspector-body"),
            );
            child.set_clip_rect(body.intersect(ui.clip_rect()));
            child.spacing_mut().item_spacing = vec2(4.0, 2.0);
            match space {
                None => {
                    self.view.inspector.shown_rows = 0;
                    child.add_space(8.0);
                    let no_space = self
                        .engine_missing(locale)
                        .unwrap_or(tr(locale, Key::InspectorNoSelection));
                    child.label(
                        RichText::new(no_space)
                            .size(13.0)
                            .color(fill(palette.text_muted)),
                    );
                }
                Some(space)
                    if !space.live
                        && !matches!(
                            self.view.inspector.tab,
                            InspectorTab::Activity | InspectorTab::Details
                        ) =>
                {
                    self.view.inspector.shown_rows = 0;
                    child.add_space(8.0);
                    child.label(
                        RichText::new(tr_n(locale, Key::EngineNoTools, space.engine))
                            .size(13.0)
                            .color(fill(palette.text_muted)),
                    );
                }
                Some(space) => match self.view.inspector.tab {
                    InspectorTab::Console => self.console_tab(&mut child, space, locale, palette),
                    InspectorTab::Network => self.network_tab(&mut child, locale, palette),
                    InspectorTab::Activity => self.activity_tab(&mut child, locale, palette),
                    InspectorTab::Seo => self.seo_tab(&mut child, locale, palette),
                    InspectorTab::Performance => {
                        self.performance_tab(&mut child, space, locale, palette)
                    }
                    InspectorTab::Details => self.details_tab(&mut child, space, locale, palette),
                    InspectorTab::Accessibility => {
                        self.accessibility_tab(&mut child, space, locale, palette)
                    }
                    InspectorTab::Compare => self.compare_tab(&mut child, space, locale, palette),
                },
            }
        }
        ui.painter().rect_stroke(
            rect,
            radius,
            Stroke::new(1.0_f32, fill(palette.border)),
            egui::StrokeKind::Inside,
        );
    }

    fn inspector_header(
        &mut self,
        ui: &mut Ui,
        row: Rect,
        space: Option<&SpaceView>,
        locale: Locale,
        palette: &theme::Theme,
    ) {
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(row.shrink2(vec2(6.0, 2.0)))
                .layout(egui::Layout::left_to_right(egui::Align::Center))
                .id_salt("inspector-header"),
        );
        let ui = &mut child;
        ui.spacing_mut().item_spacing.x = 2.0;
        let counts = model::console_counts(
            &self.inspector.console,
            space
                .and_then(|s| self.view.inspector.cleared.get(&s.id))
                .copied()
                .unwrap_or(0),
        );
        let mut chosen = None;
        for tab in InspectorTab::ALL {
            let mut label = tab_label(locale, tab).to_owned();
            if tab == InspectorTab::Console && space.is_some() && counts.errors > 0 {
                label = format!("{label} · {}", counts.errors);
            }
            let tip = tr_n(locale, Key::TabTooltip, tab_label(locale, tab));
            if tool_button(
                ui,
                None,
                &label,
                self.view.inspector.tab == tab && !self.view.inspector.collapsed,
                true,
                &tip,
                palette,
                false,
            )
            .clicked()
            {
                chosen = Some(tab);
            }
        }
        if let Some(tab) = chosen {
            self.set_inspector(true, Some(tab));
        }
        ui.add_space(10.0);
        // Identity of the inspected space: favicon, title and short ID (spec §10).
        if let Some(space) = space {
            let (icon, _) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::hover());
            crate::shell::paint_favicon(
                ui.painter(),
                Rect::from_center_size(icon.center(), vec2(14.0, 14.0)),
                space.favicon,
                palette,
            );
            let text = format!("{} · {}", space.title, observe::short_id(&space.id));
            let width = (ui.available_width() - 80.0).max(60.0);
            let galley = elided(
                ui,
                &text,
                FontId::new(13.0, family(FAMILY_SEMIBOLD)),
                fill(palette.text),
                width,
            );
            let (rect, response) = ui.allocate_exact_size(galley.size(), Sense::hover());
            ui.painter().galley(rect.min, galley, fill(palette.text));
            let name = tr_n(locale, Key::InspectorInspecting, &text);
            response
                .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, &name));
            response.on_hover_text(format!("{name}\n{}", space.id));
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::hover());
            if icon_button(
                ui,
                rect,
                ui.id().with("inspector-close"),
                Icon::Close,
                tr(locale, Key::InspectorClose),
                fill(palette.text),
                fill(palette.surface_muted),
                fill(palette.focus),
            )
            .clicked()
            {
                self.set_inspector(false, None);
            }
            let collapsed = self.view.inspector.collapsed;
            let (rect, _) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::hover());
            let (icon, tip) = if collapsed {
                (Icon::ChevronUp, Key::InspectorExpand)
            } else {
                (Icon::ChevronDown, Key::InspectorCollapse)
            };
            if icon_button(
                ui,
                rect,
                ui.id().with("inspector-collapse"),
                icon,
                tr(locale, tip),
                fill(palette.text),
                fill(palette.surface_muted),
                fill(palette.focus),
            )
            .clicked()
            {
                self.view.inspector.collapsed = !collapsed;
            }
        });
    }

    /// Filtered row indices for the current tab, recomputed only when data or filters
    /// change.
    fn visible_rows(&mut self, cleared: u64) -> Vec<usize> {
        let v = &self.view.inspector;
        let text = match v.tab {
            InspectorTab::Console => v.console_text.clone(),
            InspectorTab::Network => v.network_text.clone(),
            _ => v.activity_text.clone(),
        };
        let key = (
            self.inspector.generation,
            v.tab,
            v.level,
            v.failed_only,
            text.clone(),
            cleared,
            v.activity_from.clone(),
        );
        if self.inspector.visible_key.as_ref() != Some(&key) {
            let data = &self.inspector;
            let visible = match v.tab {
                InspectorTab::Console => {
                    model::console_visible(&data.console, cleared, v.level, &text)
                }
                InspectorTab::Network => {
                    model::network_visible(&data.network, v.failed_only, &text)
                }
                InspectorTab::Activity => {
                    model::activity_visible(&data.activity, &text, v.activity_from.as_deref())
                }
                InspectorTab::Details
                | InspectorTab::Seo
                | InspectorTab::Performance
                | InspectorTab::Accessibility
                | InspectorTab::Compare => Vec::new(),
            };
            self.inspector.visible = visible;
            self.inspector.visible_key = Some(key);
        }
        self.inspector.visible.clone()
    }

    fn console_tab(
        &mut self,
        ui: &mut Ui,
        space: &SpaceView,
        locale: Locale,
        palette: &theme::Theme,
    ) {
        let total = self.inspector.console_dropped + self.inspector.console.len() as u64;
        // `console clear` from the protocol restarts the buffer: forget a stale marker.
        if self
            .view
            .inspector
            .cleared
            .get(&space.id)
            .is_some_and(|c| *c > total)
        {
            self.view.inspector.cleared.remove(&space.id);
        }
        let cleared = self
            .view
            .inspector
            .cleared
            .get(&space.id)
            .copied()
            .unwrap_or(0);
        let counts = model::console_counts(&self.inspector.console, cleared);
        let visible = self.visible_rows(cleared);
        self.view.inspector.shown_rows = visible.len();
        let offset = self.clock_offset;
        // Tools: text filter, level chips with real counts, copy, clear view.
        ui.horizontal(|ui| {
            ui.set_height(TOOLS_HEIGHT - 4.0);
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.add(
                egui::TextEdit::singleline(&mut self.view.inspector.console_text)
                    .hint_text(tr(locale, Key::ConsoleFilterHint))
                    .desired_width(200.0)
                    .margin(egui::Margin::symmetric(8, 3)),
            );
            let mut level = None;
            for (filter, key, count) in [
                (LevelFilter::All, Key::LevelAll, counts.all),
                (LevelFilter::Errors, Key::LevelErrors, counts.errors),
                (LevelFilter::Warnings, Key::LevelWarnings, counts.warnings),
            ] {
                if tool_button(
                    ui,
                    None,
                    &format!("{} {count}", tr(locale, key)),
                    self.view.inspector.level == filter,
                    true,
                    tr(locale, Key::LevelChipTooltip),
                    palette,
                    false,
                )
                .clicked()
                {
                    level = Some(filter);
                }
            }
            if let Some(level) = level.filter(|l| *l != self.view.inspector.level) {
                self.view.inspector.level = level;
                self.save_inspector_prefs();
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if cleared > 0
                    && tool_button(
                        ui,
                        None,
                        tr(locale, Key::ConsoleRestoreView),
                        false,
                        true,
                        tr(locale, Key::ConsoleClearTooltip),
                        palette,
                        false,
                    )
                    .clicked()
                {
                    self.view.inspector.cleared.remove(&space.id);
                }
                if tool_button(
                    ui,
                    None,
                    tr(locale, Key::ConsoleClearView),
                    false,
                    !self.inspector.console.is_empty(),
                    tr(locale, Key::ConsoleClearTooltip),
                    palette,
                    false,
                )
                .clicked()
                {
                    self.view.inspector.cleared.insert(space.id.clone(), total);
                    self.view.inspector.expanded = None;
                }
                if tool_button(
                    ui,
                    None,
                    tr(locale, Key::CopyVisible),
                    false,
                    !visible.is_empty(),
                    tr(locale, Key::CopyVisibleTooltip),
                    palette,
                    false,
                )
                .clicked()
                {
                    let text: Vec<String> = visible
                        .iter()
                        .map(|i| {
                            let r = &self.inspector.console[*i];
                            model::console_copy_line(
                                r,
                                &model::format_clock(r.at_ms, offset),
                                tr(locale, level_key(r.level)),
                            )
                        })
                        .collect();
                    ui.ctx().copy_text(text.join("\n"));
                }
            });
        });
        let mut note = tr_n(
            locale,
            Key::ConsoleCapture,
            nautaz_protocol::MAX_CONSOLE_MESSAGES,
        );
        if self.inspector.console_dropped > 0 {
            note = format!(
                "{note} {}.",
                tr_n(locale, Key::DroppedOld, self.inspector.console_dropped)
            );
        }
        if cleared > 0 {
            let hidden = cleared
                .saturating_sub(self.inspector.console_dropped)
                .min(self.inspector.console.len() as u64);
            note = format!("{note} {}.", tr_n(locale, Key::HiddenByClear, hidden));
        }
        ui.label(
            RichText::new(note)
                .size(11.0)
                .color(fill(palette.text_muted)),
        );
        let expanded = self.view.inspector.expanded.and_then(|seq| {
            self.inspector
                .console
                .iter()
                .find(|r| r.seq == seq)
                .cloned()
        });
        let detail_h = if expanded.is_some() {
            DETAIL_HEIGHT
        } else {
            0.0
        };
        let list_h = (ui.available_height() - detail_h).max(ROW_HEIGHT * 2.0);
        if self.inspector.console.is_empty() || visible.is_empty() {
            let key = if self.inspector.console.is_empty() || counts.all == 0 {
                Key::ConsoleEmpty
            } else {
                Key::FilterNoMatch
            };
            ui.label(
                RichText::new(tr(locale, key))
                    .size(12.0)
                    .color(fill(palette.text_muted)),
            );
            return;
        }
        let rows = &self.inspector.console;
        let jump = std::mem::take(&mut self.view.inspector.jump_latest);
        let mut scroll = egui::ScrollArea::vertical()
            .id_salt(("console", &space.id))
            .max_height(list_h)
            .auto_shrink([false, false])
            .stick_to_bottom(true);
        if jump {
            scroll = scroll.vertical_scroll_offset(f32::MAX);
        }
        let mut clicked = None;
        let output = scroll.show_rows(ui, ROW_HEIGHT, visible.len(), |ui, range| {
            for index in range {
                let row = &rows[visible[index]];
                let response = console_row(
                    ui,
                    row,
                    offset,
                    locale,
                    palette,
                    self.view.inspector.expanded == Some(row.seq),
                );
                if response.clicked() {
                    clicked = Some(row.seq);
                }
            }
        });
        if let Some(seq) = clicked {
            self.view.inspector.expanded = if self.view.inspector.expanded == Some(seq) {
                None
            } else {
                Some(seq)
            };
        }
        let spacing = ui.spacing().item_spacing.y;
        if !model::at_bottom(
            output.state.offset.y,
            output.inner_rect.height(),
            output.content_size.y,
            ROW_HEIGHT + spacing,
        ) {
            // "Ir al último registro": autoscroll resumes once back at the end.
            let rect = Rect::from_min_size(
                output.inner_rect.right_bottom() - vec2(190.0, 30.0),
                vec2(176.0, 26.0),
            );
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect).id_salt("jump"));
            if tool_button(
                &mut child,
                None,
                tr(locale, Key::JumpLatest),
                true,
                true,
                tr(locale, Key::JumpLatest),
                palette,
                true,
            )
            .clicked()
            {
                self.view.inspector.jump_latest = true;
            }
        }
        if let Some(row) = expanded {
            ui.add_space(4.0);
            egui::ScrollArea::vertical()
                .id_salt("console-detail")
                .max_height(DETAIL_HEIGHT - 8.0)
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.add(
                            egui::Label::new(
                                RichText::new(&row.message)
                                    .size(12.0)
                                    .family(FontFamily::Monospace)
                                    .color(fill(palette.text)),
                            )
                            .wrap(),
                        );
                    });
                    ui.horizontal(|ui| {
                        if let Some(origin) = model::console_origin(row.source.as_deref(), row.line)
                        {
                            ui.label(
                                RichText::new(origin)
                                    .size(11.0)
                                    .color(fill(palette.text_muted)),
                            );
                        }
                        if row.truncated {
                            ui.label(
                                RichText::new(tr(locale, Key::Truncated))
                                    .size(11.0)
                                    .color(fill(palette.warning)),
                            );
                        }
                        if ui.small_button(tr(locale, Key::CopyEntry)).clicked() {
                            ui.ctx().copy_text(model::console_copy_line(
                                &row,
                                &model::format_clock(row.at_ms, offset),
                                tr(locale, level_key(row.level)),
                            ));
                        }
                    });
                });
        }
    }

    fn network_tab(&mut self, ui: &mut Ui, locale: Locale, palette: &theme::Theme) {
        let counts = model::network_counts(&self.inspector.network);
        let visible = self.visible_rows(0);
        self.view.inspector.shown_rows = visible.len();
        let offset = self.clock_offset;
        ui.horizontal(|ui| {
            ui.set_height(TOOLS_HEIGHT - 4.0);
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.add(
                egui::TextEdit::singleline(&mut self.view.inspector.network_text)
                    .hint_text(tr(locale, Key::NetworkFilterHint))
                    .desired_width(220.0)
                    .margin(egui::Margin::symmetric(8, 3)),
            );
            if tool_button(
                ui,
                None,
                &format!("{} {}", tr(locale, Key::NetworkFailedOnly), counts.failed),
                self.view.inspector.failed_only,
                true,
                tr(locale, Key::NetworkFailedTooltip),
                palette,
                false,
            )
            .clicked()
            {
                self.view.inspector.failed_only = !self.view.inspector.failed_only;
                self.save_inspector_prefs();
            }
            ui.label(
                RichText::new(format!(
                    "{} · {} {}",
                    counts.total,
                    counts.pending,
                    tr(locale, Key::NetworkPending).to_lowercase()
                ))
                .size(12.0)
                .color(fill(palette.text_muted)),
            );
        });
        let mut note = tr_n(locale, Key::NetworkSource, nautaz_protocol::MAX_RESOURCES);
        if self.inspector.network_dropped > 0 {
            note = format!(
                "{note} {}.",
                tr_n(locale, Key::DroppedOld, self.inspector.network_dropped)
            );
        }
        ui.label(
            RichText::new(note)
                .size(11.0)
                .color(fill(palette.text_muted)),
        );
        if visible.is_empty() {
            let key = if self.inspector.network.is_empty() {
                Key::NetworkEmpty
            } else {
                Key::FilterNoMatch
            };
            ui.label(
                RichText::new(tr(locale, key))
                    .size(12.0)
                    .color(fill(palette.text_muted)),
            );
            return;
        }
        table_header(
            ui,
            &[
                (tr(locale, Key::ColWhen), 92.0),
                (tr(locale, Key::ColMethod), 56.0),
                (tr(locale, Key::ColStatus), 78.0),
                (tr(locale, Key::ColType), 84.0),
                (tr(locale, Key::ColUrl), 0.0),
                (tr(locale, Key::ColSize), 70.0),
                (tr(locale, Key::ColTime), 64.0),
            ],
            palette,
        );
        let rows = &self.inspector.network;
        egui::ScrollArea::vertical()
            .id_salt("network")
            .auto_shrink([false, false])
            .stick_to_bottom(true)
            .show_rows(ui, ROW_HEIGHT, visible.len(), |ui, range| {
                for index in range {
                    network_row(ui, &rows[visible[index]], offset, locale, palette);
                }
            });
    }

    fn activity_tab(&mut self, ui: &mut Ui, locale: Locale, palette: &theme::Theme) {
        let visible = self.visible_rows(0);
        self.view.inspector.shown_rows = visible.len();
        let offset = self.clock_offset;
        ui.horizontal(|ui| {
            ui.set_height(TOOLS_HEIGHT - 4.0);
            ui.add(
                egui::TextEdit::singleline(&mut self.view.inspector.activity_text)
                    .hint_text(tr(locale, Key::ActivityFilterHint))
                    .desired_width(220.0)
                    .margin(egui::Margin::symmetric(8, 3)),
            );
            // Spec 042-B: provenance filter (labels seen in this space's log).
            let sources = model::activity_sources(&self.inspector.activity);
            let current = self.view.inspector.activity_from.clone();
            let shown = match &current {
                Some(label) => model::client_label(locale, label),
                None => tr(locale, Key::ActivityFromAll).to_owned(),
            };
            // Spec 042: the selected client's mark before the filter (its name is in it).
            if let Some(label) = &current {
                let (icon, _) = ui.allocate_exact_size(vec2(16.0, 16.0), egui::Sense::hover());
                crate::agent_icons::paint(
                    ui,
                    icon,
                    crate::agent_identity::agent_kind(label, None),
                    fill(palette.text_muted),
                );
            }
            egui::ComboBox::from_id_salt("activity-from")
                .selected_text(shown)
                .width(180.0)
                .show_ui(ui, |ui| {
                    ui.selectable_value(
                        &mut self.view.inspector.activity_from,
                        None,
                        tr(locale, Key::ActivityFromAll),
                    );
                    for label in sources
                        .iter()
                        .chain(current.iter().filter(|c| !sources.contains(c)))
                    {
                        ui.horizontal(|ui| {
                            let (icon, _) =
                                ui.allocate_exact_size(vec2(16.0, 16.0), egui::Sense::hover());
                            crate::agent_icons::paint(
                                ui,
                                icon,
                                crate::agent_identity::agent_kind(label, None),
                                fill(palette.text_muted),
                            );
                            ui.selectable_value(
                                &mut self.view.inspector.activity_from,
                                Some(label.clone()),
                                model::client_label(locale, label),
                            )
                            .on_hover_text(crate::agent_identity::raw_identity(label, None));
                        });
                    }
                })
                .response
                .on_hover_text(tr(locale, Key::ActivityFromLabel));
            ui.label(
                RichText::new(self.inspector.activity.len().to_string())
                    .size(12.0)
                    .color(fill(palette.text_muted)),
            );
        });
        let mut note = tr(locale, Key::ActivitySource).to_owned();
        if self.inspector.commands_dropped > 0 {
            note = format!("{note} {}", tr(locale, Key::ActivityTruncated));
        }
        ui.label(
            RichText::new(note)
                .size(11.0)
                .color(fill(palette.text_muted)),
        );
        if visible.is_empty() {
            let key = if self.inspector.activity.is_empty() {
                Key::ActivityEmpty
            } else {
                Key::FilterNoMatch
            };
            ui.label(
                RichText::new(tr(locale, key))
                    .size(12.0)
                    .color(fill(palette.text_muted)),
            );
            return;
        }
        let items = &self.inspector.activity;
        egui::ScrollArea::vertical()
            .id_salt("activity")
            .auto_shrink([false, false])
            .stick_to_bottom(true)
            .show_rows(ui, ROW_HEIGHT, visible.len(), |ui, range| {
                for index in range {
                    activity_row(ui, &items[visible[index]], offset, locale, palette);
                }
            });
    }

    fn details_tab(
        &mut self,
        ui: &mut Ui,
        space: &SpaceView,
        locale: Locale,
        palette: &theme::Theme,
    ) {
        self.view.inspector.shown_rows = 0;
        let details = self.inspector.details.clone();
        let scale = self.view.scales.get(&space.id).copied();
        let now = nautaz_protocol::unix_time_ms();
        let security = match observe::security_badge(space.security) {
            Some((_, tip, label)) => match label {
                Some(label) => format!("{}. {}", tr(locale, label), tr(locale, tip)),
                None => tr(locale, tip).to_owned(),
            },
            None => tr(locale, Key::DetailSecurityUnknown).to_owned(),
        };
        let mut rows: Vec<(Key, String, bool)> = vec![
            (Key::DetailId, space.id.clone(), true),
            (Key::DetailTitle, space.title.clone(), false),
            (
                Key::DetailUrl,
                if space.url.is_empty() {
                    tr(locale, Key::NoUrl).to_owned()
                } else {
                    space.url.clone()
                },
                !space.url.is_empty(),
            ),
            (
                Key::DetailState,
                match &space.error {
                    Some(e) => format!("{} — {e}", tr(locale, space.state)),
                    None => tr(locale, space.state).to_owned(),
                },
                false,
            ),
            (Key::DetailSecurity, security, false),
            (
                Key::DetailViewport,
                format!("{} × {} px CSS", space.viewport.0, space.viewport.1),
                false,
            ),
            (
                Key::DetailScale,
                match scale {
                    Some(s) => format!(
                        "{} % · {}",
                        crate::workspace::percent(s),
                        tr(locale, Key::DetailScaleNote)
                    ),
                    None => tr(locale, Key::DetailScaleUnknown).to_owned(),
                },
                false,
            ),
            (
                Key::DetailMemory,
                format!(
                    "{} — {}",
                    space.memory_label,
                    space.memory_tooltip.replace('\n', " · ")
                ),
                false,
            ),
            (
                Key::DetailLease,
                match &details.lease {
                    Some((owner, expires)) => format!(
                        "{owner} · {}",
                        tr_n(
                            locale,
                            Key::DetailLeaseExpires,
                            expires.saturating_sub(now) / 1000
                        )
                    ),
                    None => tr(locale, Key::DetailLeaseNone).to_owned(),
                },
                false,
            ),
            (
                Key::DetailEmulation,
                if details.emulation.is_empty() {
                    tr(locale, Key::DetailEmulationNone).to_owned()
                } else {
                    details
                        .emulation
                        .iter()
                        .map(|(k, v)| format!("{k} {v}"))
                        .collect::<Vec<_>>()
                        .join(" · ")
                },
                false,
            ),
            (Key::DetailPolicies, details.policies.clone(), false),
            (
                Key::DetailRecording,
                details
                    .recording
                    .clone()
                    .unwrap_or_else(|| tr(locale, Key::DetailRecordingOff).to_owned()),
                false,
            ),
            (
                Key::DetailNavigation,
                format!("id {}", details.navigation_id),
                false,
            ),
            (Key::DetailProfile, self.profile_label(locale), false),
        ];
        if let Some(opener) = &details.opener {
            rows.push((Key::DetailOpener, opener.clone(), true));
        }
        if let Some(dialog) = &details.dialog {
            rows.push((Key::DetailDialog, dialog.clone(), false));
        }
        egui::ScrollArea::vertical()
            .id_salt("details")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                // Label/value pairs in as many columns as the width allows (1–3).
                let width = ui.available_width();
                let columns = ((width / 520.0).floor() as usize).clamp(1, 3);
                let column_w = (width - 16.0 * (columns - 1) as f32) / columns as f32;
                let label_w = 150.0_f32.min(column_w * 0.4);
                // Rows are tall enough for the compact copy button: the theme's 32 px
                // interact size would otherwise overflow a row and stack the buttons.
                const ROW_H: f32 = 28.0;
                for chunk in rows.chunks(columns) {
                    let (line, _) = ui.allocate_exact_size(vec2(width, ROW_H), Sense::hover());
                    for (c, (key, value, copy)) in chunk.iter().enumerate() {
                        let x = line.left() + c as f32 * (column_w + 16.0);
                        let cell = Rect::from_min_size(pos2(x, line.top()), vec2(column_w, ROW_H));
                        let label = elided(
                            ui,
                            tr(locale, *key),
                            FontId::new(12.0, family(FAMILY_SEMIBOLD)),
                            fill(palette.text_muted),
                            label_w - 8.0,
                        );
                        ui.painter().galley(
                            pos2(cell.left(), cell.center().y - label.size().y / 2.0),
                            label,
                            fill(palette.text_muted),
                        );
                        let copy_w = if *copy { 80.0 } else { 0.0 };
                        let mono =
                            matches!(key, Key::DetailId | Key::DetailUrl | Key::DetailOpener);
                        let font = if mono {
                            FontId::new(12.0, FontFamily::Monospace)
                        } else {
                            FontId::new(12.0, family(crate::FAMILY_REGULAR))
                        };
                        let value_rect = Rect::from_min_max(
                            pos2(cell.left() + label_w, cell.top()),
                            pos2(cell.right() - copy_w, cell.bottom()),
                        );
                        let galley = elided(
                            ui,
                            value,
                            font,
                            fill(palette.text),
                            value_rect.width() - 6.0,
                        );
                        ui.painter().galley(
                            pos2(
                                value_rect.left(),
                                value_rect.center().y - galley.size().y / 2.0,
                            ),
                            galley,
                            fill(palette.text),
                        );
                        let response = ui.interact(
                            value_rect,
                            ui.id().with(("detail", c, *key as u32)),
                            Sense::hover(),
                        );
                        response.widget_info(|| {
                            egui::WidgetInfo::labeled(
                                egui::WidgetType::Label,
                                true,
                                format!("{}: {value}", tr(locale, *key)),
                            )
                        });
                        response.on_hover_text(value.as_str());
                        if *copy {
                            let button = Rect::from_min_max(
                                pos2(cell.right() - copy_w + 4.0, cell.top() + 2.0),
                                pos2(cell.right(), cell.bottom() - 2.0),
                            );
                            let mut child = ui.new_child(
                                egui::UiBuilder::new()
                                    .max_rect(button)
                                    .id_salt(("copy", *key as u32)),
                            );
                            // Keep the button inside its row (see ROW_H).
                            child.spacing_mut().interact_size.y = button.height();
                            child.spacing_mut().button_padding = vec2(8.0, 2.0);
                            let name = tr_n(locale, Key::CopyValue, tr(locale, *key));
                            if child
                                .add_sized(
                                    button.size(),
                                    egui::Button::new(
                                        RichText::new(tr(locale, Key::CopyVisible)).size(12.0),
                                    ),
                                )
                                .on_hover_text(&name)
                                .clicked()
                            {
                                ui.ctx().copy_text(value.clone());
                            }
                        }
                    }
                }
            });
    }

    fn profile_label(&self, locale: Locale) -> String {
        match &self.profile {
            Some((mode, name)) => {
                let mode = if mode == "persistent" {
                    tr(locale, Key::ProfilePersistent)
                } else {
                    tr(locale, Key::ProfileTemporary)
                };
                format!("{mode} · {name}")
            }
            None => "—".to_owned(),
        }
    }

    /// Draggable, keyboard-adjustable top edge of the inspector (up/down arrows).
    pub(crate) fn inspector_splitter(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        available: f32,
        locale: Locale,
        palette: &theme::Theme,
    ) {
        let id = ui.id().with("inspector-splitter");
        let response = ui.interact(rect, id, Sense::click_and_drag());
        let name = tr(locale, Key::InspectorSplitter);
        let height = self.view.inspector.height;
        response.widget_info(|| egui::WidgetInfo::slider(true, height.round() as f64, name));
        let mut delta = -response.drag_delta().y;
        if response.has_focus() {
            ui.memory_mut(|m| {
                m.set_focus_lock_filter(
                    id,
                    egui::EventFilter {
                        vertical_arrows: true,
                        ..Default::default()
                    },
                )
            });
            ui.input_mut(|i| {
                if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp) {
                    delta += crate::workspace::SPLITTER_STEP;
                }
                if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown) {
                    delta -= crate::workspace::SPLITTER_STEP;
                }
            });
        }
        if delta != 0.0 {
            let current = model::inspector_height(self.view.inspector.height, available);
            self.view.inspector.height = model::inspector_height(current + delta, available);
        }
        let saved = self.prefs.settings().inspector.height;
        let wanted =
            crate::settings::InspectorPrefs::clamp_height(self.view.inspector.height as f64);
        if !response.dragged() && saved != wanted {
            self.save_inspector_prefs();
        }
        if response.hovered() || response.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
        }
        let painter = ui.painter();
        let center = rect.center();
        if response.hovered() || response.dragged() || response.has_focus() {
            painter.line_segment(
                [
                    pos2(rect.left() + 4.0, center.y),
                    pos2(rect.right() - 4.0, center.y),
                ],
                Stroke::new(2.0_f32, fill(palette.focus)),
            );
        } else {
            for k in [-6.0, 0.0, 6.0] {
                painter.circle_filled(center + vec2(k, 0.0), 1.3, fill(palette.text_muted));
            }
        }
        response.on_hover_text(name);
    }
}

/// Column headers of a table row (`0.0` width = takes the rest).
fn table_header(ui: &mut Ui, columns: &[(&str, f32)], palette: &theme::Theme) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 18.0), Sense::hover());
    let fixed: f32 = columns.iter().map(|(_, w)| *w).sum();
    let flex = (rect.width() - fixed).max(60.0);
    let mut x = rect.left() + 4.0;
    for (label, width) in columns {
        let w = if *width == 0.0 { flex } else { *width };
        let galley = elided(
            ui,
            label,
            FontId::new(11.0, family(FAMILY_SEMIBOLD)),
            fill(palette.text_muted),
            w - 6.0,
        );
        ui.painter()
            .galley(pos2(x, rect.top() + 2.0), galley, fill(palette.text_muted));
        x += w;
    }
    ui.painter().line_segment(
        [rect.left_bottom(), rect.right_bottom()],
        Stroke::new(1.0_f32, fill(palette.border)),
    );
}

fn console_row(
    ui: &mut Ui,
    row: &ConsoleRow,
    offset: i64,
    locale: Locale,
    palette: &theme::Theme,
    expanded: bool,
) -> egui::Response {
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), Sense::click());
    let color = level_color(row.level, palette);
    let label = tr(locale, level_key(row.level));
    let clock = model::format_clock(row.at_ms, offset);
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Button,
            true,
            format!("{clock} {label}: {}", row.message),
        )
    });
    let painter = ui.painter();
    if expanded || response.hovered() {
        painter.rect_filled(rect, 2.0, fill(palette.surface_muted));
    }
    if row.level == ConsoleLevel::Error {
        painter.rect_filled(
            Rect::from_min_size(rect.min, vec2(2.0, rect.height())),
            0.0,
            color,
        );
    }
    let mono = FontId::new(12.0, FontFamily::Monospace);
    let mut x = rect.left() + 6.0;
    let time = painter.layout_no_wrap(clock.clone(), mono.clone(), fill(palette.text_muted));
    painter.galley(
        pos2(x, rect.center().y - time.size().y / 2.0),
        time,
        fill(palette.text_muted),
    );
    x += 94.0;
    paint_level(painter, pos2(x + 6.0, rect.center().y), row.level, color);
    let level = painter.layout_no_wrap(
        label.to_owned(),
        FontId::new(12.0, family(FAMILY_SEMIBOLD)),
        color,
    );
    painter.galley(
        pos2(x + 16.0, rect.center().y - level.size().y / 2.0),
        level,
        color,
    );
    x += 96.0;
    let origin = model::console_origin(row.source.as_deref(), row.line);
    let origin_w = if origin.is_some() {
        (rect.width() * 0.28).min(260.0)
    } else {
        0.0
    };
    let message_w = (rect.right() - x - origin_w - 12.0).max(40.0);
    let message = elided(
        ui,
        &row.message,
        mono.clone(),
        fill(palette.text),
        message_w,
    );
    ui.painter().galley(
        pos2(x, rect.center().y - message.size().y / 2.0),
        message,
        fill(palette.text),
    );
    if let Some(origin) = &origin {
        // Keep the end of the source (file name and line) when it does not fit.
        let shown = tail_chars(origin, (origin_w / 7.0) as usize);
        let galley = ui.painter().layout_no_wrap(
            shown,
            FontId::new(11.0, FontFamily::Monospace),
            fill(palette.text_muted),
        );
        ui.painter().galley(
            pos2(
                rect.right() - 6.0 - galley.size().x,
                rect.center().y - galley.size().y / 2.0,
            ),
            galley,
            fill(palette.text_muted),
        );
    }
    focus_ring(ui, &response, fill(palette.focus));
    response
}

/// Last `max` characters of `text`, prefixed with "…" when cut.
fn tail_chars(text: &str, max: usize) -> String {
    let count = text.chars().count();
    if count <= max || max < 2 {
        return text.to_owned();
    }
    let skip = count - (max - 1);
    format!("…{}", text.chars().skip(skip).collect::<String>())
}

fn network_row(ui: &mut Ui, row: &NetworkRow, offset: i64, locale: Locale, palette: &theme::Theme) {
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), Sense::hover());
    let failed = row.failed();
    let painter = ui.painter();
    if failed {
        painter.rect_filled(
            Rect::from_min_size(rect.min, vec2(2.0, rect.height())),
            0.0,
            fill(palette.danger),
        );
    }
    let ink = if failed {
        fill(palette.danger)
    } else {
        fill(palette.text)
    };
    let muted = fill(palette.text_muted);
    let mono = FontId::new(12.0, FontFamily::Monospace);
    let error = row.error.as_deref().filter(|e| !e.is_empty());
    let status = match (row.status, error) {
        (Some(status), _) => status.to_string(),
        (None, Some(_)) => tr(locale, Key::NetworkFailedLabel).to_owned(),
        (None, None) if !row.completed => tr(locale, Key::NetworkPending).to_owned(),
        (None, None) => "—".to_owned(),
    };
    // The engine's error text follows the URL so the status column stays short.
    let url = match error {
        Some(error) => format!("{} — {error}", row.url),
        None => row.url.clone(),
    };
    let size = row
        .bytes
        .map(|b| model::format_size(locale, b))
        .unwrap_or_else(|| "—".into());
    let time = row
        .duration_ms
        .map(|d| model::format_duration(locale, d))
        .unwrap_or_else(|| "—".into());
    let fixed = 92.0 + 56.0 + 78.0 + 84.0 + 70.0 + 64.0;
    let flex = (rect.width() - fixed).max(60.0);
    let cells: [(String, f32, Color32); 7] = [
        (model::format_clock(row.at_ms, offset), 92.0, muted),
        (row.method.clone(), 56.0, ink),
        (status.clone(), 78.0, ink),
        (row.kind.clone(), 84.0, muted),
        (url.clone(), flex, ink),
        (size, 70.0, muted),
        (time, 64.0, muted),
    ];
    let mut x = rect.left() + 4.0;
    for (i, (text, width, color)) in cells.iter().enumerate() {
        if i == 2 && failed {
            paint_level(
                ui.painter(),
                pos2(x + 5.0, rect.center().y),
                ConsoleLevel::Error,
                *color,
            );
            let g = elided(ui, text, mono.clone(), *color, width - 18.0);
            ui.painter().galley(
                pos2(x + 13.0, rect.center().y - g.size().y / 2.0),
                g,
                *color,
            );
        } else {
            let g = elided(ui, text, mono.clone(), *color, width - 6.0);
            ui.painter()
                .galley(pos2(x, rect.center().y - g.size().y / 2.0), g, *color);
        }
        x += width;
    }
    let tip = format!("{} {}\n{}", row.method, url, status);
    response.on_hover_text(tip);
}

fn activity_row(
    ui: &mut Ui,
    item: &ActivityItem,
    offset: i64,
    locale: Locale,
    palette: &theme::Theme,
) {
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), Sense::hover());
    let (color, icon_level) = match item.outcome {
        Outcome::Ok => (fill(palette.action), None),
        Outcome::Error => (fill(palette.danger), Some(ConsoleLevel::Error)),
        Outcome::Info => (fill(palette.text_muted), None),
    };
    let mono = FontId::new(12.0, FontFamily::Monospace);
    let painter = ui.painter();
    let mut x = rect.left() + 4.0;
    let time = painter.layout_no_wrap(
        model::format_clock(item.at_ms, offset),
        mono.clone(),
        fill(palette.text_muted),
    );
    painter.galley(
        pos2(x, rect.center().y - time.size().y / 2.0),
        time,
        fill(palette.text_muted),
    );
    x += 94.0;
    match icon_level {
        Some(level) => paint_level(painter, pos2(x + 6.0, rect.center().y), level, color),
        None => {
            painter.circle_filled(pos2(x + 6.0, rect.center().y), 3.0, color);
        }
    }
    let kind = elided(
        ui,
        tr(locale, kind_key(item.kind)),
        FontId::new(12.0, family(FAMILY_SEMIBOLD)),
        fill(palette.text),
        110.0,
    );
    ui.painter().galley(
        pos2(x + 16.0, rect.center().y - kind.size().y / 2.0),
        kind,
        fill(palette.text),
    );
    x += 132.0;
    let detail_w = if item.detail.is_some() {
        (rect.width() * 0.3).min(280.0)
    } else {
        0.0
    };
    let summary_ink = if item.outcome == Outcome::Error {
        fill(palette.danger)
    } else {
        fill(palette.text)
    };
    let summary = elided(
        ui,
        &item.summary,
        mono.clone(),
        summary_ink,
        (rect.right() - x - detail_w - 10.0).max(40.0),
    );
    ui.painter().galley(
        pos2(x, rect.center().y - summary.size().y / 2.0),
        summary,
        summary_ink,
    );
    if let Some(detail) = &item.detail {
        let g = elided(
            ui,
            detail,
            FontId::new(11.0, FontFamily::Monospace),
            fill(palette.text_muted),
            detail_w,
        );
        ui.painter().galley(
            pos2(
                rect.right() - 4.0 - g.size().x,
                rect.center().y - g.size().y / 2.0,
            ),
            g,
            fill(palette.text_muted),
        );
    }
    let outcome = match item.outcome {
        Outcome::Ok => tr(locale, Key::OutcomeOk),
        Outcome::Error => tr(locale, Key::OutcomeError),
        Outcome::Info => tr(locale, kind_key(item.kind)),
    };
    let tip = match &item.detail {
        Some(d) => format!("{outcome}\n{}\n{d}", item.summary),
        None => format!("{outcome}\n{}", item.summary),
    };
    response.on_hover_text(tip);
}

/// Inspector toggle icon (`paint_icon` family): a window with a docked bottom pane.
pub(crate) fn paint_inspector_icon(painter: &egui::Painter, center: egui::Pos2, ink: Color32) {
    let stroke = Stroke::new(1.5_f32, ink);
    let r = Rect::from_center_size(center, vec2(14.0, 12.0));
    painter.rect_stroke(r, 1.5, stroke, egui::StrokeKind::Middle);
    painter.line_segment(
        [
            pos2(r.left(), r.bottom() - 4.5),
            pos2(r.right(), r.bottom() - 4.5),
        ],
        stroke,
    );
}

#[cfg(test)]
mod tests {
    use super::tail_chars;

    #[test]
    fn spec012_origin_keeps_its_end_when_cut() {
        assert_eq!(
            tail_chars("https://a.test/app.js:12", 40),
            "https://a.test/app.js:12"
        );
        assert_eq!(tail_chars("https://a.test/app.js:12", 10), "…app.js:12");
        assert_eq!(tail_chars("abc", 1), "abc");
    }
}
