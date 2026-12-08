//! Spec 042-C (C06): what differs per operating system — where each browser keeps its user
//! data dir, how its cookies are encrypted, where the key lives, and whether importing is
//! verified there.
//!
//! - Linux: `$XDG_CONFIG_HOME/<browser>`; `v10` (fixed key) and `v11` (Secret Service).
//! - macOS: `~/Library/Application Support/<browser>`; `v10` = AES-128-CBC with
//!   PBKDF2-HMAC-SHA1(Keychain «<Name> Safe Storage», `saltysalt`, 1003 iterations).
//! - Windows: `%LOCALAPPDATA%\<vendor>\<browser>\User Data`; `v10` = AES-256-GCM with the
//!   key of `Local State` `os_crypt.encrypted_key` (`DPAPI` + a blob only the same Windows
//!   user can unprotect). `v20` (app-bound encryption, Chrome 127+) can only be opened by
//!   the browser's own elevated service: it is reported as `appBound` and never attempted.
//!
//! Everything here is pure (paths and parsing): testable on any host. The readers that
//! touch the Keychain or DPAPI live in [`crate::keyring`] behind `cfg`.

use nautaz_protocol::{BrowserKind, CommandError};
use std::path::PathBuf;

/// Environment variable that enables importing where it is not verified yet (manual tests
/// of spec 042-C on Windows and macOS). Without it those systems offer no import.
pub const ENV_IMPORT_PREVIEW: &str = "NAUTAZ_COOKIE_IMPORT_PREVIEW";

/// Iterations of the macOS cookie key derivation (Linux uses 1).
pub const MAC_ITERATIONS: u32 = 1003;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    Linux,
    MacOs,
    Windows,
}

impl Platform {
    /// The platform this binary was built for (`None`: no browser layout is known).
    pub fn current() -> Option<Self> {
        if cfg!(target_os = "linux") {
            Some(Self::Linux)
        } else if cfg!(target_os = "macos") {
            Some(Self::MacOs)
        } else if cfg!(target_os = "windows") {
            Some(Self::Windows)
        } else {
            None
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Linux => "linux",
            Self::MacOs => "macos",
            Self::Windows => "windows",
        }
    }

    /// How the browser key is obtained (`capabilities.cookies.keyring`).
    pub fn keyring(self) -> &'static str {
        match self {
            Self::Linux => "secret-service",
            Self::MacOs => "keychain",
            Self::Windows => "dpapi",
        }
    }

    /// Cookie encryption schemes Nautaz opens here.
    pub fn encryption(self) -> &'static [&'static str] {
        match self {
            Self::Linux => &["v10", "v11"],
            Self::MacOs | Self::Windows => &["v10"],
        }
    }
}

/// Base folder (environment) and path segments of a browser's user data dir.
pub fn user_data_segments(platform: Platform, browser: BrowserKind) -> &'static [&'static str] {
    use BrowserKind::*;
    match (platform, browser) {
        (Platform::Linux, Chrome) => &["google-chrome"],
        (Platform::Linux, Brave) => &["BraveSoftware", "Brave-Browser"],
        (Platform::Linux, Chromium) => &["chromium"],
        (Platform::Linux, Edge) => &["microsoft-edge"],
        (Platform::Linux, Vivaldi) => &["vivaldi"],
        (Platform::MacOs, Chrome) => &["Google", "Chrome"],
        (Platform::MacOs, Brave) => &["BraveSoftware", "Brave-Browser"],
        (Platform::MacOs, Chromium) => &["Chromium"],
        (Platform::MacOs, Edge) => &["Microsoft Edge"],
        (Platform::MacOs, Vivaldi) => &["Vivaldi"],
        (Platform::Windows, Chrome) => &["Google", "Chrome", "User Data"],
        (Platform::Windows, Brave) => &["BraveSoftware", "Brave-Browser", "User Data"],
        (Platform::Windows, Chromium) => &["Chromium", "User Data"],
        (Platform::Windows, Edge) => &["Microsoft", "Edge", "User Data"],
        (Platform::Windows, Vivaldi) => &["Vivaldi", "User Data"],
    }
}

/// The folder that holds the browsers' user data dirs: `$XDG_CONFIG_HOME` (absolute) or
/// `~/.config` on Linux, `~/Library/Application Support` on macOS, `%LOCALAPPDATA%` on
/// Windows. `None` when the variable it needs is missing.
pub fn browsers_home(platform: Platform, get: &dyn Fn(&str) -> Option<String>) -> Option<PathBuf> {
    let non_empty = |name: &str| get(name).filter(|value| !value.trim().is_empty());
    match platform {
        Platform::Linux => {
            if let Some(xdg) = non_empty("XDG_CONFIG_HOME").map(PathBuf::from)
                && xdg.is_absolute()
            {
                return Some(xdg);
            }
            non_empty("HOME").map(|home| PathBuf::from(home).join(".config"))
        }
        Platform::MacOs => non_empty("HOME").map(|home| {
            PathBuf::from(home)
                .join("Library")
                .join("Application Support")
        }),
        Platform::Windows => non_empty("LOCALAPPDATA").map(PathBuf::from),
    }
}

/// A browser's user data dir on `platform`.
pub fn user_data_dir(
    platform: Platform,
    browser: BrowserKind,
    get: &dyn Fn(&str) -> Option<String>,
) -> Option<PathBuf> {
    let mut dir = browsers_home(platform, get)?;
    for segment in user_data_segments(platform, browser) {
        dir.push(segment);
    }
    Some(dir)
}

/// Best guess of the browser that owns a user data dir, on any platform's layout.
pub fn infer_browser(dir_text: &str) -> Option<BrowserKind> {
    let text = dir_text.replace('\\', "/").to_ascii_lowercase();
    let has = |needle: &str| text.contains(needle);
    if has("google-chrome") || has("google/chrome") {
        Some(BrowserKind::Chrome)
    } else if has("bravesoftware") || has("brave-browser") {
        Some(BrowserKind::Brave)
    } else if has("microsoft-edge") || has("microsoft edge") || has("microsoft/edge") {
        Some(BrowserKind::Edge)
    } else if has("vivaldi") {
        Some(BrowserKind::Vivaldi)
    } else if has("chromium") {
        Some(BrowserKind::Chromium)
    } else {
        None
    }
}

/// macOS Keychain generic password (service, account) of a browser's cookie key.
pub fn keychain_item(browser: BrowserKind) -> (&'static str, &'static str) {
    match browser {
        BrowserKind::Chrome => ("Chrome Safe Storage", "Chrome"),
        BrowserKind::Brave => ("Brave Safe Storage", "Brave"),
        BrowserKind::Chromium => ("Chromium Safe Storage", "Chromium"),
        BrowserKind::Edge => ("Microsoft Edge Safe Storage", "Microsoft Edge"),
        BrowserKind::Vivaldi => ("Vivaldi Safe Storage", "Vivaldi"),
    }
}

/// Windows: the DPAPI blob of `Local State` `os_crypt.encrypted_key` (base64 of `DPAPI` +
/// blob), ready to unprotect. The app-bound key (`app_bound_encrypted_key`) is never used.
pub fn local_state_dpapi_blob(local_state: &[u8]) -> Result<Vec<u8>, CommandError> {
    use base64::Engine as _;
    let unavailable = |why: &str| {
        crate::keyring::unavailable(format!("Local State has no usable os_crypt key ({why})"))
    };
    let state: serde_json::Value =
        serde_json::from_slice(local_state).map_err(|_| unavailable("not JSON"))?;
    let encoded = state["os_crypt"]["encrypted_key"]
        .as_str()
        .ok_or_else(|| unavailable("missing encrypted_key"))?;
    let raw = base64::engine::general_purpose::STANDARD
        .decode(encoded.trim())
        .map_err(|_| unavailable("encrypted_key is not base64"))?;
    raw.strip_prefix(b"DPAPI")
        .filter(|blob| !blob.is_empty())
        .map(<[u8]>::to_vec)
        .ok_or_else(|| unavailable("encrypted_key is not a DPAPI blob"))
}

/// Whether importing works here, and why not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Availability {
    /// `cookies import` runs.
    pub import: bool,
    /// Verified on a real system with test profiles (Linux today).
    pub verified: bool,
    /// `unverified-platform`, `unsupported-platform` or `preview`.
    pub reason: Option<&'static str>,
}

impl Availability {
    pub fn message(&self) -> Option<&'static str> {
        match self.reason? {
            "unverified-platform" => Some(
                "importing from an installed browser is not verified on this system yet; sign in by hand in a QA profile (profiles create, then space.create {profile}) instead",
            ),
            "unsupported-platform" => Some(
                "importing from an installed browser is not available on this system; sign in by hand in a QA profile instead",
            ),
            "preview" => Some(
                "preview: importing is enabled by NAUTAZ_COOKIE_IMPORT_PREVIEW and not verified on this system yet",
            ),
            _ => None,
        }
    }

    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "available": self.import,
            "verified": self.verified,
            "reason": self.reason,
            "message": self.message(),
            "alternative": (!self.import).then_some("qa-profile"),
        })
    }
}

/// Linux is verified; Windows and macOS import only with [`ENV_IMPORT_PREVIEW`] (their
/// readers are built and unit-tested here but wait for the manual test on real systems).
pub fn availability(platform: Option<Platform>, preview: bool) -> Availability {
    match platform {
        Some(Platform::Linux) => Availability {
            import: true,
            verified: true,
            reason: None,
        },
        Some(Platform::MacOs | Platform::Windows) if preview => Availability {
            import: true,
            verified: false,
            reason: Some("preview"),
        },
        Some(Platform::MacOs | Platform::Windows) => Availability {
            import: false,
            verified: false,
            reason: Some("unverified-platform"),
        },
        None => Availability {
            import: false,
            verified: false,
            reason: Some("unsupported-platform"),
        },
    }
}

/// [`availability`] of this process (`NAUTAZ_COOKIE_IMPORT_PREVIEW=1` enables the preview).
pub fn current_availability(get: &dyn Fn(&str) -> Option<String>) -> Availability {
    let preview = get(ENV_IMPORT_PREVIEW).is_some_and(|v| v.trim() == "1");
    availability(
        simulated_platform(get).unwrap_or(Platform::current()),
        preview,
    )
}

/// Debug builds only: `NAUTAZ_TEST_COOKIE_PLATFORM=windows|macos|none` makes the E2E see
/// another platform's availability (the readers stay this system's). Release ignores it.
pub const ENV_TEST_PLATFORM: &str = "NAUTAZ_TEST_COOKIE_PLATFORM";

fn simulated_platform(get: &dyn Fn(&str) -> Option<String>) -> Option<Option<Platform>> {
    if !cfg!(debug_assertions) {
        return None;
    }
    match get(ENV_TEST_PLATFORM)?.trim() {
        "windows" => Some(Some(Platform::Windows)),
        "macos" => Some(Some(Platform::MacOs)),
        "linux" => Some(Some(Platform::Linux)),
        "none" => Some(None),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(pairs: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<String> {
        move |name: &str| {
            pairs
                .iter()
                .find(|(k, _)| *k == name)
                .map(|(_, v)| v.to_string())
        }
    }

    fn joined(path: Option<PathBuf>) -> Option<Vec<String>> {
        path.map(|p| {
            // The root reads "\\" on a Windows host: spell it "/" so one expectation fits both.
            p.components()
                .map(|c| match c {
                    std::path::Component::RootDir => "/".to_string(),
                    c => c.as_os_str().to_string_lossy().into_owned(),
                })
                .collect()
        })
    }

    #[test]
    fn s042c_c06_user_data_dirs_per_platform() {
        // `XDG_CONFIG_HOME` only counts when absolute, and "/x" has no drive on a Windows
        // host: use a path that is absolute where the test runs.
        const XDG: &str = if cfg!(windows) { r"C:\x" } else { "/x" };
        static VARS: [(&str, &str); 3] = [
            ("HOME", "/h"),
            ("LOCALAPPDATA", "/lad"),
            ("XDG_CONFIG_HOME", XDG),
        ];
        let get = env(&VARS);
        assert_eq!(
            joined(user_data_dir(Platform::Linux, BrowserKind::Brave, &get)),
            joined(Some(
                PathBuf::from(XDG)
                    .join("BraveSoftware")
                    .join("Brave-Browser")
            ))
        );
        if cfg!(unix) {
            assert_eq!(
                joined(user_data_dir(Platform::Linux, BrowserKind::Brave, &get)).unwrap(),
                ["/", "x", "BraveSoftware", "Brave-Browser"]
            );
        }
        assert_eq!(
            joined(user_data_dir(Platform::MacOs, BrowserKind::Chrome, &get)).unwrap(),
            [
                "/",
                "h",
                "Library",
                "Application Support",
                "Google",
                "Chrome"
            ]
        );
        assert_eq!(
            joined(user_data_dir(Platform::MacOs, BrowserKind::Edge, &get)).unwrap(),
            ["/", "h", "Library", "Application Support", "Microsoft Edge"]
        );
        assert_eq!(
            joined(user_data_dir(Platform::Windows, BrowserKind::Edge, &get)).unwrap(),
            ["/", "lad", "Microsoft", "Edge", "User Data"]
        );
        assert_eq!(
            joined(user_data_dir(Platform::Windows, BrowserKind::Chrome, &get)).unwrap(),
            ["/", "lad", "Google", "Chrome", "User Data"]
        );
        for browser in BrowserKind::ALL {
            let windows = user_data_segments(Platform::Windows, browser);
            assert_eq!(windows.last(), Some(&"User Data"), "{browser:?}");
        }
        // Each platform needs its own variable; nothing is guessed without it.
        assert_eq!(
            user_data_dir(
                Platform::Windows,
                BrowserKind::Chrome,
                &env(&[("HOME", "/h")])
            ),
            None
        );
        assert_eq!(
            user_data_dir(
                Platform::MacOs,
                BrowserKind::Chrome,
                &env(&[("LOCALAPPDATA", "/l")])
            ),
            None
        );
        assert_eq!(
            joined(browsers_home(
                Platform::Linux,
                &env(&[("XDG_CONFIG_HOME", "rel"), ("HOME", "/h")])
            ))
            .unwrap(),
            ["/", "h", ".config"]
        );
    }

    #[test]
    fn s042c_c06_browser_inferred_from_any_layout() {
        for (dir, browser) in [
            ("/h/.config/google-chrome", BrowserKind::Chrome),
            (
                "/Users/u/Library/Application Support/Google/Chrome",
                BrowserKind::Chrome,
            ),
            (
                r"C:\Users\u\AppData\Local\Google\Chrome\User Data",
                BrowserKind::Chrome,
            ),
            (
                r"C:\Users\u\AppData\Local\Microsoft\Edge\User Data",
                BrowserKind::Edge,
            ),
            (
                "/Users/u/Library/Application Support/Microsoft Edge",
                BrowserKind::Edge,
            ),
            (
                r"C:\Users\u\AppData\Local\BraveSoftware\Brave-Browser\User Data",
                BrowserKind::Brave,
            ),
            (
                r"C:\Users\u\AppData\Local\Vivaldi\User Data",
                BrowserKind::Vivaldi,
            ),
            (
                "/Users/u/Library/Application Support/Chromium",
                BrowserKind::Chromium,
            ),
        ] {
            assert_eq!(infer_browser(dir), Some(browser), "{dir}");
        }
        assert_eq!(infer_browser("/tmp/synthetic"), None);
    }

    #[test]
    fn s042c_c06_keychain_items_and_encryption_per_platform() {
        assert_eq!(
            keychain_item(BrowserKind::Chrome),
            ("Chrome Safe Storage", "Chrome")
        );
        assert_eq!(
            keychain_item(BrowserKind::Edge),
            ("Microsoft Edge Safe Storage", "Microsoft Edge")
        );
        assert_eq!(Platform::Linux.encryption(), ["v10", "v11"]);
        assert_eq!(Platform::Windows.encryption(), ["v10"]);
        assert_eq!(Platform::MacOs.keyring(), "keychain");
        assert_eq!(Platform::Windows.keyring(), "dpapi");
    }

    #[test]
    fn s042c_c06_local_state_key_is_the_dpapi_blob_never_the_app_bound_one() {
        use base64::Engine as _;
        let b64 = |bytes: &[u8]| base64::engine::general_purpose::STANDARD.encode(bytes);
        let state = serde_json::json!({"os_crypt": {
            "encrypted_key": b64(b"DPAPI\x01\x02\x03"),
            "app_bound_encrypted_key": b64(b"APPB\x09\x09"),
        }});
        assert_eq!(
            local_state_dpapi_blob(state.to_string().as_bytes()).unwrap(),
            vec![1, 2, 3]
        );
        for bad in [
            serde_json::json!({}),
            serde_json::json!({"os_crypt": {"encrypted_key": "%%%"}}),
            serde_json::json!({"os_crypt": {"encrypted_key": b64(b"APPB\x01")}}),
            serde_json::json!({"os_crypt": {"encrypted_key": b64(b"DPAPI")}}),
        ] {
            let error = local_state_dpapi_blob(bad.to_string().as_bytes()).unwrap_err();
            assert_eq!(error.code, "COOKIE_KEYRING_UNAVAILABLE", "{bad}");
        }
        assert!(local_state_dpapi_blob(b"not json").is_err());
    }

    #[test]
    fn s042c_c06_only_verified_platforms_offer_import() {
        let linux = availability(Some(Platform::Linux), false);
        assert!(linux.import && linux.verified && linux.reason.is_none());
        for platform in [Platform::Windows, Platform::MacOs] {
            let off = availability(Some(platform), false);
            assert!(!off.import && !off.verified);
            assert_eq!(off.reason, Some("unverified-platform"));
            assert!(off.message().unwrap().contains("QA profile"));
            assert_eq!(off.to_json()["alternative"], "qa-profile");
            let preview = availability(Some(platform), true);
            assert!(preview.import && !preview.verified);
            assert_eq!(preview.reason, Some("preview"));
            assert!(preview.to_json()["alternative"].is_null());
        }
        let none = availability(None, true);
        assert!(!none.import);
        assert_eq!(none.reason, Some("unsupported-platform"));
        assert_eq!(
            current_availability(&env(&[(ENV_IMPORT_PREVIEW, "1")])).import,
            cfg!(any(
                target_os = "linux",
                target_os = "macos",
                target_os = "windows"
            ))
        );
    }

    #[test]
    fn s042c_c06_debug_builds_can_simulate_another_platforms_availability() {
        let on = current_availability(&env(&[(ENV_TEST_PLATFORM, "windows")]));
        assert_eq!(on.import, !cfg!(debug_assertions));
        let preview = current_availability(&env(&[
            (ENV_TEST_PLATFORM, "macos"),
            (ENV_IMPORT_PREVIEW, "1"),
        ]));
        assert!(preview.import);
        let unknown = current_availability(&env(&[(ENV_TEST_PLATFORM, "plan9")]));
        assert_eq!(unknown, availability(Platform::current(), false));
    }
}
