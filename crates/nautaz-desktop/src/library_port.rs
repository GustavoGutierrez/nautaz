//! Spec 057 (N07–N12): the port behind the «Proyectos» and «Informes» pages.
//!
//! `nautaz-desktop` never depends on `nautaz-interfaces` (`tests/architecture.rs`): the root
//! crate implements this port with `nautaz projects` and `nautaz reports` as a library (same
//! files, same JSON bodies) and installs it before the window opens. Every call reads files:
//! the window only makes them from worker threads. No protocol command, socket request or MCP
//! tool reaches this port (D3).

use serde_json::Value;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::JoinHandle;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LibraryRequest {
    /// `nautaz projects list`.
    Projects,
    AddProject {
        folder: PathBuf,
    },
    /// Creates a first profile in the folder; never replaces a file.
    CreateProject {
        folder: PathBuf,
        base_url: Option<String>,
    },
    /// Forgets the project; its files stay.
    RemoveProject {
        project: String,
    },
    /// Shows the project's folder in the system's file manager.
    OpenProject {
        project: String,
    },
    /// `nautaz reports list`.
    Reports {
        project: Option<String>,
        result: Option<String>,
        since_ms: Option<u64>,
    },
    ShowReport {
        report: String,
    },
    /// Opens the full report in the system's browser.
    OpenReport {
        report: String,
    },
}

/// What the window wants of a run that is going on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Stop {
    No,
    /// The person cancelled: it may finish what it is writing.
    Cancel,
    /// The window is closing.
    Now,
}

/// Shared between the window and the worker of a run. It only goes forward.
#[derive(Debug, Default)]
pub struct RunControl(AtomicU8);

impl RunControl {
    pub fn stop(&self) -> Stop {
        match self.0.load(Ordering::Relaxed) {
            0 => Stop::No,
            1 => Stop::Cancel,
            _ => Stop::Now,
        }
    }

    pub fn ask(&self, stop: Stop) {
        self.0.fetch_max(stop as u8, Ordering::Relaxed);
    }
}

pub trait Library: Send + Sync {
    /// `{"ok":true,"result":…}` or `{"ok":false,"error":{"code","message","details"?}}`.
    fn call(&self, request: &LibraryRequest) -> Value;

    /// Runs a registered project against this window's socket and returns when nothing of
    /// the run is left. `event` gets the lines of `nautaz projects run --events`.
    fn run(&self, project: &str, control: &RunControl, event: &mut dyn FnMut(Value));
}

static PORT: OnceLock<Box<dyn Library>> = OnceLock::new();
/// The worker of the last run, to wait for it when the window closes.
static RUN: Mutex<Option<(Arc<RunControl>, JoinHandle<()>)>> = Mutex::new(None);

/// Installs the implementation (once, before the window opens).
pub fn install(port: Box<dyn Library>) {
    let _ = PORT.set(port);
}

pub(crate) fn port() -> Option<&'static dyn Library> {
    PORT.get().map(|port| port.as_ref())
}

/// Starts the only run of the window. `None`: there is no port or no thread for it.
pub(crate) fn start_run(
    project: String,
    mut event: impl FnMut(Value) + Send + 'static,
) -> Option<Arc<RunControl>> {
    let port = port()?;
    let control = Arc::new(RunControl::default());
    let seen = control.clone();
    let worker = std::thread::Builder::new()
        .name("nautaz-project-run".into())
        .spawn(move || port.run(&project, &seen, &mut event))
        .ok()?;
    *RUN.lock().unwrap_or_else(|e| e.into_inner()) = Some((control.clone(), worker));
    Some(control)
}

/// Ends the run, if any, and waits until its processes are gone (the port bounds it).
pub(crate) fn finish_run() {
    let run = RUN.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some((control, worker)) = run {
        control.ask(Stop::Now);
        let _ = worker.join();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn n08_a_stop_never_goes_back() {
        let control = RunControl::default();
        assert_eq!(control.stop(), Stop::No);
        control.ask(Stop::Now);
        control.ask(Stop::Cancel);
        assert_eq!(control.stop(), Stop::Now);
    }
}
