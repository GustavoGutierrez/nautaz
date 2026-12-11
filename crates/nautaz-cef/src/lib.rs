//! CEF adapter for Nautaz: browser engine, handlers, probes and capture.
//!
//! This crate owns every CEF-specific dependency. The daemon and the host
//! services live in `nautaz-runtime` and only see the `BrowserEngine` port.

mod bootstrap;
mod engine;
#[cfg(target_os = "macos")]
mod mac;
mod memory;
mod pump;
mod recording;
mod renderer_errors;

pub use bootstrap::{
    CEF_VERSION, DesktopInputs, DesktopRunner, run, run_serve, run_with_desktop, set_sandbox_info,
};
pub use engine::{
    DEFAULT_FRAME_RATE, Engine, FileRoots, InputLane, Shared, Surface, set_product_version,
};
/// Spec 014: the desktop asks CrUX (field data) on a worker thread, on request only.
pub use nautaz_runtime::crux::{CRUX_API_KEY_ENV, query_cached as crux_query};
/// Desktop shell building blocks (spec 009): the host decorator and the socket bridge.
pub use nautaz_runtime::host::HostEngine;
pub use nautaz_runtime::{BrowserEngine, SocketRequest, answer_socket_request};
/// Spec 053: the window parks a socket `wait {kind:"handoff"}` like `serve` does.
pub use nautaz_runtime::{
    ParkedRequest, drop_parked_requests, park_socket_request, poll_parked_requests,
};
/// Spec 016: cooperative command tasks for the desktop window (and their pure model).
pub use nautaz_runtime::{cancel, cooperative, scheduler};
pub use pump::{pump_once, set_pump_waker};

/// SIGTERM/SIGINT/SIGHUP arrived (handlers installed after CEF initialize); the desktop shell
/// polls it to close in order, like `serve`.
pub fn termination_requested() -> bool {
    nautaz_runtime::signals::termination_requested()
}
