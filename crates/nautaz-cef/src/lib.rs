//! CEF adapter for Nautaz: browser engine, handlers, probes and capture.
//!
//! This crate owns every CEF-specific dependency. The daemon and the host
//! services live in `nautaz-runtime` and only see the `BrowserEngine` port.

mod bootstrap;
mod engine;
mod recording;

pub use bootstrap::{run, run_serve, run_with_desktop};
pub use engine::{Engine, FileRoots, Shared, Surface};

/// SIGTERM/SIGINT/SIGHUP arrived (handlers installed after CEF initialize); the desktop shell
/// polls it to close in order, like `serve`.
pub fn termination_requested() -> bool {
    nautaz_runtime::signals::termination_requested()
}
