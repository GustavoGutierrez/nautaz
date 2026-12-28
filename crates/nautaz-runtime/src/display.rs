//! F43: display/headless mode resolution for the CEF host.
//!
//! Pure logic: the CEF bootstrap passes the raw flag, `NAUTAZ_HEADLESS` and the
//! `DISPLAY`/`WAYLAND_DISPLAY` values, and applies the returned Chromium switches.
//! Headless keeps the sandbox: on Linux it only changes the Ozone platform and the GL backend.
//! Spec 034: on Windows and macOS the window system is always present and offscreen rendering
//! needs no display variable, so "headless" only means "no window" and adds no switch.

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

/// Which switch set applies: Linux (Ozone) or a native window system (Windows/macOS).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    Linux,
    Native,
}

impl Platform {
    /// The platform this binary was built for.
    pub const CURRENT: Self = if cfg!(target_os = "linux") {
        Self::Linux
    } else {
        Self::Native
    };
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

/// Spec 034, Windows/macOS: same request rules as Linux without `DISPLAY`. The window
/// always has a window system; a service without a window is "headless" (offscreen).
pub fn resolve_native_display_mode(
    request: DisplayRequest,
    source: &'static str,
    desktop_ui: bool,
) -> Result<DisplayResolution, String> {
    let (mode, reason) = match request {
        DisplayRequest::Headless if desktop_ui => {
            return Err(
                "DISPLAY_REQUIRED: the desktop window cannot run headless; use --service or serve"
                    .into(),
            );
        }
        DisplayRequest::Headless => (DisplayMode::Headless, "headless requested"),
        DisplayRequest::Display => (DisplayMode::Display, "display requested"),
        DisplayRequest::Auto if desktop_ui => (DisplayMode::Display, "native window system"),
        DisplayRequest::Auto => (DisplayMode::Headless, "no window: offscreen rendering"),
    };
    Ok(DisplayResolution {
        mode,
        source,
        reason: reason.into(),
    })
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
        self.chromium_switches_on(Platform::CURRENT)
    }

    /// Ozone switches exist only on Linux; Windows/macOS render offscreen with their own GL.
    pub fn chromium_switches_on(
        self,
        platform: Platform,
    ) -> &'static [(&'static str, &'static str)] {
        match (platform, self) {
            (Platform::Native, _) | (Platform::Linux, Self::Display) => &[],
            // ANGLE over SwiftShader Vulkan: the default ANGLE/EGL backend opens an X
            // display, so without it the GPU process fails and restarts in a loop.
            (Platform::Linux, Self::Headless) => {
                &[("ozone-platform", "headless"), ("use-angle", "swiftshader")]
            }
        }
    }
}

impl DisplayResolution {
    /// `capabilities.display`.
    pub fn to_json(&self) -> Value {
        self.to_json_on(Platform::CURRENT)
    }

    pub fn to_json_on(&self, platform: Platform) -> Value {
        let switches: Vec<String> = self
            .mode
            .chromium_switches_on(platform)
            .iter()
            .map(|(name, value)| format!("--{name}={value}"))
            .collect();
        json!({
            "mode": self.mode.as_str(),
            "source": self.source,
            "reason": self.reason,
            "ozonePlatform": match (platform, self.mode) {
                (Platform::Native, _) => Value::Null,
                (Platform::Linux, DisplayMode::Headless) => json!("headless"),
                (Platform::Linux, DisplayMode::Display) => json!("x11"),
            },
            "chromiumSwitches": switches,
            "sandbox": true,
            "xvfb": false,
        })
    }
}

/// F43: `--headless`, `NAUTAZ_HEADLESS`, then auto-detection from DISPLAY (Linux) or the
/// native window system (Windows/macOS, spec 034).
pub fn resolve(headless_flag: bool, desktop_ui: bool) -> Result<DisplayResolution, String> {
    let env = std::env::var(ENV_HEADLESS).ok();
    let (request, source) = parse_display_request(headless_flag, env.as_deref())?;
    #[cfg(target_os = "linux")]
    return resolve_display_mode(
        request,
        source,
        std::env::var_os("DISPLAY").as_deref(),
        std::env::var_os("WAYLAND_DISPLAY").as_deref(),
        desktop_ui,
    );
    #[cfg(not(target_os = "linux"))]
    resolve_native_display_mode(request, source, desktop_ui)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn s034_native_window_and_service_need_no_display_variable() {
        // Windows/macOS: the window system is always there and offscreen rendering needs no
        // DISPLAY, so the window opens without it and services run without a window.
        let window = resolve_native_display_mode(DisplayRequest::Auto, "auto", true).unwrap();
        assert_eq!(window.mode, DisplayMode::Display);
        let service = resolve_native_display_mode(DisplayRequest::Auto, "auto", false).unwrap();
        assert_eq!(service.mode, DisplayMode::Headless);
        let forced = resolve_native_display_mode(DisplayRequest::Headless, "flag", false).unwrap();
        assert_eq!(
            (forced.mode, forced.source),
            (DisplayMode::Headless, "flag")
        );
        let display = resolve_native_display_mode(DisplayRequest::Display, "env", false).unwrap();
        assert_eq!(display.mode, DisplayMode::Display);
    }

    #[test]
    fn s034_native_headless_window_is_rejected() {
        let error =
            resolve_native_display_mode(DisplayRequest::Headless, "flag", true).unwrap_err();
        assert!(error.starts_with("DISPLAY_REQUIRED"), "{error}");
        assert!(error.contains("--service"), "{error}");
    }

    #[test]
    fn s034_native_platforms_get_no_ozone_switches() {
        for mode in [DisplayMode::Display, DisplayMode::Headless] {
            assert!(mode.chromium_switches_on(Platform::Native).is_empty());
        }
        assert_eq!(
            DisplayMode::Headless.chromium_switches_on(Platform::Linux),
            &[("ozone-platform", "headless"), ("use-angle", "swiftshader")]
        );
        let native = DisplayResolution {
            mode: DisplayMode::Headless,
            source: "auto",
            reason: "no window".into(),
        };
        let json = native.to_json_on(Platform::Native);
        assert_eq!(json["ozonePlatform"], Value::Null);
        assert_eq!(json["chromiumSwitches"], json!([]));
        assert_eq!(json["sandbox"], true);
    }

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
        let switches = DisplayMode::Headless.chromium_switches_on(Platform::Linux);
        assert!(switches.contains(&("ozone-platform", "headless")));
        assert!(
            switches
                .iter()
                .all(|(name, _)| !name.contains("sandbox") && *name != "single-process")
        );
        assert!(
            DisplayMode::Display
                .chromium_switches_on(Platform::Linux)
                .is_empty()
        );
        let json = resolve_display_mode(DisplayRequest::Auto, "auto", None, None, false)
            .unwrap()
            .to_json_on(Platform::Linux);
        assert_eq!(json["mode"], "headless");
        assert_eq!(json["sandbox"], true);
        assert_eq!(json["xvfb"], false);
    }
}
