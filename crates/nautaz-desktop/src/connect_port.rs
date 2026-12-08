//! Spec 042-A: the port the «Conectar mi agente» assistant drives.
//!
//! `nautaz-desktop` never depends on `nautaz-interfaces` (`tests/architecture.rs`): the
//! root crate implements this port with `nautaz connect` and `nautaz doctor` as a library
//! (the same code and the same JSON bodies as `--json`) and installs it before the window
//! opens. Every call may block (files, the `claude`/`codex` CLIs, an MCP child): the
//! window only calls it from worker threads.

use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// What `nautaz connect <client>` does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConnectMode {
    Preview,
    /// `--apply --expect <fingerprint>` (`CONFIG_CHANGED` if the target changed).
    Apply {
        expect: Option<String>,
    },
    Revert {
        expect: Option<String>,
    },
    Manual,
}

/// One `nautaz connect <client> [--scope] [--project]` call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectRequest {
    /// `claude-code`, `codex`, `cursor` or `generic`.
    pub client: String,
    /// `user` or `project`.
    pub scope: String,
    pub project: Option<PathBuf>,
    pub mode: ConnectMode,
}

pub trait AgentConnect: Send + Sync {
    /// `nautaz connect list --json` (detection and per-scope state of every client).
    fn list(&self, project: Option<&Path>) -> Value;
    /// `nautaz connect <client> … --json`.
    fn connect(&self, request: &ConnectRequest) -> Value;
    /// `nautaz doctor --json` against the window's socket; `progress(stage, result)` as
    /// each stage finishes.
    fn doctor(&self, project: Option<&Path>, progress: &mut dyn FnMut(&str, &Value)) -> Value;
    /// Hosts observed calling `nautaz mcp` and when Nautaz last wrote each client's entry
    /// (files only; polled while waiting for «agente conectado»).
    fn observed(&self) -> Value;
}

static PORT: OnceLock<Box<dyn AgentConnect>> = OnceLock::new();

/// Installs the implementation (once, before the window opens).
pub fn install(port: Box<dyn AgentConnect>) {
    let _ = PORT.set(port);
}

/// The installed implementation (`None` in builds that did not install one).
pub(crate) fn port() -> Option<&'static dyn AgentConnect> {
    PORT.get().map(|port| port.as_ref())
}
