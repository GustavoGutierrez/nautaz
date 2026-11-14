//! F43: display/headless mode resolution for the Linux CEF host.
//!
//! Pure logic: the CEF bootstrap passes the raw flag, `NAUTAZ_HEADLESS` and the
//! `DISPLAY`/`WAYLAND_DISPLAY` values, and applies the returned Chromium switches.
//! Headless keeps the sandbox: it only changes the Ozone platform and the GL backend.

use serde_json::{Value, json};
use std::ffi::OsStr;

/// Environment override: `auto` (default), `1`/`true`/`on`/`headless` or `0`/`false`/`off`/`display`.
pub const ENV_HEADLESS: &str = "NAUTAZ_HEADLESS";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisplayRequest {
    Auto,
    Headless,
    Display,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisplayMode {
    /// Chromium uses the X11 Ozone platform of the existing `DISPLAY`.
    Display,
    /// Chromium uses the headless Ozone platform: no X/Wayland connection at all.
    Headless,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisplayResolution {
    pub mode: DisplayMode,
    /// `flag`, `env` or `auto`.
    pub source: &'static str,
    pub reason: String,
}

/// Resolve the request from `--headless` and `NAUTAZ_HEADLESS`. The flag wins.
pub fn parse_display_request(
    headless_flag: bool,
    env: Option<&str>,
) -> Result<(DisplayRequest, &'static str), String> {
    if headless_flag {
        return Ok((DisplayRequest::Headless, "flag"));
    }
    let Some(raw) = env else {
        return Ok((DisplayRequest::Auto, "auto"));
    };
    match raw.trim().to_ascii_lowercase().as_str() {
        "" | "auto" => Ok((DisplayRequest::Auto, "auto")),
        "1" | "true" | "on" | "yes" | "headless" => Ok((DisplayRequest::Headless, "env")),
        "0" | "false" | "off" | "no" | "display" => Ok((DisplayRequest::Display, "env")),
        other => Err(format!(
            "INVALID_ARGUMENT: {ENV_HEADLESS}={other:?}; expected auto, 1 or 0"
        )),
    }
}

fn present(value: Option<&OsStr>) -> bool {
    value.map(|v| !v.is_empty()).unwrap_or(false)
}

/// Decide the mode. `desktop_ui` is true when the native egui window will open:
/// that window needs a real display, so it never resolves to headless.
pub fn resolve_display_mode(
    request: DisplayRequest,
    source: &'static str,
    display: Option<&OsStr>,
    wayland: Option<&OsStr>,
    desktop_ui: bool,
) -> Result<DisplayResolution, String> {
    let has_x = present(display);
    match request {
        DisplayRequest::Headless if desktop_ui => Err(
            "DISPLAY_REQUIRED: the desktop window needs a display; use --service or serve for headless"
                .into(),
        ),
        DisplayRequest::Headless => Ok(DisplayResolution {
            mode: DisplayMode::Headless,
            source,
            reason: "headless requested".into(),
        }),
        DisplayRequest::Display if !has_x => Err(
            "DISPLAY_REQUIRED: display mode requested but DISPLAY is not set (X11 is the only verified display backend)"
                .into(),
        ),
        DisplayRequest::Display => Ok(DisplayResolution {
            mode: DisplayMode::Display,
            source,
            reason: "display requested".into(),
        }),
        DisplayRequest::Auto if has_x => Ok(DisplayResolution {
            mode: DisplayMode::Display,
            source,
            reason: "DISPLAY is set".into(),
        }),
        DisplayRequest::Auto if desktop_ui => Err(
            "DISPLAY_REQUIRED: the desktop window needs DISPLAY; use --service or serve for headless"
                .into(),
        ),
        DisplayRequest::Auto => Ok(DisplayResolution {
            mode: DisplayMode::Headless,
            source,
            reason: if present(wayland) {
                "DISPLAY is not set; WAYLAND_DISPLAY is ignored (Wayland Ozone is not verified)".into()
            } else {
                "neither DISPLAY nor WAYLAND_DISPLAY is set".into()
            },
        }),
    }
}

impl DisplayMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Display => "display",
            Self::Headless => "headless",
        }
    }

    /// Chromium switches for the browser process (children inherit them).
    /// Never includes `--no-sandbox` or anything that weakens isolation.
    pub fn chromium_switches(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Self::Display => &[],
            // ANGLE over SwiftShader Vulkan: the default ANGLE/EGL backend opens an X
            // display, so without it the GPU process fails and restarts in a loop.
            Self::Headless => &[("ozone-platform", "headless"), ("use-angle", "swiftshader")],
        }
    }
}

impl DisplayResolution {
    /// `capabilities.display`.
    pub fn to_json(&self) -> Value {
        let switches: Vec<String> = self
            .mode
            .chromium_switches()
            .iter()
            .map(|(name, value)| format!("--{name}={value}"))
            .collect();
        json!({
            "mode": self.mode.as_str(),
            "source": self.source,
            "reason": self.reason,
            "ozonePlatform": if self.mode == DisplayMode::Headless { "headless" } else { "x11" },
            "chromiumSwitches": switches,
            "sandbox": true,
            "xvfb": false,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn os(value: &str) -> Option<&OsStr> {
        Some(OsStr::new(value))
    }

    #[test]
    fn f43_flag_wins_over_env_and_env_values_parse() {
        assert_eq!(
            parse_display_request(true, Some("0")).unwrap(),
            (DisplayRequest::Headless, "flag")
        );
        assert_eq!(
            parse_display_request(false, None).unwrap(),
            (DisplayRequest::Auto, "auto")
        );
        assert_eq!(
            parse_display_request(false, Some("auto")).unwrap(),
            (DisplayRequest::Auto, "auto")
        );
        assert_eq!(
            parse_display_request(false, Some(" Headless ")).unwrap(),
            (DisplayRequest::Headless, "env")
        );
        assert_eq!(
            parse_display_request(false, Some("0")).unwrap(),
            (DisplayRequest::Display, "env")
        );
        assert!(
            parse_display_request(false, Some("maybe"))
                .unwrap_err()
                .starts_with("INVALID_ARGUMENT")
        );
    }

    #[test]
    fn f43_auto_uses_display_when_x_is_present_and_headless_otherwise() {
        let r = resolve_display_mode(DisplayRequest::Auto, "auto", os(":1"), None, false).unwrap();
        assert_eq!(r.mode, DisplayMode::Display);
        let r = resolve_display_mode(DisplayRequest::Auto, "auto", None, None, false).unwrap();
        assert_eq!(r.mode, DisplayMode::Headless);
        // Empty DISPLAY counts as absent.
        let r = resolve_display_mode(DisplayRequest::Auto, "auto", os(""), None, false).unwrap();
        assert_eq!(r.mode, DisplayMode::Headless);
        // Wayland-only sessions are headless: the X11 Ozone platform would fail.
        let r = resolve_display_mode(DisplayRequest::Auto, "auto", None, os("wayland-0"), false)
            .unwrap();
        assert_eq!(r.mode, DisplayMode::Headless);
        assert!(r.reason.contains("WAYLAND_DISPLAY"));
    }

    #[test]
    fn f43_explicit_requests_and_desktop_ui_are_checked() {
        let r =
            resolve_display_mode(DisplayRequest::Headless, "flag", os(":1"), None, false).unwrap();
        assert_eq!((r.mode, r.source), (DisplayMode::Headless, "flag"));
        assert!(
            resolve_display_mode(DisplayRequest::Display, "env", None, None, false)
                .unwrap_err()
                .starts_with("DISPLAY_REQUIRED")
        );
        assert!(
            resolve_display_mode(DisplayRequest::Headless, "flag", os(":1"), None, true)
                .unwrap_err()
                .starts_with("DISPLAY_REQUIRED")
        );
        assert!(
            resolve_display_mode(DisplayRequest::Auto, "auto", None, None, true)
                .unwrap_err()
                .starts_with("DISPLAY_REQUIRED")
        );
        let r = resolve_display_mode(DisplayRequest::Auto, "auto", os(":0"), None, true).unwrap();
        assert_eq!(r.mode, DisplayMode::Display);
    }

    #[test]
    fn f43_headless_switches_never_disable_the_sandbox() {
        let switches = DisplayMode::Headless.chromium_switches();
        assert!(switches.contains(&("ozone-platform", "headless")));
        assert!(
            switches
                .iter()
                .all(|(name, _)| !name.contains("sandbox") && *name != "single-process")
        );
        assert!(DisplayMode::Display.chromium_switches().is_empty());
        let json = resolve_display_mode(DisplayRequest::Auto, "auto", None, None, false)
            .unwrap()
            .to_json();
        assert_eq!(json["mode"], "headless");
        assert_eq!(json["sandbox"], true);
        assert_eq!(json["xvfb"], false);
    }
}
