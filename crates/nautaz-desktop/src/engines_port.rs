//! Specs 055–057: the port behind Settings › «Motores web».
//!
//! `nautaz-desktop` never depends on `nautaz-engines` (`tests/architecture.rs`): the root
//! crate implements this port with `nautaz engines` as a library (the same code and the same
//! JSON bodies) and installs it before the window opens. Every call may block (hashing and
//! extracting hundreds of megabytes, a health check): the window only makes them from worker
//! threads.
//!
//! Spec 056 (M14): the window's own controls are the only caller. The socket, MCP and
//! `source` labels never reach this port: no protocol command maps to it.

use serde_json::Value;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EngineRequest {
    /// `nautaz engines list` plus `manage` (`managed`, `included`, `unsupported`) and
    /// `running` (the build this window runs on).
    List,
    /// Checks the signed descriptor (with the public key in `key`, or as a release of Nautaz)
    /// and says what installing it would do; `preview` in the answer names it for
    /// [`EngineRequest::Install`].
    Preview {
        descriptor: PathBuf,
        key: Option<PathBuf>,
    },
    /// Spec 059: the same for the engine published with this version, with what it
    /// downloads (`downloadBytes`) and from where (`origins`). Nothing but the signed release
    /// is downloaded yet.
    PreviewPublished {
        engine: String,
    },
    /// Installs the package of that preview and no other, downloading it if it was published.
    Install {
        preview: u64,
    },
    /// Stops the download of that install; returns at once.
    CancelDownload,
    Verify {
        engine: String,
    },
    /// `None`: automatic. `mode` is `headless` or `desktop`.
    Default {
        engine: Option<String>,
        mode: String,
    },
    Rollback {
        engine: String,
    },
    /// `None`: every build of the engine.
    Remove {
        engine: String,
        build: Option<String>,
    },
    /// Whether Nautaz can be started again from here; changes nothing.
    CheckRestart,
}

pub trait EngineManager: Send + Sync {
    /// `{"ok":true,"result":…}` or `{"ok":false,"error":{"code","message"}}`;
    /// `progress(phase)` as each phase starts.
    fn run(&self, request: &EngineRequest, progress: &mut dyn FnMut(&str)) -> Value;
}

static PORT: OnceLock<Box<dyn EngineManager>> = OnceLock::new();
/// Why the window opened without the installed engine.
static START_ERROR: OnceLock<String> = OnceLock::new();
static RESTART: AtomicBool = AtomicBool::new(false);

/// Installs the implementation (once, before the window opens).
pub fn install(port: Box<dyn EngineManager>) {
    let _ = PORT.set(port);
}

pub(crate) fn port() -> Option<&'static dyn EngineManager> {
    PORT.get().map(|port| port.as_ref())
}

/// `CODE: message` of the installed engine that could not be started.
pub fn set_start_error(error: String) {
    let _ = START_ERROR.set(error);
}

pub(crate) fn start_error() -> Option<&'static str> {
    START_ERROR.get().map(String::as_str)
}

/// The user ordered a restart: the caller of `run` starts Nautaz again once the window,
/// its socket and its engine are closed.
pub fn restart_requested() -> bool {
    RESTART.load(Ordering::Relaxed)
}

pub(crate) fn request_restart() {
    RESTART.store(true, Ordering::Relaxed);
}
