//! Browser engines as separate packages (specs 055 and 056).
//!
//! - [`descriptor`]: `nautaz.engine/v1`, what a package contains, and its signed envelope.
//! - [`registry`]: which builds are installed and which one is active.
//! - [`preferences`]: the user's default engine per mode.
//! - [`select`]: pure choice of the build to run.
//! - `sandbox`: whether this system lets the engines isolate their pages.
//! - [`store`]: the engines folder: ownership checks, build state and in-use locks.
//! - [`install`]: transactional install from a local file, and removal.
//! - [`handoff`]: replaces the base process with the engine's executable.
//! - [`cli`]: `nautaz engines ...`.
//!
//! Nothing here opens a network connection or links a browser engine.

#[cfg(unix)]
pub mod cli;
pub mod descriptor;
mod files;
#[cfg(unix)]
pub mod handoff;
#[cfg(unix)]
pub mod install;
pub mod preferences;
pub mod registry;
#[cfg(unix)]
pub mod sandbox;
pub mod select;
#[cfg(unix)]
pub mod store;

#[cfg(all(test, unix))]
mod testkit;

use std::fmt;

/// Version of the agreement between the base and an engine package: the package layout,
/// the hand-off marker and the arguments the entrypoint accepts.
pub const CONTRACT_VERSION: u32 = 1;

/// The exact Chromium this Nautaz runs (spec 055, E05), as in CEF's `cef_version.h`.
/// `src/entry.rs` fails to compile an engine build whose CEF is another one.
pub const CHROMIUM_VERSION: &str = "154.0.34+g14c5a08+chromium-154.0.8037.98";
/// The CEF part of [`CHROMIUM_VERSION`].
pub const CHROMIUM_CEF: (i32, i32, i32) = (154, 0, 34);

/// Mozilla's trademark rules: said wherever Nautaz offers to install Firefox.
pub const FIREFOX_NOTICE: &str = "Firefox is a trademark of the Mozilla Foundation in the U.S. and other countries; Nautaz is not affiliated with Mozilla.";

/// Where the licence of an engine that Nautaz does not serve itself is published.
pub fn license(engine: nautaz_protocol::EngineName) -> Option<&'static str> {
    (engine == nautaz_protocol::EngineName::Firefox).then_some("https://www.mozilla.org/MPL/2.0/")
}

/// What has to be said of an engine that Nautaz does not serve itself.
pub fn notice(engine: nautaz_protocol::EngineName) -> Option<&'static str> {
    (engine == nautaz_protocol::EngineName::Firefox).then_some(FIREFOX_NOTICE)
}

/// Error with a stable code, printed as `{"ok":false,"error":{...}}`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EngineError {
    pub code: &'static str,
    pub message: String,
}

impl EngineError {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

impl fmt::Display for EngineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for EngineError {}

pub type Result<T> = std::result::Result<T, EngineError>;

/// What this Nautaz accepts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Host {
    pub nautaz_version: String,
    pub chromium_version: String,
    pub platform: String,
}

impl Host {
    pub fn current(nautaz_version: &str) -> Self {
        Self {
            nautaz_version: nautaz_version.into(),
            chromium_version: CHROMIUM_VERSION.into(),
            platform: nautaz_update::current_platform(),
        }
    }
}

/// How Nautaz is being run; each mode has its own default engine.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    /// `serve` and `--service`: no window.
    Headless,
    /// The Nautaz window.
    Desktop,
}

impl Mode {
    pub const ALL: [Self; 2] = [Self::Headless, Self::Desktop];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Headless => "headless",
            Self::Desktop => "desktop",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|mode| mode.as_str() == text)
    }
}
