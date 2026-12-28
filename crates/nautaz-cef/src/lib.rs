//! CEF adapter for Nautaz: browser engine, handlers, probes and capture.
//!
//! This crate owns every CEF-specific dependency. The daemon and the host
//! services live in `nautaz-runtime` and only see the `BrowserEngine` port, and the desktop
//! window its `WindowEngine` extension (`window.rs`).

mod bootstrap;
mod engine;
mod input_receipts;
#[cfg(target_os = "macos")]
mod mac;
mod memory;
mod pump;
mod recording;
mod renderer_errors;
mod window;

pub use bootstrap::{
    CEF_VERSION, engine_identity, run, run_serve, run_with_desktop, set_sandbox_info,
};
pub use engine::{Engine, FileRoots, set_product_version};
