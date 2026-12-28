//! Spec 059: the port behind the update card and Settings › «Actualizaciones».
//!
//! `nautaz-desktop` neither downloads nor installs: the root crate implements this port with
//! the code of `nautaz update` and installs it before the window opens. Every call may block,
//! so the window only makes them from a worker thread. The person's own controls are the only
//! caller of [`UpdateRequest::Install`]: no protocol command, socket request or MCP tool maps
//! to it.

use serde_json::Value;
use std::sync::OnceLock;
use std::sync::atomic::AtomicBool;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateRequest {
    /// `{version, autoCheck, active, offBecause}`; no network.
    Status,
    /// The answer of `nautaz update check`. `manual: false`: only if automatic checks are on;
    /// otherwise the answer is `{"off": why}`.
    Check {
        manual: bool,
    },
    /// Downloads and installs the release of the last check, and only that one.
    Install {
        version: String,
    },
    AutoCheck(bool),
    /// Do not offer this version again by itself.
    Skip {
        version: String,
    },
}

/// `(step, bytes done, bytes in total)`.
pub type Progress<'a> = &'a mut dyn FnMut(&str, u64, u64);

pub trait Updater: Send + Sync {
    /// `{"ok":true,"result":…}` or `{"ok":false,"error":{"code","message"}}`. `cancel` stops a
    /// download; what comes after it ends by itself.
    fn run(&self, request: &UpdateRequest, progress: Progress<'_>, cancel: &AtomicBool) -> Value;
}

static PORT: OnceLock<Box<dyn Updater>> = OnceLock::new();

/// Installs the implementation (once, before the window opens).
pub fn install(port: Box<dyn Updater>) {
    let _ = PORT.set(port);
}

pub(crate) fn port() -> Option<&'static dyn Updater> {
    PORT.get().map(|port| port.as_ref())
}
