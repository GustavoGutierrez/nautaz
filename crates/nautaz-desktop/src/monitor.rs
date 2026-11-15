//! Spec 013: which monitor the desktop window opens on.
//!
//! Pure model (TDD): the selector syntax, the precedence `--monitor` >
//! `NAUTAZ_MONITOR` > saved preference > default (the monitor under the
//! cursor, chosen by the window manager), the choice among the detected
//! monitors with its fallback, and the window geometry on the chosen monitor.
//! Enumeration and X11 calls live in `monitor_x11`.
//!
//! Selectors are connector names (`HDMI-1-0`, exact, else ASCII
//! case-insensitive), `primary` and `cursor`. There are no numeric indices:
//! RandR lists monitors in an order that changes when one is plugged or
//! unplugged, so a saved index would silently pick another monitor.
use serde_json::{Value, json};

pub const FLAG: &str = "--monitor";
pub const ENV: &str = "NAUTAZ_MONITOR";
/// Inner size of the window when nothing limits it (unchanged since S1).
pub const DEFAULT_INNER: (u32, u32) = (1400, 900);
pub const MIN_INNER: (u32, u32) = (720, 480);
/// Largest fraction of each monitor side the window takes. 0.85² ≈ 0.72 of the
/// area stays under Mutter's auto-maximize threshold (80 % of the work area).
pub const MAX_FRACTION: f64 = 0.85;
const MAX_NAME: usize = 64;

/// Saved or requested monitor choice.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum MonitorPref {
    /// Where the cursor is: the window manager decides (pre-013 behavior).
    #[default]
    Cursor,
    Primary,
    Named(String),
}

impl MonitorPref {
    /// `cursor`, `primary` or a connector name (`[A-Za-z0-9._-]`, 1–64).
    pub fn parse(value: &str) -> Result<MonitorPref, String> {
        let value = value.trim();
        match value {
            "cursor" => return Ok(MonitorPref::Cursor),
            "primary" => return Ok(MonitorPref::Primary),
            _ => {}
        }
        let valid = !value.is_empty()
            && value.len() <= MAX_NAME
            && value
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'));
        if valid {
            Ok(MonitorPref::Named(value.to_owned()))
        } else {
            Err(format!(
                "invalid monitor {value:?}: expected a connector name (e.g. HDMI-1), primary or cursor"
            ))
        }
    }

    pub fn as_str(&self) -> &str {
        match self {
            MonitorPref::Cursor => "cursor",
            MonitorPref::Primary => "primary",
            MonitorPref::Named(name) => name,
        }
    }
}

/// Where the effective choice came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Flag,
    Env,
    Saved,
    Default,
}

impl Source {
    pub fn as_str(self) -> &'static str {
        match self {
            Source::Flag => "flag",
            Source::Env => "env",
            Source::Saved => "saved",
            Source::Default => "cursor",
        }
    }
}

/// `--monitor <sel>` / `--monitor=<sel>` from the native arguments.
pub fn parse_flag(args: &[String]) -> Result<Option<MonitorPref>, String> {
    let mut found = None;
    let mut index = 0;
    while index < args.len() {
        let arg = &args[index];
        let value = if arg == FLAG {
            index += 1;
            match args.get(index) {
                Some(v) if !v.is_empty() && !v.starts_with("--") => v.as_str(),
                _ => return Err(format!("{FLAG} requires a monitor name, primary or cursor")),
            }
        } else if let Some(v) = arg.strip_prefix("--monitor=") {
            v
        } else {
            index += 1;
            continue;
        };
        found = Some(MonitorPref::parse(value).map_err(|e| format!("{FLAG}: {e}"))?);
        index += 1;
    }
    Ok(found)
}

/// Precedence: flag > env (empty = unset) > saved choice > cursor default.
/// An invalid env value is an error, like an invalid flag.
pub fn resolve_request(
    flag: Option<MonitorPref>,
    env: Option<&str>,
    saved: &MonitorPref,
) -> Result<(MonitorPref, Source), String> {
    if let Some(pref) = flag {
        return Ok((pref, Source::Flag));
    }
    if let Some(value) = env.filter(|v| !v.trim().is_empty()) {
        let pref = MonitorPref::parse(value).map_err(|e| format!("{ENV}: {e}"))?;
        return Ok((pref, Source::Env));
    }
    match saved {
        MonitorPref::Cursor => Ok((MonitorPref::Cursor, Source::Default)),
        other => Ok((other.clone(), Source::Saved)),
    }
}

/// One monitor as RandR reports it, in physical pixels of the X screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonitorInfo {
    pub name: String,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub primary: bool,
}

impl MonitorInfo {
    pub fn to_json(&self) -> Value {
        json!({
            "name": self.name,
            "x": self.x,
            "y": self.y,
            "width": self.width,
            "height": self.height,
            "primary": self.primary,
        })
    }

    pub fn contains(&self, rect: &Rect) -> bool {
        rect.x >= self.x
            && rect.y >= self.y
            && rect.x + rect.width as i32 <= self.x + self.width as i32
            && rect.y + rect.height as i32 <= self.y + self.height as i32
    }
}

/// Display server the window will use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    X11,
    Wayland,
    /// Neither: Windows/macOS or no display; the option is not implemented there.
    Other,
}

impl Backend {
    /// winit picks Wayland when `WAYLAND_DISPLAY`/`WAYLAND_SOCKET` is set, else X11.
    pub fn detect(get: impl Fn(&str) -> Option<String>) -> Backend {
        let set = |name: &str| get(name).is_some_and(|v| !v.trim().is_empty());
        if !cfg!(all(unix, not(target_os = "macos"))) {
            Backend::Other
        } else if set("WAYLAND_DISPLAY") || set("WAYLAND_SOCKET") {
            Backend::Wayland
        } else if set("DISPLAY") {
            Backend::X11
        } else {
            Backend::Other
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Backend::X11 => "x11",
            Backend::Wayland => "wayland",
            Backend::Other => "other",
        }
    }
}

/// Result of matching the request against the detected monitors.
#[derive(Debug, Clone, PartialEq)]
pub struct Choice {
    /// `None` = leave the placement to the window manager (cursor monitor).
    pub monitor: Option<MonitorInfo>,
    /// Why a non-cursor request fell back to the cursor monitor (logged as a warning).
    pub fallback: Option<String>,
}

pub fn choose(pref: &MonitorPref, backend: Backend, monitors: &[MonitorInfo]) -> Choice {
    let fallback = |reason: String| Choice {
        monitor: None,
        fallback: Some(reason),
    };
    if *pref == MonitorPref::Cursor {
        return Choice {
            monitor: None,
            fallback: None,
        };
    }
    match backend {
        Backend::Wayland => {
            return fallback(format!(
                "monitor {:?} ignored: Wayland does not let applications position windows",
                pref.as_str()
            ));
        }
        Backend::Other => {
            return fallback(format!(
                "monitor {:?} ignored: only X11 is supported",
                pref.as_str()
            ));
        }
        Backend::X11 => {}
    }
    if monitors.is_empty() {
        return fallback(format!(
            "monitor {:?} ignored: no monitors detected",
            pref.as_str()
        ));
    }
    let found = match pref {
        MonitorPref::Cursor => None,
        MonitorPref::Primary => monitors.iter().find(|m| m.primary),
        MonitorPref::Named(name) => monitors
            .iter()
            .find(|m| m.name == *name)
            .or_else(|| monitors.iter().find(|m| m.name.eq_ignore_ascii_case(name))),
    };
    match found {
        Some(monitor) => Choice {
            monitor: Some(monitor.clone()),
            fallback: None,
        },
        None => {
            let names: Vec<&str> = monitors.iter().map(|m| m.name.as_str()).collect();
            fallback(format!(
                "monitor {:?} not found (connected: {}); opening where the cursor is",
                pref.as_str(),
                names.join(", ")
            ))
        }
    }
}

/// Inner window rectangle in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// Default inner size scaled by `scale`, capped to `MAX_FRACTION` of each
/// monitor side (never under the minimum unless the monitor itself is
/// smaller), centered on the monitor.
pub fn place(monitor: &MonitorInfo, scale: f64) -> Rect {
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    let side = |desired: u32, min: u32, avail: u32| -> u32 {
        let desired = (desired as f64 * scale).round() as u32;
        let min = ((min as f64 * scale).round() as u32).min(avail);
        let cap = (avail as f64 * MAX_FRACTION).floor() as u32;
        desired.min(cap).max(min)
    };
    let width = side(DEFAULT_INNER.0, MIN_INNER.0, monitor.width);
    let height = side(DEFAULT_INNER.1, MIN_INNER.1, monitor.height);
    Rect {
        x: monitor.x + ((monitor.width - width) / 2) as i32,
        y: monitor.y + ((monitor.height - height) / 2) as i32,
        width,
        height,
    }
}

/// Everything the launch decided, also published in `capabilities.window`.
#[derive(Debug, Clone, PartialEq)]
pub struct Launch {
    pub backend: Backend,
    pub monitors: Vec<MonitorInfo>,
    pub requested: MonitorPref,
    pub source: Source,
    pub saved: MonitorPref,
    pub choice: Choice,
    pub placement: Option<Rect>,
    /// Detection error (no RandR, no X connection), if any.
    pub detect_error: Option<String>,
}

impl Launch {
    pub fn new(
        backend: Backend,
        detected: Result<Vec<MonitorInfo>, String>,
        requested: MonitorPref,
        source: Source,
        saved: MonitorPref,
        scale: f64,
    ) -> Launch {
        let (monitors, detect_error) = match detected {
            Ok(list) => (list, None),
            Err(error) => (Vec::new(), Some(error)),
        };
        let mut choice = choose(&requested, backend, &monitors);
        if let (Some(error), Some(reason)) = (&detect_error, &mut choice.fallback)
            && backend == Backend::X11
        {
            *reason = format!("{reason} ({error})");
        }
        let placement = choice.monitor.as_ref().map(|m| place(m, scale));
        Launch {
            backend,
            monitors,
            requested,
            source,
            saved,
            choice,
            placement,
            detect_error,
        }
    }

    /// `capabilities.window.monitor` plus `window.monitors`.
    pub fn facts(&self) -> (Value, Value) {
        let monitors = Value::Array(self.monitors.iter().map(MonitorInfo::to_json).collect());
        let monitor = json!({
            "requested": self.requested.as_str(),
            "source": self.source.as_str(),
            "saved": self.saved.as_str(),
            "placed": self.choice.monitor.as_ref().map(|m| m.name.clone()),
            "placement": self.placement.map(|r| json!({
                "x": r.x, "y": r.y, "width": r.width, "height": r.height,
            })),
            "fallback": self.choice.fallback,
            "backend": self.backend.as_str(),
            "detectError": self.detect_error,
            "focus": if self.choice.monitor.is_some() { "notActivated" } else { "windowManager" },
        });
        (monitors, monitor)
    }
}

/// `scale` from the X resource `Xft.dpi` (96 dpi = 1.0); absent or bad = 1.0.
pub fn scale_from_resources(resources: &str) -> f64 {
    resources
        .lines()
        .find_map(|line| {
            let (key, value) = line.split_once(':')?;
            (key.trim() == "Xft.dpi").then(|| value.trim().parse::<f64>().ok())?
        })
        .filter(|dpi| *dpi >= 48.0 && *dpi <= 480.0)
        .map_or(1.0, |dpi| dpi / 96.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    fn mon(name: &str, x: i32, y: i32, w: u32, h: u32, primary: bool) -> MonitorInfo {
        MonitorInfo {
            name: name.into(),
            x,
            y,
            width: w,
            height: h,
            primary,
        }
    }

    /// The four monitors of the development machine (`xrandr --listmonitors`).
    fn desk() -> Vec<MonitorInfo> {
        vec![
            mon("DP-1", 1920, 638, 1920, 1080, true),
            mon("eDP-1", 0, 1079, 1920, 1080, false),
            mon("DP-1-0", 480, 179, 1440, 900, false),
            mon("HDMI-1-0", 3840, 0, 1200, 1920, false),
        ]
    }

    #[test]
    fn spec013_selector_accepts_names_primary_and_cursor() {
        assert_eq!(MonitorPref::parse("cursor"), Ok(MonitorPref::Cursor));
        assert_eq!(MonitorPref::parse("primary"), Ok(MonitorPref::Primary));
        assert_eq!(
            MonitorPref::parse(" HDMI-1-0 "),
            Ok(MonitorPref::Named("HDMI-1-0".into()))
        );
        assert_eq!(
            MonitorPref::parse("eDP-1"),
            Ok(MonitorPref::Named("eDP-1".into()))
        );
        for bad in ["", " ", "a b", "../x", "x;y", &"A".repeat(65)] {
            assert!(MonitorPref::parse(bad).is_err(), "{bad:?}");
        }
        for pref in [
            MonitorPref::Cursor,
            MonitorPref::Primary,
            MonitorPref::Named("DP-1".into()),
        ] {
            assert_eq!(MonitorPref::parse(pref.as_str()), Ok(pref));
        }
    }

    #[test]
    fn spec013_flag_parsing() {
        assert_eq!(parse_flag(&args(&["--socket", "/tmp/s"])), Ok(None));
        assert_eq!(
            parse_flag(&args(&["--monitor", "DP-1", "--socket", "/tmp/s"])),
            Ok(Some(MonitorPref::Named("DP-1".into())))
        );
        assert_eq!(
            parse_flag(&args(&["--monitor=primary"])),
            Ok(Some(MonitorPref::Primary))
        );
        // The last occurrence wins, like other repeated flags.
        assert_eq!(
            parse_flag(&args(&["--monitor", "DP-1", "--monitor=cursor"])),
            Ok(Some(MonitorPref::Cursor))
        );
        assert!(parse_flag(&args(&["--monitor"])).is_err());
        assert!(parse_flag(&args(&["--monitor", "--socket"])).is_err());
        assert!(parse_flag(&args(&["--monitor="])).is_err());
        assert!(parse_flag(&args(&["--monitor", "a b"])).is_err());
    }

    #[test]
    fn spec013_precedence_flag_env_saved_cursor() {
        let saved = MonitorPref::Named("eDP-1".into());
        let flag = Some(MonitorPref::Named("DP-1".into()));
        assert_eq!(
            resolve_request(flag.clone(), Some("HDMI-1-0"), &saved),
            Ok((MonitorPref::Named("DP-1".into()), Source::Flag))
        );
        assert_eq!(
            resolve_request(None, Some("HDMI-1-0"), &saved),
            Ok((MonitorPref::Named("HDMI-1-0".into()), Source::Env))
        );
        assert_eq!(
            resolve_request(None, Some(""), &saved),
            Ok((saved.clone(), Source::Saved))
        );
        assert_eq!(
            resolve_request(None, None, &MonitorPref::Cursor),
            Ok((MonitorPref::Cursor, Source::Default))
        );
        // An explicit `cursor` in the env still counts as the env choice.
        assert_eq!(
            resolve_request(None, Some("cursor"), &saved),
            Ok((MonitorPref::Cursor, Source::Env))
        );
        assert!(resolve_request(None, Some("bad name"), &saved).is_err());
        // A bad env value does not matter when the flag decides.
        assert!(resolve_request(flag, Some("bad name"), &saved).is_ok());
    }

    #[test]
    fn spec013_choose_by_name_primary_and_case() {
        let list = desk();
        let pick = |pref: MonitorPref| choose(&pref, Backend::X11, &list);
        assert_eq!(
            pick(MonitorPref::Named("HDMI-1-0".into()))
                .monitor
                .unwrap()
                .name,
            "HDMI-1-0"
        );
        assert_eq!(
            pick(MonitorPref::Named("hdmi-1-0".into()))
                .monitor
                .unwrap()
                .name,
            "HDMI-1-0"
        );
        assert_eq!(pick(MonitorPref::Primary).monitor.unwrap().name, "DP-1");
        let cursor = pick(MonitorPref::Cursor);
        assert_eq!(cursor.monitor, None);
        assert_eq!(cursor.fallback, None);
    }

    #[test]
    fn spec013_missing_monitor_falls_back_to_cursor_with_reason() {
        let list = desk();
        let choice = choose(&MonitorPref::Named("HDMI-2".into()), Backend::X11, &list);
        assert_eq!(choice.monitor, None);
        let reason = choice.fallback.unwrap();
        assert!(
            reason.contains("HDMI-2") && reason.contains("eDP-1"),
            "{reason}"
        );
        // No primary set (possible with RandR): fall back too.
        let mut no_primary = desk();
        no_primary.iter_mut().for_each(|m| m.primary = false);
        assert!(
            choose(&MonitorPref::Primary, Backend::X11, &no_primary)
                .fallback
                .is_some()
        );
        assert!(
            choose(&MonitorPref::Primary, Backend::X11, &[])
                .fallback
                .is_some()
        );
    }

    #[test]
    fn spec013_wayland_ignores_the_option_with_a_warning() {
        let choice = choose(
            &MonitorPref::Named("DP-1".into()),
            Backend::Wayland,
            &desk(),
        );
        assert_eq!(choice.monitor, None);
        assert!(choice.fallback.unwrap().contains("Wayland"));
        // Nothing requested: no warning.
        assert_eq!(
            choose(&MonitorPref::Cursor, Backend::Wayland, &[]).fallback,
            None
        );
    }

    #[test]
    fn spec013_backend_detection() {
        let env = |pairs: &'static [(&'static str, &'static str)]| {
            move |name: &str| {
                pairs
                    .iter()
                    .find(|(k, _)| *k == name)
                    .map(|(_, v)| v.to_string())
            }
        };
        assert_eq!(Backend::detect(env(&[("DISPLAY", ":0")])), Backend::X11);
        assert_eq!(
            Backend::detect(env(&[("DISPLAY", ":0"), ("WAYLAND_DISPLAY", "wayland-0")])),
            Backend::Wayland
        );
        assert_eq!(
            Backend::detect(env(&[("DISPLAY", ":0"), ("WAYLAND_DISPLAY", "")])),
            Backend::X11
        );
        assert_eq!(Backend::detect(env(&[])), Backend::Other);
    }

    #[test]
    fn spec013_geometry_is_centered_and_inside_each_monitor() {
        for monitor in desk() {
            let rect = place(&monitor, 1.0);
            assert!(monitor.contains(&rect), "{monitor:?} {rect:?}");
            assert!(rect.width >= MIN_INNER.0 && rect.height >= MIN_INNER.1);
            assert!(rect.width <= DEFAULT_INNER.0 && rect.height <= DEFAULT_INNER.1);
            let left = rect.x - monitor.x;
            let right = monitor.x + monitor.width as i32 - (rect.x + rect.width as i32);
            assert!((left - right).abs() <= 1, "{monitor:?} {rect:?}");
            // Stays below Mutter's auto-maximize threshold.
            let area = rect.width as f64 * rect.height as f64;
            assert!(area < 0.8 * monitor.width as f64 * monitor.height as f64);
        }
        // 1920x1080 keeps the historical 1400x900.
        assert_eq!(
            place(&desk()[0], 1.0),
            Rect {
                x: 1920 + 260,
                y: 638 + 90,
                width: 1400,
                height: 900
            }
        );
        // 1440x900 is capped to 85 % per side.
        let small = place(&desk()[2], 1.0);
        assert_eq!((small.width, small.height), (1224, 765));
        // Portrait 1200x1920: width capped, height kept.
        let portrait = place(&desk()[3], 1.0);
        assert_eq!((portrait.width, portrait.height), (1020, 900));
    }

    #[test]
    fn spec013_geometry_respects_minimum_and_tiny_monitors() {
        let m = mon("X", 0, 0, 800, 560, false);
        let rect = place(&m, 1.0);
        assert_eq!((rect.width, rect.height), (720, 480));
        assert!(m.contains(&rect));
        let tiny = mon("T", 10, 10, 640, 400, false);
        let rect = place(&tiny, 1.0);
        assert_eq!((rect.width, rect.height), (640, 400));
        assert!(tiny.contains(&rect));
        // HiDPI: sizes scale with the X resource dpi.
        let hidpi = mon("H", 0, 0, 3840, 2160, false);
        let rect = place(&hidpi, 2.0);
        assert_eq!((rect.width, rect.height), (2800, 1800));
        assert_eq!(place(&hidpi, f64::NAN), place(&hidpi, 1.0));
    }

    #[test]
    fn spec013_scale_from_xft_dpi() {
        assert_eq!(
            scale_from_resources("Xft.dpi:\t96\nXft.antialias:\t1\n"),
            1.0
        );
        assert_eq!(scale_from_resources("Xft.dpi: 192"), 2.0);
        assert_eq!(scale_from_resources("Xcursor.size: 24"), 1.0);
        assert_eq!(scale_from_resources("Xft.dpi: lots"), 1.0);
        assert_eq!(scale_from_resources("Xft.dpi: 5"), 1.0);
    }

    #[test]
    fn spec013_launch_facts_report_choice_source_and_fallback() {
        let launch = Launch::new(
            Backend::X11,
            Ok(desk()),
            MonitorPref::Named("HDMI-1-0".into()),
            Source::Flag,
            MonitorPref::Cursor,
            1.0,
        );
        let (monitors, monitor) = launch.facts();
        assert_eq!(monitors.as_array().unwrap().len(), 4);
        assert_eq!(monitors[0]["name"], "DP-1");
        assert_eq!(monitors[0]["primary"], true);
        assert_eq!(monitor["requested"], "HDMI-1-0");
        assert_eq!(monitor["source"], "flag");
        assert_eq!(monitor["saved"], "cursor");
        assert_eq!(monitor["placed"], "HDMI-1-0");
        assert_eq!(monitor["fallback"], Value::Null);
        assert_eq!(monitor["focus"], "notActivated");
        assert_eq!(monitor["placement"]["width"], 1020);

        let missing = Launch::new(
            Backend::X11,
            Err("no RandR".into()),
            MonitorPref::Primary,
            Source::Saved,
            MonitorPref::Primary,
            1.0,
        );
        let (monitors, monitor) = missing.facts();
        assert_eq!(monitors, json!([]));
        assert_eq!(monitor["placed"], Value::Null);
        assert!(monitor["fallback"].as_str().unwrap().contains("no RandR"));
        assert_eq!(monitor["focus"], "windowManager");
        assert_eq!(monitor["detectError"], "no RandR");
    }
}
