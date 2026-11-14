//! CEF adapter for Nautaz: browser engine, handlers, probes and capture.
//!
//! This crate owns every CEF-specific dependency. The daemon and the host
//! services live in `nautaz-runtime` and only see the `BrowserEngine` port.

mod bootstrap;
mod engine;
mod recording;

pub use bootstrap::{run, run_serve, run_with_desktop};
pub use engine::{Engine, FileRoots, Shared, Surface};
