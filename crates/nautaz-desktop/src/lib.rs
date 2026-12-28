//! Native observer: no webview, no network or browser API exposed to UI content.
//!
//! The frame follows the Nautaz brand manual v2.1: Abisal signature bar,
//! Sal/Bruma surfaces, Canal action, Manrope type and the Paso app icon.
//! The pages keep their own colors; this theme owns only the Nautaz frame.
use eframe::egui::{
    self, Color32, FontData, FontDefinitions, FontFamily, FontId, Frame, Margin, Stroke,
    TextureHandle, TextureOptions,
};
use i18n::{Key, Locale, tr};
use monitor::{Backend, Launch, MonitorPref};
use nautaz_protocol::{Command, LayoutState, Phase, respond};
use nautaz_runtime::window::{PageSurface, Pump, SharedSurface, WindowHost, WindowInputs};
use nautaz_runtime::{BrowserEngine, SocketRequest};
use nautaz_theme::{self as theme, Rgb, density};
use settings::{LocalePref, Prefs, ThemePref};
use shell::{Control, SpaceView};
use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

pub mod about_ui;
mod agent_glow;
pub mod agent_glow_model;
mod agent_glow_ui;
mod agent_icons;
pub mod agent_identity;
pub mod artifacts_model;
mod artifacts_ui;
pub mod canopy_ui;
mod commands;
pub mod connect_port;
pub mod connect_wizard_model;
mod connect_wizard_ui;
pub mod credentials_i18n;
pub mod credentials_model;
mod credentials_ui;
pub mod engines_i18n;
pub mod engines_model;
pub mod engines_port;
mod engines_ui;
mod favicon_ui;
mod file_chooser;
pub mod file_chooser_model;
pub mod frame_rate;
pub mod group_model;
mod group_ui;
pub mod handoff_i18n;
pub mod handoff_model;
mod handoff_ui;
pub mod i18n;
pub mod insights;
mod insights_ui;
mod inspector;
pub mod inspector_model;
mod layout_ui;
pub mod library_i18n;
pub mod library_model;
pub mod library_port;
mod library_ui;
mod memory_ui;
pub mod monitor;
mod monitor_ui;
#[cfg(all(unix, not(target_os = "macos")))]
mod monitor_x11;
pub mod network_ui;
pub mod observe;
mod panel;
pub mod perf;
mod prefs_ui;
mod projects_ui;
pub mod report_brands_model;
mod report_brands_ui;
mod reports_ui;
pub mod review_i18n;
pub mod review_model;
mod review_ui;
pub mod session_model;
mod session_ui;
pub mod settings;
pub mod settings_nav;
mod shell;
pub mod supervision_model;
mod supervision_ui;
pub mod textures;
pub mod updates_i18n;
pub mod updates_model;
pub mod updates_port;
mod updates_ui;
pub mod upload_limits_model;
pub mod workspace;

pub use prefs_ui::set_version;

pub(crate) const ICON_128: &[u8] =
    include_bytes!("../../../docs/manual-marca/assets/nautaz-icono-128.png");
const ICON_256: &[u8] = include_bytes!("../../../docs/manual-marca/assets/nautaz-icono-256.png");
const MANROPE_REGULAR: &[u8] =
    include_bytes!("../../../docs/manual-marca/assets/Manrope-Regular.ttf");
const MANROPE_SEMIBOLD: &[u8] =
    include_bytes!("../../../docs/manual-marca/assets/Manrope-SemiBold.ttf");
const MANROPE_BOLD: &[u8] = include_bytes!("../../../docs/manual-marca/assets/Manrope-Bold.ttf");

/// Spec 010: CEF is pumped at least every 1/60 s, whatever the monitor rate. CEF 154 only
/// asks for immediate work through `on_schedule_message_pump_work` (never a delay), so its
/// own timers (the 15 fps OSR frame timer, JS timers) run on this pump: a 33 ms timer, as
/// in cefclient, made page frames arrive 17 or 33+ ms late (measured, spec 010).
const MAX_PUMP_INTERVAL: Duration = Duration::from_micros(16_667);
/// Longest sleep of a window with no engine; input, stdin and the socket wake it at once.
const IDLE_INTERVAL: Duration = Duration::from_millis(250);
/// Spec 010: frames requested by CEF are at most ~60/s. Pages paint at 15 fps each
/// (`windowless_frame_rate`), so four spaces fit; honoring every request at once drew
/// 110-140 frames/s for the same page frames. Input, resize and commands are not capped.
const MIN_CEF_FRAME_INTERVAL: Duration = Duration::from_micros(16_667);

/// When the UI pumped CEF last and the earliest pump CEF still waits for; shared with the
/// pump waker, which runs on any thread.
struct FrameClock {
    epoch: Instant,
    last_frame_ns: AtomicU64,
    /// Earliest requested pump (ns since `epoch`), `u64::MAX` = none. A request that lands
    /// while egui is still drawing is taken as served by that frame, so the end of `update`
    /// asks again for whatever is pending; the pump at the start of a frame clears it.
    pending_ns: AtomicU64,
}

impl FrameClock {
    fn new() -> Self {
        Self {
            epoch: Instant::now(),
            last_frame_ns: AtomicU64::new(0),
            pending_ns: AtomicU64::new(u64::MAX),
        }
    }

    fn now(&self) -> Duration {
        self.epoch.elapsed()
    }

    /// Start of a frame, right before pumping CEF: earlier requests are served now.
    fn mark_frame(&self) {
        self.last_frame_ns
            .store(self.now().as_nanos() as u64, Ordering::Relaxed);
        self.pending_ns.store(u64::MAX, Ordering::Relaxed);
    }

    /// Records a CEF request of `delay` and returns how long to wait: never sooner than
    /// `MIN_CEF_FRAME_INTERVAL` after the last frame.
    fn request(&self, delay: Duration) -> Duration {
        let now = self.now();
        let last = Duration::from_nanos(self.last_frame_ns.load(Ordering::Relaxed));
        let wait = delay.max((last + MIN_CEF_FRAME_INTERVAL).saturating_sub(now));
        self.pending_ns
            .fetch_min((now + wait).as_nanos() as u64, Ordering::Relaxed);
        wait
    }

    /// Wait until the pending CEF request, if any arrived since the frame started.
    fn pending_wait(&self) -> Option<Duration> {
        let pending = self.pending_ns.load(Ordering::Relaxed);
        (pending != u64::MAX).then(|| Duration::from_nanos(pending).saturating_sub(self.now()))
    }
}

/// `request_repaint_after` that really waits `wait`: egui subtracts the predicted frame
/// time (`RawInput::predicted_dt`, 1/60 s unless the integration sets it; eframe does not),
/// so a plain 16 ms request meant "repaint now" and the window redrew at the monitor rate.
fn repaint_after(ctx: &egui::Context, wait: Duration) {
    if wait.is_zero() {
        ctx.request_repaint();
        return;
    }
    let predicted = Duration::from_secs_f32(egui::RawInput::default().predicted_dt);
    ctx.request_repaint_after(wait + predicted);
}

const FAMILY_REGULAR: &str = "nautaz-manrope";
const FAMILY_SEMIBOLD: &str = "nautaz-manrope-semibold";
const FAMILY_BOLD: &str = "nautaz-manrope-bold";

struct Viewer {
    /// Host decorator (quotas, `capabilities.display`/`window`) around the CEF engine; the
    /// same path stdin and `serve` use.
    /// Spec 016: shared with the running command task (cooperative, same thread).
    engine: commands::SharedEngine,
    /// Spec 016: command queue and the running task.
    runner: commands::Runner,
    /// Spec 016: what the UI draws from, copied while the engine is free.
    engine_view: commands::EngineView,
    /// The engine's message loop; `None` without an engine.
    pump: Option<Pump>,
    /// Spec 016: `capabilities.window` facts to merge once the engine is free.
    pending_facts: Vec<serde_json::Value>,
    /// Spec 016: when each space was last drawn, and the OSR rate applied to it.
    drawn: HashMap<String, Instant>,
    frame_rates: HashMap<String, i32>,
    /// Spec 016: OSR rate of drawn spaces (`NAUTAZ_WINDOW_FPS`).
    window_fps: i32,
    rx: mpsc::Receiver<Vec<u8>>,
    /// Spec 009: requests from the daemon socket (`nautaz cli`/`mcp`); `None` = stdin only.
    socket: Option<mpsc::Receiver<SocketRequest>>,
    /// Spec 010: one texture per drawn space (GPU BGRA upload, CPU fallback).
    textures: textures::Textures,
    logo: TextureHandle,
    logo_large: TextureHandle,
    /// Spec 015: Canopy Ruler icon of the About modal.
    canopy_logo: TextureHandle,
    closing: bool,
    close_deadline: Option<Instant>,
    prefs: Prefs,
    /// Shared with the engine (`layout` command); the last user or agent action wins.
    layout: Arc<Mutex<LayoutState>>,
    /// UI layout action, run through the engine after drawing (no surface lock held).
    pending_layout: Option<Command>,
    /// Spec 015: Canopy menu action (space, action), run after drawing like layout.
    pending_canopy: Option<(String, canopy_ui::CanopyAction)>,
    /// Spec 010: opt-in render instrumentation (`NAUTAZ_PERF=1`).
    perf: perf::Perf,
    /// Spec 010: last frame start, read by the CEF pump waker to cap CEF-driven frames.
    clock: Arc<FrameClock>,
    /// Spec 013: monitors detected at launch, the choice and its source.
    launch: Launch,
    /// Spec 013: X11 scale (`Xft.dpi` / 96) used to convert pixels to egui points.
    scale: f64,
    /// Spec 012: presentation state (selection, filter, scale mode, splitters).
    view: Presentation,
    /// stdin still delivers commands (EOF = the controller is gone).
    stdin_open: bool,
    /// Spec 012: favicon texture per space and the favicon generation it shows.
    /// The icon's luminance is computed once, at upload, for its contrast chip.
    favicons: HashMap<String, FaviconSlot>,
    /// Spec 012 phase B: copies of the inspected space's buffers.
    inspector: inspector::InspectorData,
    /// Spec 014: SEO and lab metrics of the inspected space, read on demand.
    insights: insights_ui::InsightsData,
    /// Local time zone offset (seconds east of UTC) for inspector timestamps.
    clock_offset: i64,
    /// `capabilities.profileMode` / `profileName` (application-wide).
    profile: Option<(String, String)>,
    /// Spec 018: the "Sesión" sections, the session chips and the default profile.
    sessions: session_ui::SessionUi,
    /// Spec 019: the «Grabaciones y capturas» preferences section.
    artifacts: artifacts_ui::ArtifactsUi,
    /// Spec 043-A: review groups (bar, panel badges) and the «Viewports» section.
    groups: group_ui::GroupUi,
    /// Spec 043: the «Accesibilidad» and «Comparar» inspector tabs.
    review: review_ui::ReviewUi,
    /// Spec 042-B: «Agentes», «Perfiles de QA» and the manual control.
    supervision: supervision_ui::SupervisionUi,
    /// Spec 053: handoff strips, notices and notifications.
    handoff: handoff_ui::HandoffUi,
    /// Spec 044-A: the «Informes» section (saved report brands) and its eyedropper.
    brands: report_brands_ui::BrandsUi,
    /// Spec 042-A: the «Conectar mi agente» assistant and the «Agentes» summary.
    connect: connect_wizard_ui::ConnectUi,
    /// Spec 052: the «Credenciales» section and the space menu's credentials toggle.
    credentials: credentials_ui::CredentialsUi,
    /// Specs 055–057: «Motores web», and what the window says without an engine.
    engines: engines_ui::EnginesUi,
    updates: updates_ui::UpdatesUi,
    /// Spec 057: «Inicio», «Proyectos» and «Informes», and the run of a project.
    library: library_ui::LibraryUi,
    /// Spec 054: the agent activity glow over the page panels (window only).
    glow: agent_glow::GlowUi,
}

/// Spec 012: favicon generation shown and its texture with the icon luminance.
type FaviconSlot = (u64, Option<(TextureHandle, Option<f32>)>);

/// Spec 012 presentation state. Local only: it never reaches a browser and selecting or
/// resizing never recreates one.
#[derive(Debug, Default)]
struct Presentation {
    selected: Option<String>,
    filter: String,
    zoom: shell::Zoom,
    /// Live width of the expanded list (persisted when a drag ends).
    sidebar_width: f32,
    /// Splitter fractions per layout shape (`grid:2x2:c`, `mixed`, …).
    fractions: HashMap<String, Vec<f32>>,
    /// Focused space seen last frame: a new focus (user or agent) becomes the selection.
    last_maximized: Option<String>,
    /// Spec 012 phase B: shared inspector state.
    inspector: inspector::InspectorView,
    /// Visual scale each space was drawn at last frame (shown in Details).
    scales: HashMap<String, f32>,
    /// Panel rects drawn last frame (reported to the `ui.view` test hook).
    placed: Vec<(String, egui::Rect)>,
    /// Spec 053: handoff strip rects drawn last frame (reported by `ui.view`/`ui.handoff`).
    handoff_rects: HashMap<String, egui::Rect>,
    /// Workspace (mosaic) rect drawn last frame.
    workspace_rect: Option<egui::Rect>,
    /// The balanced grid scrolls locally (rows would fall under the minimum height).
    scrolls: bool,
    /// Splitter shapes the user moved since the last save.
    touched_splits: std::collections::BTreeSet<String>,
    /// Spec 014: `ui.view` `prefs.open` request, applied when the header is drawn.
    prefs_request: Option<bool>,
    /// Spec 014: the preferences panel is open (reported to `ui.view`).
    prefs_open: bool,
    /// Spec 014: give the focus back to the gear (the panel closed with Esc or ✕).
    prefs_focus_gear: bool,
    /// Spec 014: the panel's rect last frame (reported to `ui.view`).
    prefs_rect: Option<egui::Rect>,
    /// Spec 014 test hook: raw input (`ui.view` `prefs.key` / `prefs.clickAt`) fed to the
    /// next frame through `raw_input_hook`, so egui handles it like real input. Only the
    /// window's own input state changes: the OS pointer never moves.
    inject: Vec<egui::Event>,
    /// Spec 014 test hook: open the panel as the keyboard does (focus on the first control).
    prefs_keyboard: bool,
    /// Spec 014: a control of the panel has the keyboard focus (reported to `ui.view`).
    prefs_focus_in_panel: bool,
    /// Settings modal: selected section (memory only), search text, whether the search
    /// field had the focus last frame, and pending focus moves (first control of the
    /// section after a keyboard open, the selected nav item, the About item).
    prefs_section: settings_nav::Section,
    prefs_search: String,
    prefs_search_focused: bool,
    prefs_focus_first: bool,
    /// Test hook `ui.view prefs {reveal:"agents"}`: scroll the connection rows into view.
    prefs_reveal_agents: bool,
    /// Spec 053: `ui.view prefs {reveal:"handoff"}` scrolls to the notification switch.
    prefs_reveal_handoff: bool,
    /// Spec 047: `ui.view prefs {reveal:"firefox"}` scrolls to that engine.
    prefs_reveal_firefox: bool,
    prefs_focus_nav: bool,
    prefs_focus_about: bool,
    /// Spec 015: last failed Canopy menu action (shown in that space's menu).
    canopy_error: Option<canopy_ui::CanopyError>,
    /// Spec 015: the About modal is open, its rect last frame and whether it opened by
    /// keyboard (focus goes to its close button).
    about_open: bool,
    about_rect: Option<egui::Rect>,
    about_take_focus: bool,
    /// Spec 015: the system opener failed for the store link (shown in the modal).
    about_link_error: Option<String>,
    /// Spec 015 test hook: open (`true`) or close the "…" menu of a space next frame.
    menu_request: Option<(String, bool)>,
    /// Spec 015: space whose "…" menu was drawn last frame and the menu rect.
    menu_open: Option<(String, egui::Rect)>,
}

impl Viewer {
    fn set_theme(&mut self, ctx: &egui::Context, theme: ThemePref) {
        if let Err(e) = self.prefs.set_theme(theme) {
            eprintln!("nautaz desktop: warning: cannot save preferences: {e}");
        }
        ctx.set_theme(theme_preference(self.prefs.theme()));
    }

    fn set_locale(&mut self, locale: LocalePref) {
        if let Err(e) = self.prefs.set_locale(locale) {
            eprintln!("nautaz desktop: warning: cannot save preferences: {e}");
        }
    }

    /// Spec 013: saves the monitor preference (next launch) and, for a connected
    /// monitor, moves the window there now. Returns the monitor it moved to.
    fn set_monitor(
        &mut self,
        ctx: &egui::Context,
        pref: MonitorPref,
        move_now: bool,
    ) -> Option<String> {
        if let Err(e) = self.prefs.set_monitor(pref.clone()) {
            eprintln!("nautaz desktop: warning: cannot save preferences: {e}");
        }
        self.launch.saved = self.prefs.settings().monitor.clone();
        let (_, fact) = self.launch.facts();
        self.merge_window_fact(serde_json::json!({ "monitor": fact }));
        if !move_now {
            return None;
        }
        let monitor = monitor::choose(&pref, self.launch.backend, &self.launch.monitors).monitor?;
        let rect = monitor::place(&monitor, self.scale);
        let points = |v: i32| (v as f64 / self.scale) as f32;
        ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(
            points(rect.width as i32),
            points(rect.height as i32),
        )));
        ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(egui::pos2(
            points(rect.x),
            points(rect.y),
        )));
        Some(monitor.name)
    }

    /// Spec 013: the monitor selector exists only on X11 with detected monitors.
    fn monitor_available(&self) -> bool {
        self.launch.backend == Backend::X11 && !self.launch.monitors.is_empty()
    }
    /// Desktop-only stdin hook for tests: `{"id":"1","method":"ui.settings",
    /// "params":{"theme":"dark","locale":"en"}}` applies the same path as the
    /// top-bar controls; without params it only reports. Spec 013 adds
    /// `"monitor":"<name>|primary|cursor"` (saved) and `"moveNow":true` (move the
    /// window like the menu does). Spec 012 adds `"distribution":"auto|grid|mixed"` and
    /// `"sidebarCollapsed":bool` (saved workspace prefs). Not part of the protocol.
    fn ui_command(
        &mut self,
        ctx: &egui::Context,
        line: &[u8],
        start: Instant,
    ) -> Option<nautaz_protocol::Response> {
        let value: serde_json::Value = serde_json::from_slice(line).ok()?;
        if value.get("method")?.as_str()? != "ui.settings" {
            return None;
        }
        let id = value
            .get("id")
            .and_then(|v| v.as_str())
            .unwrap_or("invalid")
            .to_owned();
        let params = value.get("params").cloned().unwrap_or_default();
        let field = |name: &str| params.get(name).map(|v| v.as_str().unwrap_or(""));
        let theme = match field("theme") {
            None => None,
            Some(v) => match ThemePref::parse(v) {
                Some(t) => Some(t),
                None => return Some(respond(id, start, Err(format!("invalid theme {v:?}")))),
            },
        };
        let locale = match field("locale") {
            None => None,
            Some(v) => match LocalePref::parse(v) {
                Some(l) => Some(l),
                None => return Some(respond(id, start, Err(format!("invalid locale {v:?}")))),
            },
        };
        let monitor = match field("monitor") {
            None => None,
            Some(v) => match MonitorPref::parse(v) {
                Ok(m) => Some(m),
                Err(e) => return Some(respond(id, start, Err(e))),
            },
        };
        let distribution = match field("distribution") {
            None => None,
            Some(v) => match settings::DistributionPref::parse(v) {
                Some(d) => Some(d),
                None => {
                    return Some(respond(
                        id,
                        start,
                        Err(format!("invalid distribution {v:?}")),
                    ));
                }
            },
        };
        let collapsed = match params.get("sidebarCollapsed") {
            None => None,
            Some(v) => match v.as_bool() {
                Some(b) => Some(b),
                None => {
                    return Some(respond(
                        id,
                        start,
                        Err::<serde_json::Value, String>(
                            "sidebarCollapsed must be a boolean".into(),
                        ),
                    ));
                }
            },
        };
        if distribution.is_some() || collapsed.is_some() {
            let mut workspace = self.prefs.settings().workspace;
            workspace.distribution = distribution.unwrap_or(workspace.distribution);
            workspace.sidebar_collapsed = collapsed.unwrap_or(workspace.sidebar_collapsed);
            if let Err(e) = self.prefs.set_workspace(workspace) {
                eprintln!("nautaz desktop: warning: cannot save preferences: {e}");
            }
        }
        let move_now = params
            .get("moveNow")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let mut moved = None;
        if let Some(monitor) = monitor {
            moved = self.set_monitor(ctx, monitor, move_now);
        }
        if let Some(theme) = theme {
            self.set_theme(ctx, theme);
        }
        if let Some(locale) = locale {
            self.set_locale(locale);
        }
        let saved = self.prefs.settings();
        Some(respond(
            id,
            start,
            Ok::<_, String>(serde_json::json!({
                "theme": saved.theme.as_str(),
                "locale": saved.locale.as_str(),
                "effectiveTheme": self.prefs.theme().as_str(),
                "themeForced": self.prefs.theme_forced(),
                "effectiveLocale": self.prefs.locale().code(),
                "workspace": {
                    "distribution": saved.workspace.distribution.as_str(),
                    "sidebarCollapsed": saved.workspace.sidebar_collapsed,
                    "sidebarWidth": saved.workspace.sidebar_width,
                },
                "inspector": {
                    "open": saved.inspector.open,
                    "height": saved.inspector.height,
                    "tab": saved.inspector.tab.as_str(),
                    "consoleLevel": saved.inspector.console_level.as_str(),
                    "networkFailedOnly": saved.inspector.network_failed_only,
                },
                "splits": saved.splits.iter().map(|(k, f)| {
                    let f: Vec<f64> = f.iter().map(|v| ((*v as f64) * 10_000.0).round() / 10_000.0).collect();
                    (k.clone(), f)
                }).collect::<std::collections::BTreeMap<_, _>>(),
                "monitor": saved.monitor.as_str(),
                "movedTo": moved,
                "path": self.prefs.path().map(|p| p.display().to_string()),
            })),
        ))
    }
}

impl Viewer {
    /// Desktop-only stdin hook for tests (spec 012): `{"method":"ui.view","params":
    /// {"select":"ID"|null,"zoom":"fit|actual","filter":"text","fractions":{"<shape>":
    /// [..]},"inspector":{..}}}` sets the local presentation like the list, the toolbar,
    /// the splitters, the filter and the inspector controls do; without params it only
    /// reports (panel rects, scales, inspector state and counts of the last frame). Never
    /// touches a browser. Not part of the protocol.
    ///
    /// Spec 015 adds `"about":{"open":bool,"keyboard":bool}` (opens the About modal as the
    /// settings navigation item does; `keyboard` = focus on its close button) and
    /// `"menu":{"space":"ID","open":bool}` (opens/closes that panel's "…" menu with its
    /// Canopy section, as a click on "…"). The report adds `about` (`open`, `rect`),
    /// `menu` (`space`, `rect` of the open menu or `null`) and `canopy` (active layers
    /// per drawn panel). Toggling a layer is `ui.canopy` (same function as the menu).
    ///
    /// Settings modal: `"prefs":{"open":bool,"keyboard":bool,"key":"Escape",
    /// "clickAt":[x,y],"section":"appearance|window|viewports|sessions|recordings|data|shortcuts",
    /// "search":"text"}`; the report's `prefs` has `open`, `rect` (the modal),
    /// `focusInPanel`, `section`, `search` and `sections` (visible navigation ids).
    fn ui_view_command(
        &mut self,
        line: &[u8],
        start: Instant,
    ) -> Option<nautaz_protocol::Response> {
        let value: serde_json::Value = serde_json::from_slice(line).ok()?;
        if value.get("method")?.as_str()? != "ui.view" {
            return None;
        }
        let id = value
            .get("id")
            .and_then(|v| v.as_str())
            .unwrap_or("invalid")
            .to_owned();
        let params = value.get("params").cloned().unwrap_or_default();
        if let Some(select) = params.get("select") {
            self.view.selected = select.as_str().map(str::to_owned);
            if select.is_string() {
                self.open_page(library_ui::Page::Spaces);
            }
        }
        // Spec 057: `"page":"spaces|home|projects|reports"`, as its buttons do.
        if let Some(page) = params.get("page") {
            match page.as_str().and_then(library_ui::Page::parse) {
                Some(page) => self.open_page(page),
                None => return Some(respond(id, start, Err(format!("invalid page {page}")))),
            }
        }
        match params.get("zoom").map(|v| v.as_str().unwrap_or("")) {
            None => {}
            Some("fit") => self.view.zoom = shell::Zoom::Fit,
            Some("actual") => self.view.zoom = shell::Zoom::Actual,
            Some(v) => return Some(respond(id, start, Err(format!("invalid zoom {v:?}")))),
        }
        if let Some(filter) = params.get("filter").and_then(|v| v.as_str()) {
            self.view.filter = filter.to_owned();
        }
        // Same effect as dragging a splitter: fractions of a layout shape, then saved.
        if let Some(map) = params.get("fractions").and_then(|v| v.as_object()) {
            for (key, value) in map {
                let fractions: Option<Vec<f32>> = value
                    .as_array()
                    .and_then(|items| items.iter().map(|v| v.as_f64().map(|f| f as f32)).collect());
                match fractions {
                    Some(f) if settings::valid_split(key, &f) => {
                        let sum: f32 = f.iter().sum();
                        self.view
                            .fractions
                            .insert(key.clone(), f.iter().map(|v| v / sum).collect());
                        self.view.touched_splits.insert(key.clone());
                    }
                    _ => {
                        return Some(respond(
                            id,
                            start,
                            Err(format!("invalid fractions {key:?}")),
                        ));
                    }
                }
            }
        }
        if let Some(prefs) = params.get("prefs") {
            if let Some(name) = prefs.get("key").and_then(|k| k.as_str()) {
                // Optional modifiers: `Shift+Tab`, `Ctrl+Plus`.
                let mut modifiers = egui::Modifiers::NONE;
                let mut rest = name;
                while let Some((modifier, tail)) =
                    rest.split_once('+').filter(|(_, t)| !t.is_empty())
                {
                    match modifier {
                        "Ctrl" => modifiers |= egui::Modifiers::COMMAND,
                        "Shift" => modifiers |= egui::Modifiers::SHIFT,
                        "Alt" => modifiers |= egui::Modifiers::ALT,
                        _ => break,
                    }
                    rest = tail;
                }
                let Some(key) = egui::Key::from_name(rest) else {
                    return Some(respond(id, start, Err(format!("invalid key {name:?}"))));
                };
                for pressed in [true, false] {
                    self.view.inject.push(egui::Event::Key {
                        key,
                        physical_key: None,
                        pressed,
                        repeat: false,
                        modifiers,
                    });
                }
            }
            if let Some([x, y]) = prefs
                .get("clickAt")
                .and_then(|v| serde_json::from_value::<[f32; 2]>(v.clone()).ok())
            {
                let pos = egui::pos2(x, y);
                self.view.inject.push(egui::Event::PointerMoved(pos));
                for pressed in [true, false] {
                    self.view.inject.push(egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    });
                }
            }
            if prefs.get("keyboard").and_then(|v| v.as_bool()) == Some(true) {
                self.view.prefs_keyboard = true;
            }
            if prefs.get("reveal").and_then(|v| v.as_str()) == Some("agents") {
                self.view.prefs_reveal_agents = true;
            }
            if prefs.get("reveal").and_then(|v| v.as_str()) == Some("handoff") {
                self.view.prefs_reveal_handoff = true;
            }
            if prefs.get("reveal").and_then(|v| v.as_str()) == Some("firefox") {
                self.view.prefs_reveal_firefox = true;
            }
            if let Some(section) = prefs.get("section") {
                match section.as_str().and_then(settings_nav::Section::parse) {
                    Some(section) => self.view.prefs_section = section,
                    None => {
                        return Some(respond(
                            id,
                            start,
                            Err::<serde_json::Value, String>(format!(
                                "prefs.section must be one of {:?}",
                                settings_nav::Section::ALL.map(|s| s.id())
                            )),
                        ));
                    }
                }
            }
            if let Some(search) = prefs.get("search") {
                match search.as_str() {
                    Some(text) => self.view.prefs_search = text.to_owned(),
                    None => {
                        return Some(respond(
                            id,
                            start,
                            Err::<serde_json::Value, String>(
                                "prefs.search must be a string".into(),
                            ),
                        ));
                    }
                }
            }
        }
        if let Some(open) = params.get("prefs").and_then(|p| p.get("open")) {
            match open.as_bool() {
                Some(open) => self.view.prefs_request = Some(open),
                None => {
                    return Some(respond(
                        id,
                        start,
                        Err::<serde_json::Value, String>("prefs.open must be a boolean".into()),
                    ));
                }
            }
        }
        if let Some(about) = params.get("about") {
            match about.get("open").and_then(|v| v.as_bool()) {
                Some(true) => {
                    let keyboard = about.get("keyboard").and_then(|v| v.as_bool()) == Some(true);
                    self.open_about(keyboard);
                }
                Some(false) => self.view.about_open = false,
                None => {
                    return Some(respond(
                        id,
                        start,
                        Err::<serde_json::Value, String>("about.open must be a boolean".into()),
                    ));
                }
            }
        }
        if let Some(menu) = params.get("menu") {
            let space = menu.get("space").and_then(|v| v.as_str());
            let open = menu.get("open").map_or(Some(true), |v| v.as_bool());
            match (space, open) {
                (Some(space), Some(open)) => {
                    self.view.menu_request = Some((space.to_owned(), open));
                }
                _ => {
                    return Some(respond(
                        id,
                        start,
                        Err::<serde_json::Value, String>(
                            "menu needs a space string and an optional boolean open".into(),
                        ),
                    ));
                }
            }
        }
        if let Some(inspector) = params.get("inspector")
            && let Err(e) = self.ui_inspector_params(inspector)
        {
            return Some(respond(id, start, Err(e)));
        }
        let v = &self.view.inspector;
        let rect = |r: egui::Rect| serde_json::json!([r.left(), r.top(), r.width(), r.height()]);
        let data = &self.inspector;
        let cleared = data
            .space
            .as_ref()
            .and_then(|s| v.cleared.get(s))
            .copied()
            .unwrap_or(0);
        let counts = inspector_model::console_counts(&data.console, cleared);
        let network = inspector_model::network_counts(&data.network);
        let canopy: serde_json::Map<String, serde_json::Value> = self
            .view
            .placed
            .iter()
            .map(|(space, _)| {
                let active = self.engine_view.canopy_active(space);
                let names: Vec<&str> = active.iter().map(|t| t.as_str()).collect();
                (space.clone(), serde_json::json!(names))
            })
            .collect();
        // Spec 018: session chip per drawn panel (label, or null without sessions).
        let locale = self.prefs.locale();
        let sessions: serde_json::Map<String, serde_json::Value> = self
            .view
            .placed
            .iter()
            .map(|(space, _)| {
                let list = self.space_sessions(space);
                let chip = session_model::chip(locale, &list, &self.sessions.picker)
                    .map(|c| serde_json::json!({"label": c.label, "tooltip": c.tooltip, "count": list.len()}));
                (space.clone(), chip.unwrap_or(serde_json::Value::Null))
            })
            .collect();
        let mut report = serde_json::json!({
                "selected": self.view.selected,
                "zoom": match self.view.zoom { shell::Zoom::Fit => "fit", shell::Zoom::Actual => "actual" },
                "filter": self.view.filter,
                "workspace": self.view.workspace_rect.map(rect),
                "scrolls": self.view.scrolls,
                "panels": self.view.placed.iter().map(|(id, r)| serde_json::json!({"id": id, "rect": rect(*r)})).collect::<Vec<_>>(),
                "scales": self.view.scales,
                "about": {"open": self.view.about_open, "rect": self.view.about_rect.filter(|_| self.view.about_open).map(rect)},
                "menu": self.view.menu_open.as_ref().map(|(space, r)| serde_json::json!({"space": space, "rect": rect(*r)})),
                "canopy": canopy,
                "sessions": sessions,
                // Spec 042-B: actor chip, QA profile and manual control per drawn panel.
                "actors": self.view.placed.iter().map(|(space, _)| {
                    (space.clone(), self.actor_chip(space, locale).map_or(serde_json::Value::Null, |c| serde_json::json!({"label": c.label, "kind": c.kind.id(), "tooltip": c.tooltip, "stopped": c.stopped})))
                }).collect::<serde_json::Map<String, serde_json::Value>>(),
                "profiles": self.view.placed.iter().map(|(space, _)| {
                    let profile = self.engine_view.surfaces.iter().find_map(|shared| {
                        let surface = shared.lock().unwrap();
                        (surface.state().id == *space).then(|| surface.state().profile.clone())
                    }).flatten();
                    (space.clone(), serde_json::json!(profile))
                }).collect::<serde_json::Map<String, serde_json::Value>>(),
                "supervision": self.supervision_report(),
                // Spec 052 (C10, C13): sign-in chip and credentials policy per drawn panel.
                "credentials": self.credentials_view(locale),
                // Spec 057: the engine of the window, or why it has none.
                "engines": self.engines_report(locale),
                "network": self.view.placed.iter().map(|(space, _)| {
                    let badge = self.engine_view.surfaces.iter().find_map(|shared| {
                        let surface = shared.lock().unwrap();
                        (surface.state().id == *space)
                            .then(|| surface.state().routes.status(surface.state().policies.routes))
                    }).and_then(|routes| network_ui::badge(locale, &routes));
                    (space.clone(), badge.map_or(serde_json::Value::Null, |b| serde_json::json!({"label": b.label, "tooltip": b.tooltip, "icon": network_ui::BADGE_ICON})))
                }).collect::<serde_json::Map<String, serde_json::Value>>(),
                // Spec 054: the agent activity glow per drawn panel.
                "glow": self.glow_report()["panels"].clone(),
                // Spec 053: name, `status.handoff` and the strip or notice per drawn panel.
                "handoff": self.handoff_report(locale),
                "prefs": {
                    "open": self.view.prefs_open,
                    "rect": self.view.prefs_rect.filter(|_| self.view.prefs_open).map(rect),
                    "focusInPanel": self.view.prefs_open && self.view.prefs_focus_in_panel,
                    "section": settings_nav::reselect(self.view.prefs_section, &settings_nav::visible(locale, &self.view.prefs_search)).unwrap_or(self.view.prefs_section).id(),
                    "search": self.view.prefs_search,
                    "sections": settings_nav::visible(locale, &self.view.prefs_search).iter().map(|s| s.id()).collect::<Vec<_>>(),
                },
                "inspector": {
                    "open": v.open,
                    "collapsed": v.collapsed,
                    "tab": v.tab.as_str(),
                    "height": v.height,
                    "space": data.space,
                    "level": v.level.as_str(),
                    "consoleText": v.console_text,
                    "failedOnly": v.failed_only,
                    "networkText": v.network_text,
                    "activityText": v.activity_text,
                    "activityFrom": v.activity_from,
                    "activitySources": inspector_model::activity_sources(&data.activity),
                    "shownRows": v.shown_rows,
                    "cleared": cleared,
                    "console": {"all": counts.all, "errors": counts.errors, "warnings": counts.warnings, "dropped": data.console_dropped},
                    "network": {"total": network.total, "failed": network.failed, "pending": network.pending},
                    "activity": data.activity.len(),
                    // The latest rows as the tab draws them (kind, text, outcome).
                    "activityRows": inspector_model::recent_activity(&data.activity, 12),
                    "seo": self.insights_report(true),
                    "performance": self.insights_report(false),
                },
        });
        // Spec 056 (M04): the engine per drawn panel and what the panel says of it.
        report["updates"] = self.updates_report(locale);
        report["panelEngines"] = self.panel_engines(locale).into();
        // Spec 057: the page on screen (apart: the macro above is at its limit).
        report["library"] = self.page_report(locale);
        Some(respond(id, start, Ok::<_, String>(report)))
    }

    /// Spec 012 §14 keyboard shortcuts (documented in tooltips and the preferences
    /// menu). Ignored while a text field has focus; keys never reach a page.
    fn shortcuts(
        &mut self,
        ctx: &egui::Context,
        spaces: &[SpaceView],
        visible: &[usize],
        maximized: Option<&str>,
    ) {
        if ctx.wants_keyboard_input() {
            return;
        }
        use egui::{Key as K, Modifiers as M};
        let ctrl_shift = M::COMMAND | M::SHIFT;
        let (inspector, sidebar, focus, tab, step) = ctx.input_mut(|i| {
            let tab = [
                K::Num1,
                K::Num2,
                K::Num3,
                K::Num4,
                K::Num5,
                K::Num6,
                K::Num7,
                K::Num8,
            ]
            .iter()
            .position(|k| i.consume_key(M::COMMAND, *k));
            let step = if i.consume_key(M::ALT, K::ArrowDown) {
                1
            } else if i.consume_key(M::ALT, K::ArrowUp) {
                -1
            } else {
                0
            };
            (
                i.consume_key(M::COMMAND, K::J),
                i.consume_key(M::COMMAND, K::B),
                i.consume_key(ctrl_shift, K::F),
                tab,
                step,
            )
        });
        if inspector {
            let open = !self.view.inspector.open;
            self.set_inspector(open, None);
        }
        if let Some(index) = tab {
            self.set_inspector(true, Some(inspector_model::InspectorTab::ALL[index]));
        }
        if sidebar {
            let mut workspace = self.prefs.settings().workspace;
            workspace.sidebar_collapsed = !workspace.sidebar_collapsed;
            if let Err(e) = self.prefs.set_workspace(workspace) {
                eprintln!("nautaz desktop: warning: cannot save preferences: {e}");
            }
        }
        if focus {
            if maximized.is_some() {
                self.pending_layout = Some(layout_ui::layout_command("restore", None));
            } else if let Some(id) = self
                .view
                .selected
                .clone()
                .filter(|id| spaces.iter().any(|s| s.id == *id))
            {
                self.pending_layout = Some(layout_ui::layout_command("maximize", Some(id)));
            }
        }
        if step != 0 && !visible.is_empty() {
            let current = self
                .view
                .selected
                .as_ref()
                .and_then(|id| visible.iter().position(|i| spaces[*i].id == *id));
            let next = match current {
                Some(at) => (at as i64 + step).rem_euclid(visible.len() as i64) as usize,
                None if step > 0 => 0,
                None => visible.len() - 1,
            };
            let id = spaces[visible[next]].id.clone();
            if maximized.is_some_and(|m| m != id) {
                self.pending_layout = Some(layout_ui::layout_command("maximize", Some(id.clone())));
            }
            self.view.selected = Some(id);
        }
    }

    /// Spec 012 §14: saves the splitter shapes the user moved, once no drag is active.
    fn save_touched_splits(&mut self, ctx: &egui::Context) {
        if self.view.touched_splits.is_empty() || ctx.dragged_id().is_some() {
            return;
        }
        let touched = std::mem::take(&mut self.view.touched_splits);
        let mut splits = self.prefs.settings().splits.clone();
        for key in &touched {
            if let Some(fractions) = self.view.fractions.get(key)
                && settings::valid_split(key, fractions)
            {
                splits.insert(key.clone(), fractions.clone());
            }
        }
        // Bounded: drop shapes not touched now, oldest key order first.
        while splits.len() > settings::MAX_SAVED_SPLITS {
            let Some(victim) = splits.keys().find(|k| !touched.contains(*k)).cloned() else {
                break;
            };
            splits.remove(&victim);
        }
        if let Err(e) = self.prefs.set_splits(splits) {
            eprintln!("nautaz desktop: warning: cannot save preferences: {e}");
        }
    }

    /// `ui.view` `inspector` params: `open`, `collapsed`, `tab`, `level`, `consoleText`,
    /// `failedOnly`, `networkText`, `activityText`, `height`, `clearView`, `restoreView`.
    fn ui_inspector_params(&mut self, params: &serde_json::Value) -> Result<(), String> {
        let get_bool = |name: &str| -> Result<Option<bool>, String> {
            match params.get(name) {
                None => Ok(None),
                Some(v) => v
                    .as_bool()
                    .map(Some)
                    .ok_or(format!("{name} must be a boolean")),
            }
        };
        let get_str = |name: &str| -> Result<Option<String>, String> {
            match params.get(name) {
                None => Ok(None),
                Some(v) => v
                    .as_str()
                    .map(|s| Some(s.to_owned()))
                    .ok_or(format!("{name} must be a string")),
            }
        };
        let tab = match get_str("tab")? {
            None => None,
            Some(t) => {
                Some(inspector_model::InspectorTab::parse(&t).ok_or(format!("invalid tab {t:?}"))?)
            }
        };
        let level = match get_str("level")? {
            None => None,
            Some(l) => Some(
                inspector_model::LevelFilter::parse(&l).ok_or(format!("invalid level {l:?}"))?,
            ),
        };
        // Spec 042-B: provenance filter of Actividad (`null` = all).
        match params.get("activityFrom") {
            None => {}
            Some(serde_json::Value::Null) => self.view.inspector.activity_from = None,
            Some(v) => {
                let label = v.as_str().ok_or("activityFrom must be a string or null")?;
                self.view.inspector.activity_from = Some(label.to_owned());
            }
        }
        let open = get_bool("open")?;
        if open.is_some() || tab.is_some() {
            self.set_inspector(open.unwrap_or(true), tab);
        }
        if let Some(collapsed) = get_bool("collapsed")? {
            self.view.inspector.collapsed = collapsed;
        }
        if let Some(level) = level {
            self.view.inspector.level = level;
        }
        if let Some(failed) = get_bool("failedOnly")? {
            self.view.inspector.failed_only = failed;
        }
        if let Some(text) = get_str("consoleText")? {
            self.view.inspector.console_text = text;
        }
        if let Some(text) = get_str("networkText")? {
            self.view.inspector.network_text = text;
        }
        if let Some(text) = get_str("activityText")? {
            self.view.inspector.activity_text = text;
        }
        // Spec 014: same as the «Actualizar» button of the SEO/Rendimiento tabs.
        if get_bool("refresh")? == Some(true) {
            self.insights.seo_refresh = true;
            self.insights.perf_refresh = true;
        }
        if let Some(height) = params.get("height").and_then(|h| h.as_f64()) {
            self.view.inspector.height = height as f32;
        }
        if get_bool("clearView")? == Some(true)
            && let Some(space) = self.inspector.space.clone()
        {
            let total = self.inspector.console_dropped + self.inspector.console.len() as u64;
            self.view.inspector.cleared.insert(space, total);
        }
        if get_bool("restoreView")? == Some(true)
            && let Some(space) = &self.inspector.space
        {
            self.view.inspector.cleared.remove(space);
        }
        if level.is_some() || params.get("failedOnly").is_some() || params.get("height").is_some() {
            self.save_inspector_prefs_pub();
        }
        Ok(())
    }

    /// Spec 012: favicon texture of a space, uploaded only when its favicon changed.
    fn sync_favicon(
        &mut self,
        ctx: &egui::Context,
        surface: &dyn PageSurface,
    ) -> Option<(egui::TextureId, Option<f32>)> {
        let generation = surface.favicon().generation();
        let entry = self
            .favicons
            .entry(surface.state().id.clone())
            .or_insert((u64::MAX, None));
        if entry.0 != generation {
            entry.1 = surface.favicon().image().map(|image| {
                let texture = ctx.load_texture(
                    format!("favicon-{}", surface.state().id),
                    egui::ColorImage::from_rgba_unmultiplied(
                        [image.width as usize, image.height as usize],
                        &image.rgba,
                    ),
                    TextureOptions::LINEAR,
                );
                (texture, favicon_ui::icon_luminance(&image.rgba))
            });
            entry.0 = generation;
        }
        entry.1.as_ref().map(|(t, l)| (t.id(), *l))
    }

    /// Merges `capabilities.window` facts now, or once the running task frees the engine.
    fn merge_window_fact(&mut self, fields: serde_json::Value) {
        match self.engine.try_borrow_mut() {
            Ok(mut engine) => engine.merge_fact("window", fields),
            Err(_) => self.pending_facts.push(fields),
        }
    }
}

impl eframe::App for Viewer {
    /// Spec 014 test hook: queued `ui.view` input enters here, before egui's frame.
    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        if !self.view.inject.is_empty() {
            raw_input.events.append(&mut self.view.inject);
        }
    }

    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.perf.frame_begin();
        self.clock.mark_frame();
        if self.perf.enabled()
            && let Some(state) = frame.wgpu_render_state()
        {
            let info = state.adapter.get_info();
            self.perf.adapter(&format!(
                "{} ({:?}, {:?}, driver {} {}); upload {}",
                info.name,
                info.backend,
                info.device_type,
                info.driver,
                info.driver_info,
                self.textures.path().as_str()
            ));
        }
        let pump = Instant::now();
        if self.runner.busy() {
            // Spec 016: a task holds the engine; keep Chromium (and the pages) moving.
            if let Some(pump) = self.pump {
                (pump.once)();
            }
        } else {
            self.engine.borrow_mut().tick();
        }
        self.perf.pump(pump.elapsed());
        self.accept_inputs();
        self.run_jobs(ctx);
        // Spec 053: parked handoff waits end when the person returns control.
        if !self.runner.busy() {
            self.poll_parked(ctx);
        }
        // SIGTERM/SIGINT/SIGHUP: close spaces and the window in order, like `serve`.
        if nautaz_runtime::signals::termination_requested() {
            self.closing = true;
        }
        let free = !self.runner.running();
        // Once CEF has drained, our own Close comes back as close_requested: let it through.
        let drained = self.closing && free && self.engine.borrow().closing_done();
        if ctx.input(|i| i.viewport().close_requested()) && !drained {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.closing = true;
        }
        if self.closing {
            self.close_when_free();
            if !self.runner.running() {
                if self.close_deadline.is_none() {
                    self.engine.borrow_mut().close_all();
                    self.close_deadline = Some(Instant::now() + Duration::from_secs(5));
                }
                if self.engine.borrow().closing_done() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                } else if Instant::now() > self.close_deadline.unwrap() {
                    eprintln!("CEF close timeout");
                    std::process::exit(1)
                }
            }
        }
        if let Ok(mut engine) = self.engine.try_borrow_mut() {
            for fields in self.pending_facts.drain(..) {
                engine.merge_fact("window", fields);
            }
        }
        self.flush_free();

        let palette = active_palette(ctx);
        let locale = self.prefs.locale();
        // Spec 042-A: answers of the assistant's workers (never waited for).
        self.connect_tick(ctx, locale);
        let surfaces = self.engine_view.surfaces.clone();
        let now_ms = nautaz_protocol::unix_time_ms();
        let app_memory = self
            .engine_view
            .app_memory
            .as_ref()
            .map(|memory| memory.view(now_ms))
            .unwrap_or_else(|| nautaz_protocol::AppMemory::unsupported().view(now_ms));
        let mut spaces: Vec<SpaceView> = surfaces
            .iter()
            .map(|shared| {
                let surface = shared.lock().unwrap();
                let mut view = space_view(&*surface, now_ms, locale);
                view.favicon = self.sync_favicon(ctx, &*surface);
                // Spec 015: host state only (no probe), read on frames drawn anyway.
                view.canopy = self.engine_view.canopy_active(&view.id);
                // Spec 042-B: who changed the space last, and the manual control.
                view.actor = self.actor_chip(&view.id, locale);
                view.manual = self.supervision.control.as_deref() == Some(view.id.as_str());
                // Spec 053 (N01): a named space reads «name · title» in its header and the
                // side list.
                if let Some(name) = self.engine_view.names.get(&view.id) {
                    view.title = format!("{name} · {}", view.title);
                    view.name = Some(name.clone());
                }
                view
            })
            .collect();
        let several = spaces
            .windows(2)
            .any(|pair| pair[0].engine != pair[1].engine);
        for space in &mut spaces {
            space.name_engine = several;
        }
        // Spec 043-A: the members of a review group sit together in the mosaic.
        self.refresh_groups();
        let (spaces, surfaces) = {
            let order = group_model::mosaic_order(
                &spaces.iter().map(|s| s.id.clone()).collect::<Vec<_>>(),
                &self.groups.current,
            );
            let mut pairs: Vec<(SpaceView, SharedSurface)> =
                spaces.into_iter().zip(surfaces).collect();
            pairs.sort_by_key(|(space, _)| order.iter().position(|id| *id == space.id));
            pairs.into_iter().unzip::<_, _, Vec<_>, Vec<_>>()
        };
        let ids: Vec<String> = spaces.iter().map(|s| s.id.clone()).collect();
        // Spec 054: who an agent controls now and the fades (no work while disabled).
        self.glow_begin(&ids);
        // Spec 053: notifications of new handoffs and the timers of the strips.
        self.handoff_tick(ctx, locale, &ids);
        self.textures.retain(&ids);
        self.favicons.retain(|id, _| ids.contains(id));
        let id_set: std::collections::HashSet<&str> = ids.iter().map(String::as_str).collect();
        self.view
            .inspector
            .cleared
            .retain(|id, _| id_set.contains(id.as_str()));
        self.view
            .scales
            .retain(|id, _| id_set.contains(id.as_str()));
        self.view.placed.clear();
        self.view.handoff_rects.clear();
        self.view.menu_open = None;
        // A selection survives only while its space exists (spec §14).
        if self
            .view
            .selected
            .as_ref()
            .is_some_and(|id| !ids.contains(id))
        {
            self.view.selected = None;
        }
        let maximized = self
            .layout
            .lock()
            .unwrap()
            .maximized()
            .map(str::to_owned)
            .filter(|id| ids.contains(id));
        if maximized != self.view.last_maximized {
            if let Some(id) = &maximized {
                self.view.selected = Some(id.clone());
            }
            self.view.last_maximized = maximized.clone();
        }
        // Spec 015: while a modal (Settings or About) is open, Esc and the shortcuts
        // belong to it (the settings modal handles its own Esc, focus back to the gear).
        let modal = self.view.about_open
            || self.view.prefs_open
            || self.brands.armed()
            || self.connect.is_open();
        // Spec 042-B: the manual control loses its space when it closes; its keys go first
        // (Esc leaves the mode before it restores the grid).
        if self
            .supervision
            .control
            .as_ref()
            .is_some_and(|id| !ids.contains(id))
        {
            self.supervision.control = None;
        }
        self.manual_control_keys(ctx, modal);
        // Spec 057: Esc leaves a page before it restores the grid behind it.
        let paged = self.library.page != library_ui::Page::Spaces;
        if paged
            && !modal
            && !egui::Popup::is_any_open(ctx)
            && !ctx.wants_keyboard_input()
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            self.page_back();
        }
        // Esc restores the grid. The window never forwards keyboard input to pages, so
        // the key cannot reach a page; it is ignored while an egui text field has focus.
        if maximized.is_some()
            && !modal
            && !ctx.wants_keyboard_input()
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            self.pending_layout = Some(layout_ui::layout_command("restore", None));
        }
        let visible: Vec<usize> = spaces
            .iter()
            .enumerate()
            .filter(|(_, s)| {
                observe::matches_filter(
                    &self.view.filter,
                    &[&s.title, &s.url, &s.id, s.agent.as_deref().unwrap_or("")],
                )
            })
            .map(|(i, _)| i)
            .collect();
        if !modal && !paged {
            self.shortcuts(ctx, &spaces, &visible, maximized.as_deref());
        }
        // The inspector follows the selection; a single space is inspected directly.
        let inspected: Option<String> = self
            .view
            .selected
            .clone()
            .or_else(|| (spaces.len() == 1).then(|| spaces[0].id.clone()));
        self.refresh_inspector(inspected.as_deref(), &surfaces, locale);
        self.refresh_insights(inspected.as_deref(), &surfaces);
        let control = if self.socket.is_some() {
            Control::Socket
        } else if self.stdin_open {
            Control::Stdin
        } else {
            Control::None
        };
        let crumb = match maximized
            .as_deref()
            .and_then(|id| spaces.iter().find(|s| s.id == id))
        {
            _ if self.shown_page() != library_ui::Page::Spaces => self.page_name(locale).to_owned(),
            Some(space) => format!("{} · {}", tr(locale, Key::BreadcrumbFocus), space.title),
            None => tr(locale, Key::BreadcrumbOverview).to_owned(),
        };
        let memory_label = memory_ui::app_label(locale, &app_memory);
        let memory_tooltip = memory_ui::app_tooltip(locale, &app_memory);
        let memory_age = app_memory.available.then_some(app_memory.age_ms).flatten();

        self.header(ctx, locale, &crumb, control);
        self.status_bar(ctx, locale, &palette, &spaces, control, memory_age);
        let mut actions = vec![self.sidebar(
            ctx,
            locale,
            &palette,
            &spaces,
            &visible,
            maximized.as_deref(),
            (&memory_label, &memory_tooltip),
        )];
        let collapsed = self.prefs.settings().workspace.sidebar_collapsed;
        egui::CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(fill(palette.background))
                    .inner_margin(Margin::same(density::PANEL_GAP as i8)),
            )
            .show(ctx, |ui| {
                if !collapsed {
                    let full = ui.max_rect().expand(density::PANEL_GAP);
                    let handle = egui::Rect::from_min_max(
                        full.left_top(),
                        egui::pos2(full.left() + density::PANEL_GAP - 1.0, full.bottom()),
                    );
                    self.sidebar_splitter(ui, handle, locale, &palette);
                }
                // Spec 057: a page takes the place of the toolbar, the spaces and the inspector.
                if self.library.page != library_ui::Page::Spaces {
                    self.view.workspace_rect = None;
                    self.library_page(ui, locale, &palette);
                    return;
                }
                let mixed_possible = workspace::mixed_partition(
                    &visible
                        .iter()
                        .map(|i| spaces[*i].viewport)
                        .collect::<Vec<_>>(),
                )
                .is_some();
                actions.push(self.toolbar(
                    ui,
                    locale,
                    &palette,
                    &spaces,
                    visible.len(),
                    maximized.as_deref(),
                    mixed_possible,
                ));
                ui.add_space(4.0);
                // Spec 043-A: one bar per review group (sync toggles, mode, ungroup).
                self.group_bar(ui, locale, &palette);
                // Spec 012 §10: the inspector docks below the workspace.
                let full = ui.available_rect_before_wrap();
                let gap = density::PANEL_GAP;
                let inspector_rect = self.view.inspector.open.then(|| {
                    let height = if self.view.inspector.collapsed {
                        34.0
                    } else {
                        inspector_model::inspector_height(self.view.inspector.height, full.height())
                    };
                    egui::Rect::from_min_max(
                        egui::pos2(full.left(), full.bottom() - height),
                        full.max,
                    )
                });
                let workspace_rect = match inspector_rect {
                    Some(r) => {
                        egui::Rect::from_min_max(full.min, egui::pos2(full.right(), r.top() - gap))
                    }
                    None => full,
                };
                self.view.workspace_rect = Some(workspace_rect);
                let mut workspace_ui = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(workspace_rect)
                        .id_salt("workspace"),
                );
                actions.push(self.workspace(
                    ctx,
                    &mut workspace_ui,
                    locale,
                    &palette,
                    &spaces,
                    &surfaces,
                    &visible,
                    maximized.as_deref(),
                ));
                if let Some(rect) = inspector_rect {
                    if !self.view.inspector.collapsed {
                        let handle = egui::Rect::from_min_max(
                            egui::pos2(rect.left(), rect.top() - gap),
                            egui::pos2(rect.right(), rect.top()),
                        );
                        self.inspector_splitter(ui, handle, full.height(), locale, &palette);
                    }
                    let space = inspected
                        .as_deref()
                        .and_then(|id| spaces.iter().find(|s| s.id == id));
                    self.inspector_panel(ui, rect, space, locale, &palette);
                }
                ui.allocate_rect(full, egui::Sense::hover());
            });
        for action in actions {
            if let Some(id) = action.select {
                self.view.selected = Some(id);
                self.open_page(library_ui::Page::Spaces);
            }
            if let Some(id) = action.console {
                self.view.selected = Some(id);
                self.set_inspector(true, Some(inspector_model::InspectorTab::Console));
            }
            if let Some(open) = action.inspector {
                self.set_inspector(open, None);
            }
            if let Some(canopy) = action.canopy {
                self.pending_canopy = Some(canopy);
            }
            match action.session {
                Some(session_ui::SessionAction::Run(query)) => self.submit_session(*query, None),
                Some(session_ui::SessionAction::OpenQaProfiles) => {
                    self.view.prefs_section = settings_nav::Section::Profiles;
                    self.view.prefs_request = Some(true);
                }
                None => {}
            }
            if let Some((space, menu)) = action.supervision {
                self.space_menu_action(space, menu);
            }
            if let Some(id) = action.focus {
                self.view.selected = Some(id.clone());
                self.pending_layout = Some(layout_ui::layout_command("maximize", Some(id)));
            } else if action.restore {
                self.pending_layout = Some(layout_ui::layout_command("restore", None));
            }
        }
        self.poll_credentials(ctx);
        self.poll_engines(ctx);
        self.poll_updates(ctx);
        self.poll_library(ctx, locale);
        self.update_card(ctx, locale, modal);
        self.settings_modal(ctx, locale);
        self.connect_modal(ctx, locale);
        self.report_brands_overlays(ctx, locale);
        self.about_modal(ctx, locale);
        self.run_pending_layout();
        self.run_pending_canopy(locale);
        self.save_touched_splits(ctx);
        self.apply_frame_rates();
        self.perf.glow(self.glow.cpu, self.glow.panel_count_drawn());
        let size = ctx.content_rect().size();
        self.perf.frame_end(ctx, (size.x, size.y));
        // Without an engine nothing paints by itself: this only polls signals.
        repaint_after(
            ctx,
            if self.pump.is_some() || self.runner.running() || self.closing {
                MAX_PUMP_INTERVAL
            } else {
                IDLE_INTERVAL
            },
        );
        if let Some(wait) = self.clock.pending_wait() {
            repaint_after(ctx, wait);
        }
    }
}

fn active_palette(ctx: &egui::Context) -> theme::Theme {
    if ctx.theme() == egui::Theme::Dark {
        theme::DARK
    } else {
        theme::LIGHT
    }
}

fn fill(color: Rgb) -> Color32 {
    Color32::from_rgb(color.r, color.g, color.b)
}

fn family(name: &'static str) -> FontFamily {
    FontFamily::Name(name.into())
}

impl Viewer {
    /// Test report: engine, whether the panel is live and its words.
    fn panel_engines(&self, locale: Locale) -> serde_json::Map<String, serde_json::Value> {
        let drawn = |id: &str| self.view.placed.iter().any(|(space, _)| space == id);
        self.engine_view
            .surfaces
            .iter()
            .filter_map(|shared| {
                let surface = shared.lock().unwrap();
                let view = space_view(&*surface, 0, locale);
                drawn(&view.id).then(|| {
                    let note = observe::still_text(locale, view.engine, view.live, view.has_frame);
                    let report =
                        serde_json::json!({"engine": view.engine, "live": view.live, "note": note});
                    (view.id, report)
                })
            })
            .collect()
    }
}

/// Copies what the frame shows of one space out of the engine (spec 012: real data only).
fn space_view(surface: &dyn PageSurface, now_ms: u64, locale: Locale) -> SpaceView {
    let state = surface.state();
    let memory = state.memory.view(now_ms);
    let viewport = (state.viewport.width, state.viewport.height);
    SpaceView {
        engine: surface
            .engine()
            .map_or("Chromium", |engine| observe::engine_name(engine.name)),
        live: surface.live(),
        name_engine: false,
        id: state.id.clone(),
        title: observe::display_title(&state.title, &state.url, &state.id, locale),
        url: state.url.clone(),
        host: observe::host(&state.url).map(str::to_owned),
        phase: state.phase.clone(),
        state: observe::page_state_key(&state.phase, state.url.is_empty()),
        error: state.error.clone(),
        viewport,
        memory_label: memory_ui::space_label(locale, &memory),
        memory_tooltip: memory_ui::space_tooltip(locale, &memory),
        recording: surface.recording(),
        agent: state.lease_status(now_ms).0.map(str::to_owned),
        kind: observe::viewport_kind(
            viewport,
            state.emulation.user_agent.is_some(),
            state.emulation.touch == Some(true),
        ),
        has_frame: surface.frame().generation > 0,
        // Spec 016: the drawn agent cursor follows the agent's last pointer input.
        cursor: state.pointer.or(state.cursor),
        favicon: None,
        security: nautaz_protocol::url_security(&state.url, surface.security()),
        canopy: Vec::new(),
        cookie_sessions: state.cookie_sessions.sessions().to_vec(),
        routes: state.routes.status(state.policies.routes),
        profile: state.profile.clone(),
        actor: None,
        manual: false,
        credential_session: state.credential_session.clone(),
        name: None,
        credentials_allowed: state.policies.credentials
            == nautaz_protocol::CredentialsPolicy::Allow,
    }
}

/// One line-icon family for every state: circle + a distinct interior mark.
/// The label always carries the state too, so color is never the only signal.
fn paint_status_icon(painter: &egui::Painter, rect: egui::Rect, phase: &Phase, color: Color32) {
    let center = rect.center();
    let radius = 4.5;
    let stroke = Stroke::new(1.5_f32, color);
    match phase {
        Phase::Created => {
            painter.circle_stroke(center, radius, stroke);
        }
        Phase::Loading => {
            painter.circle_stroke(center, radius, stroke);
            painter.circle_filled(center, 1.5, color);
        }
        Phase::Loaded => {
            painter.circle_filled(center, radius, color);
        }
        Phase::Failed | Phase::Crashed => {
            painter.circle_stroke(center, radius, stroke);
            painter.line_segment(
                [
                    center + egui::vec2(-2.5, -2.5),
                    center + egui::vec2(2.5, 2.5),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    center + egui::vec2(-2.5, 2.5),
                    center + egui::vec2(2.5, -2.5),
                ],
                stroke,
            );
        }
        Phase::Closing => {
            painter.circle_stroke(center, radius, stroke);
            painter.line_segment(
                [
                    center + egui::vec2(-2.0, -2.5),
                    center + egui::vec2(1.5, 0.0),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    center + egui::vec2(-2.0, 2.5),
                    center + egui::vec2(1.5, 0.0),
                ],
                stroke,
            );
        }
        Phase::Closed => {
            painter.circle_stroke(center, radius, stroke);
            painter.line_segment(
                [
                    center + egui::vec2(-3.0, 0.0),
                    center + egui::vec2(3.0, 0.0),
                ],
                stroke,
            );
        }
    }
}

fn paint_agent_cursor(
    ui: &egui::Ui,
    rect: egui::Rect,
    (x, y): (i32, i32),
    viewport_width: u32,
    viewport_height: u32,
    palette: &theme::Theme,
    label: &str,
) {
    let painter = ui.painter().with_clip_rect(rect);
    let point = rect.min
        + egui::vec2(
            x as f32 / viewport_width as f32 * rect.width(),
            y as f32 / viewport_height as f32 * rect.height(),
        );
    painter.add(egui::Shape::convex_polygon(
        vec![
            point,
            point + egui::vec2(0.0, 18.0),
            point + egui::vec2(5.0, 12.0),
            point + egui::vec2(13.0, 11.0),
        ],
        fill(palette.action),
        Stroke::new(1.0_f32, fill(palette.on_action)),
    ));
    let galley = painter.layout_no_wrap(
        label.to_owned(),
        FontId::new(10.0, family(FAMILY_SEMIBOLD)),
        fill(theme::SAL),
    );
    let label_rect = egui::Rect::from_min_size(
        point + egui::vec2(14.0, 12.0),
        egui::vec2((galley.size().x + 12.0).max(40.0), 18.0),
    );
    painter.rect_filled(label_rect, egui::CornerRadius::same(4), fill(theme::ABISAL));
    painter.galley(
        label_rect.center() - galley.size() / 2.0,
        galley,
        fill(theme::SAL),
    );
}

fn install_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    // Keep the default proportional fallbacks for glyphs Manrope does not cover
    // (state icons, emoji, punctuation). Named families need them explicitly.
    let fallbacks = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    fonts.font_data.insert(
        FAMILY_REGULAR.to_owned(),
        Arc::new(FontData::from_static(MANROPE_REGULAR)),
    );
    fonts.font_data.insert(
        FAMILY_SEMIBOLD.to_owned(),
        Arc::new(FontData::from_static(MANROPE_SEMIBOLD)),
    );
    fonts.font_data.insert(
        FAMILY_BOLD.to_owned(),
        Arc::new(FontData::from_static(MANROPE_BOLD)),
    );
    fonts
        .families
        .entry(FontFamily::Proportional)
        .or_default()
        .insert(0, FAMILY_REGULAR.to_owned());
    for name in [FAMILY_REGULAR, FAMILY_SEMIBOLD, FAMILY_BOLD] {
        let mut chain = vec![name.to_owned()];
        chain.extend(fallbacks.iter().cloned());
        fonts.families.insert(FontFamily::Name(name.into()), chain);
    }
    ctx.set_fonts(fonts);
}

/// Spec 012 §14: whether to turn UI animations off (env, then GNOME's setting).
fn reduced_motion() -> bool {
    let env = std::env::var("NAUTAZ_REDUCED_MOTION").ok();
    let gnome = if env.is_some() {
        None
    } else {
        std::process::Command::new("gsettings")
            .args(["get", "org.gnome.desktop.interface", "enable-animations"])
            .output()
            .ok()
            .and_then(|o| String::from_utf8(o.stdout).ok())
    };
    observe::reduced_motion(env.as_deref(), gnome.as_deref())
}

fn configure_context(ctx: &egui::Context) {
    install_fonts(ctx);
    let reduced = reduced_motion();
    for (kind, palette) in [
        (egui::Theme::Light, theme::LIGHT),
        (egui::Theme::Dark, theme::DARK),
    ] {
        let mut style = (*ctx.style_of(kind)).clone();
        style.animation_time = if reduced { 0.0 } else { 0.15 };
        if reduced {
            style.scroll_animation = egui::style::ScrollAnimation::none();
        }
        style.spacing.item_spacing = egui::vec2(8.0, 8.0);
        style.spacing.button_padding = egui::vec2(12.0, 6.0);
        style.spacing.interact_size = egui::vec2(32.0, 32.0);
        style.text_styles = [
            (
                egui::TextStyle::Heading,
                FontId::new(28.0, family(FAMILY_BOLD)),
            ),
            (
                egui::TextStyle::Body,
                FontId::new(14.0, family(FAMILY_REGULAR)),
            ),
            (
                egui::TextStyle::Button,
                FontId::new(14.0, family(FAMILY_SEMIBOLD)),
            ),
            (
                egui::TextStyle::Small,
                FontId::new(12.0, family(FAMILY_REGULAR)),
            ),
            (
                egui::TextStyle::Monospace,
                FontId::new(12.0, FontFamily::Monospace),
            ),
        ]
        .into();
        style.visuals = visuals(palette, kind == egui::Theme::Dark);
        ctx.set_style_of(kind, style);
    }
}

fn visuals(palette: theme::Theme, dark: bool) -> egui::Visuals {
    let mut visuals = if dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    let background = fill(palette.background);
    let surface = fill(palette.surface);
    let surface_muted = fill(palette.surface_muted);
    let text = fill(palette.text);
    let text_muted = fill(palette.text_muted);
    let action = fill(palette.action);
    let border = fill(palette.border);
    let focus = fill(palette.focus);
    let danger = fill(palette.danger);

    visuals.panel_fill = background;
    visuals.window_fill = surface;
    visuals.extreme_bg_color = surface_muted;
    visuals.faint_bg_color = surface_muted;
    visuals.text_edit_bg_color = Some(surface_muted);
    visuals.code_bg_color = surface_muted;
    visuals.override_text_color = Some(text);
    visuals.window_stroke = Stroke::new(1.0_f32, border);
    visuals.window_corner_radius = egui::CornerRadius::same(theme::RADIUS_PANEL);
    visuals.menu_corner_radius = egui::CornerRadius::same(theme::RADIUS_PANEL);
    visuals.hyperlink_color = action;
    visuals.warn_fg_color = fill(theme::AVISO);
    visuals.error_fg_color = danger;
    visuals.selection.bg_fill =
        Color32::from_rgba_unmultiplied(palette.action.r, palette.action.g, palette.action.b, 64);
    visuals.selection.stroke = Stroke::new(2.0_f32, focus);
    visuals.text_cursor.stroke = Stroke::new(2.0_f32, focus);

    let widgets = &mut visuals.widgets;
    widgets.noninteractive.bg_fill = surface;
    widgets.noninteractive.weak_bg_fill = surface;
    widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, border);
    widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, text_muted);
    widgets.noninteractive.corner_radius = egui::CornerRadius::same(theme::RADIUS_CONTROL);

    widgets.inactive.bg_fill = surface_muted;
    widgets.inactive.weak_bg_fill = surface_muted;
    widgets.inactive.bg_stroke = Stroke::new(1.0_f32, border);
    widgets.inactive.fg_stroke = Stroke::new(1.0_f32, text);
    widgets.inactive.corner_radius = egui::CornerRadius::same(theme::RADIUS_CONTROL);

    widgets.hovered.bg_fill = surface_muted;
    widgets.hovered.weak_bg_fill = surface_muted;
    widgets.hovered.bg_stroke = Stroke::new(1.0_f32, focus);
    widgets.hovered.fg_stroke = Stroke::new(1.0_f32, text);
    widgets.hovered.corner_radius = egui::CornerRadius::same(theme::RADIUS_CONTROL);

    widgets.active.bg_fill = surface_muted;
    widgets.active.weak_bg_fill = surface_muted;
    widgets.active.bg_stroke = Stroke::new(2.0_f32, focus);
    widgets.active.fg_stroke = Stroke::new(1.0_f32, text);
    widgets.active.corner_radius = egui::CornerRadius::same(theme::RADIUS_CONTROL);

    widgets.open.bg_fill = surface_muted;
    widgets.open.weak_bg_fill = surface_muted;
    widgets.open.bg_stroke = Stroke::new(1.0_f32, focus);
    widgets.open.fg_stroke = Stroke::new(1.0_f32, text);
    widgets.open.corner_radius = egui::CornerRadius::same(theme::RADIUS_CONTROL);

    visuals
}

fn decode_png(bytes: &'static [u8]) -> egui::ColorImage {
    let decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    let mut reader = decoder.read_info().expect("embedded Nautaz PNG is valid");
    let mut buffer = vec![0; reader.output_buffer_size().expect("PNG buffer size")];
    let info = reader.next_frame(&mut buffer).expect("PNG frame decodes");
    assert_eq!(info.color_type, png::ColorType::Rgba);
    egui::ColorImage::from_rgba_unmultiplied(
        [info.width as usize, info.height as usize],
        &buffer[..info.buffer_size()],
    )
}

fn app_icon() -> egui::IconData {
    let image = decode_png(ICON_256);
    egui::IconData {
        rgba: image.as_raw().to_vec(),
        width: image.size[0] as u32,
        height: image.size[1] as u32,
    }
}

fn load_texture(ctx: &egui::Context, name: &str, bytes: &'static [u8]) -> TextureHandle {
    ctx.load_texture(name, decode_png(bytes), TextureOptions::LINEAR)
}

/// Frame theme for egui. `System` follows the OS preference reported by winit.
fn theme_preference(theme: ThemePref) -> egui::ThemePreference {
    match theme {
        ThemePref::System => egui::ThemePreference::System,
        ThemePref::Light => egui::ThemePreference::Light,
        ThemePref::Dark => egui::ThemePreference::Dark,
    }
}

/// Spec 010: draw the window on the low-power (integrated) GPU unless `WGPU_POWER_PREF`
/// says otherwise. On hybrid laptops the X screen is usually scanned out by the iGPU and
/// Chromium composites there too; egui's default (high performance) woke the discrete GPU
/// and added a cross-GPU (PRIME) copy to every present. A machine with a single GPU gets
/// that GPU either way.
fn wgpu_options() -> eframe::egui_wgpu::WgpuConfiguration {
    use eframe::egui_wgpu::{WgpuConfiguration, WgpuSetup, WgpuSetupCreateNew, wgpu};
    let power_preference =
        wgpu::PowerPreference::from_env().unwrap_or(wgpu::PowerPreference::LowPower);
    WgpuConfiguration {
        wgpu_setup: WgpuSetup::CreateNew(WgpuSetupCreateNew {
            power_preference,
            ..Default::default()
        }),
        ..Default::default()
    }
}

/// Relays a command channel and wakes the UI for each item, so a command never waits for
/// the next timed frame. The relay ends when the source closes (stdin EOF keeps meaning
/// "stop reading").
fn forward_waking<T: Send + 'static>(
    source: mpsc::Receiver<T>,
    ctx: egui::Context,
) -> mpsc::Receiver<T> {
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("nautaz-ui-wake".into())
        .spawn(move || {
            for item in source {
                if tx.send(item).is_err() {
                    break;
                }
                ctx.request_repaint();
            }
        })
        .expect("spawn the desktop command relay");
    rx
}

/// Spec 013: detects the monitors and resolves `--monitor` > `NAUTAZ_MONITOR` > saved >
/// cursor. `main` already rejected bad flag/env values; here they only warn.
fn resolve_launch(saved: &MonitorPref) -> (Launch, f64) {
    let warn = |m: &str| eprintln!("nautaz desktop: warning: {m}");
    let args: Vec<String> = std::env::args().skip(1).collect();
    let flag = monitor::parse_flag(&args).unwrap_or_else(|e| {
        warn(&e);
        None
    });
    let env = std::env::var(monitor::ENV).ok();
    let (requested, source) =
        monitor::resolve_request(flag, env.as_deref(), saved).unwrap_or_else(|e| {
            warn(&e);
            (MonitorPref::Cursor, monitor::Source::Default)
        });
    let backend = Backend::detect(|name| std::env::var(name).ok());
    let (detected, scale) = detect_monitors(backend);
    let launch = Launch::new(backend, detected, requested, source, saved.clone(), scale);
    if let Some(reason) = &launch.choice.fallback {
        warn(reason);
    }
    (launch, scale)
}

#[cfg(all(unix, not(target_os = "macos")))]
fn detect_monitors(backend: Backend) -> (Result<Vec<monitor::MonitorInfo>, String>, f64) {
    if backend != Backend::X11 {
        return (Ok(Vec::new()), 1.0);
    }
    match monitor_x11::detect() {
        Ok((monitors, scale)) => (Ok(monitors), scale),
        Err(error) => (Err(error), 1.0),
    }
}

#[cfg(not(all(unix, not(target_os = "macos"))))]
fn detect_monitors(_: Backend) -> (Result<Vec<monitor::MonitorInfo>, String>, f64) {
    (Ok(Vec::new()), 1.0)
}

/// Spec 013: tell the window manager not to activate the (still hidden) window.
#[cfg(all(unix, not(target_os = "macos")))]
fn suppress_activation(cc: &eframe::CreationContext<'_>) {
    let Some(window) = x11_window(cc) else {
        return;
    };
    if let Err(error) = monitor_x11::suppress_activation(window) {
        eprintln!("nautaz desktop: warning: cannot set _NET_WM_USER_TIME: {error}");
    }
}

#[cfg(not(all(unix, not(target_os = "macos"))))]
fn suppress_activation(_: &eframe::CreationContext<'_>) {}

/// X11 id of the window (`None` on Wayland): the parent of the system file chooser.
#[cfg(all(unix, not(target_os = "macos")))]
fn x11_window(cc: &eframe::CreationContext<'_>) -> Option<u32> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match cc.window_handle().map(|h| h.as_raw()) {
        Ok(RawWindowHandle::Xlib(handle)) => Some(handle.window as u32),
        Ok(RawWindowHandle::Xcb(handle)) => Some(handle.window.get()),
        _ => None,
    }
}

#[cfg(not(all(unix, not(target_os = "macos"))))]
fn x11_window(_: &eframe::CreationContext<'_>) -> Option<u32> {
    None
}

pub fn run(mut engine: WindowHost, inputs: WindowInputs) -> Result<(), String> {
    let WindowInputs {
        stdin: rx,
        socket,
        pump,
    } = inputs;
    // Spec 012 Details: profile mode/name are application-wide; read them once.
    let profile = engine.execute(Command::Capabilities).ok().and_then(|c| {
        Some((
            c.get("profileMode")?.as_str()?.to_owned(),
            c.get("profileName")?.as_str()?.to_owned(),
        ))
    });
    // Spec 016: preference saves never wait for the disk on the UI thread.
    let prefs = Prefs::load(|name| std::env::var(name).ok()).write_in_background();
    let (launch, scale) = resolve_launch(&prefs.settings().monitor);
    let (monitors_fact, monitor_fact) = launch.facts();
    engine.merge_fact(
        "window",
        serde_json::json!({ "monitors": monitors_fact, "monitor": monitor_fact }),
    );
    let points = |v: f64| (v / scale) as f32;
    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([
            monitor::DEFAULT_INNER.0 as f32,
            monitor::DEFAULT_INNER.1 as f32,
        ])
        .with_min_inner_size([monitor::MIN_INNER.0 as f32, monitor::MIN_INNER.1 as f32])
        .with_title("Nautaz Browser")
        .with_app_id("nautaz")
        .with_icon(app_icon());
    let placed = launch.placement.is_some();
    if let Some(rect) = launch.placement {
        tracing_info(&format!(
            "opening on monitor {} at {}x{}+{}+{}",
            launch
                .choice
                .monitor
                .as_ref()
                .map_or("?", |m| m.name.as_str()),
            rect.width,
            rect.height,
            rect.x,
            rect.y
        ));
        viewport = viewport
            .with_inner_size([points(rect.width as f64), points(rect.height as f64)])
            .with_position([points(rect.x as f64), points(rect.y as f64)])
            .with_active(false);
    }
    let options = eframe::NativeOptions {
        viewport,
        wgpu_options: wgpu_options(),
        ..Default::default()
    };
    let result = eframe::run_native(
        "Nautaz Browser",
        options,
        Box::new(move |cc| {
            // Spec 010: frames are requested when CEF schedules pump work and when a stdin
            // or socket command arrives, instead of repainting at the monitor rate.
            let waker = cc.egui_ctx.clone();
            let clock = Arc::new(FrameClock::new());
            let waker_clock = clock.clone();
            if let Some(pump) = pump {
                (pump.set_waker)(Box::new(move |delay| {
                    perf::pump_requested(delay);
                    repaint_after(&waker, waker_clock.request(delay));
                }));
            }
            let rx = forward_waking(rx, cc.egui_ctx.clone());
            let socket = socket.map(|socket| forward_waking(socket, cc.egui_ctx.clone()));
            let mut engine = engine;
            let layout = engine.inner_mut().attach_layout();
            configure_context(&cc.egui_ctx);
            // Spec 013: a configured monitor opens without taking the focus.
            if placed {
                suppress_activation(cc);
            }
            cc.egui_ctx.set_theme(theme_preference(prefs.theme()));
            let logo = load_texture(&cc.egui_ctx, "nautaz-logo", ICON_128);
            let logo_large = load_texture(&cc.egui_ctx, "nautaz-logo-large", ICON_256);
            let canopy_logo =
                load_texture(&cc.egui_ctx, "canopy-ruler-logo", about_ui::CANOPY_ICON_128);
            let prefs_width = prefs.settings().workspace.sidebar_width;
            let saved_inspector = prefs.settings().inspector;
            let fractions: HashMap<String, Vec<f32>> = prefs
                .settings()
                .splits
                .iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect();
            let cancel = engine.inner().cancel_registry();
            let browser = engine.browser_available();
            let engine_view = {
                let mut view = commands::EngineView::default();
                view.refresh(&engine);
                view
            };
            Ok(Box::new(Viewer {
                engine: std::rc::Rc::new(std::cell::RefCell::new(engine)),
                runner: commands::Runner::new(cancel),
                engine_view,
                pump,
                pending_facts: Vec::new(),
                drawn: HashMap::new(),
                frame_rates: HashMap::new(),
                window_fps: frame_rate::window_fps_from_env(),
                rx,
                socket,
                textures: textures::Textures::new(cc.wgpu_render_state.clone()),
                logo,
                logo_large,
                canopy_logo,
                closing: false,
                close_deadline: None,
                prefs,
                layout,
                pending_layout: None,
                pending_canopy: None,
                perf: perf::Perf::from_env(),
                clock,
                view: Presentation {
                    sidebar_width: prefs_width as f32,
                    fractions,
                    inspector: inspector::InspectorView {
                        open: saved_inspector.open,
                        height: saved_inspector.height as f32,
                        tab: saved_inspector.tab,
                        level: saved_inspector.console_level,
                        failed_only: saved_inspector.network_failed_only,
                        ..Default::default()
                    },
                    ..Default::default()
                },
                inspector: Default::default(),
                insights: Default::default(),
                clock_offset: inspector::local_utc_offset(),
                profile: profile.clone(),
                sessions: session_ui::SessionUi::default(),
                artifacts: artifacts_ui::ArtifactsUi::default(),
                groups: group_ui::GroupUi::default(),
                review: review_ui::ReviewUi::default(),
                supervision: supervision_ui::SupervisionUi::default(),
                handoff: handoff_ui::HandoffUi::default(),
                brands: report_brands_ui::BrandsUi::with_parent(x11_window(cc)),
                connect: connect_wizard_ui::ConnectUi::with_parent(x11_window(cc)),
                credentials: credentials_ui::CredentialsUi::default(),
                engines: engines_ui::EnginesUi::new(browser, x11_window(cc)),
                updates: updates_ui::UpdatesUi::default(),
                library: library_ui::LibraryUi::new(x11_window(cc)),
                glow: agent_glow::GlowUi::new(
                    match cc.wgpu_render_state.as_ref() {
                        Some(state) => match agent_glow::install(state) {
                            Ok(linear) => agent_glow::Gpu::Ready { linear },
                            Err(e) => {
                                eprintln!("nautaz desktop: warning: agent glow disabled: {e}");
                                agent_glow::Gpu::Unavailable(e)
                            }
                        },
                        None => agent_glow::Gpu::Unavailable("no wgpu renderer".into()),
                    },
                    reduced_motion(),
                ),
                stdin_open: true,
                favicons: HashMap::new(),
                launch,
                scale,
            }))
        }),
    );
    // Spec 057 (N08): a run of a project ends before this process does.
    library_port::finish_run();
    // The CEF host calls shutdown after this function returns.
    result.map_err(|error| match error {
        // The light packages only recommend the drivers (spec 055): a server does without.
        eframe::Error::Wgpu(error) => format!(
            "WINDOW_GRAPHICS_UNAVAILABLE: the window found no Vulkan or OpenGL driver ({error}). On \
             Debian and Ubuntu: sudo apt install libegl1 libgl1-mesa-dri mesa-vulkan-drivers. \
             `nautaz serve` works without them"
        ),
        error => error.to_string(),
    })
}

/// Launch notes go to stderr only when `NAUTAZ_LOG` asks for info or more.
fn tracing_info(message: &str) {
    let level = std::env::var("NAUTAZ_LOG")
        .unwrap_or_default()
        .to_ascii_lowercase();
    if ["info", "debug", "trace"].iter().any(|l| level.contains(l)) {
        eprintln!("nautaz desktop: {message}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spec010_cef_requests_are_capped_after_the_last_frame() {
        let clock = FrameClock::new();
        clock.mark_frame();
        assert_eq!(clock.pending_wait(), None);
        // "Now" right after a frame waits for the cap; a later delay is kept as is.
        let wait = clock.request(Duration::ZERO);
        assert!(wait > Duration::from_millis(10) && wait <= MIN_CEF_FRAME_INTERVAL);
        assert_eq!(
            clock.request(Duration::from_millis(100)),
            Duration::from_millis(100)
        );
        // The earliest request stays pending until the next frame pumps CEF.
        let pending = clock.pending_wait().expect("pending request");
        assert!(pending <= wait);
        clock.mark_frame();
        assert_eq!(clock.pending_wait(), None);
    }
}
