//! Application runtime for Nautaz: engine port, daemon and host services.
//!
//! This crate is deliberately independent of Chromium, CEF and the UI. The
//! browser implementation lives behind [`BrowserEngine`]; the daemon and the
//! host services can be tested with a fake engine.

pub mod cancel;
pub mod daemon;
pub mod diagnostic;
pub mod engine;
pub mod logging;
pub mod options;
pub mod profile;
pub mod spaces;

#[cfg(feature = "crux")]
pub mod crux;

#[cfg(unix)]
pub use daemon::{SocketFile, bind_socket, serve};
pub use daemon::{read_request, service};
pub use engine::BrowserEngine;
pub use logging::init_logging;
pub use options::ServeOptions;
pub use spaces::{Registry, SpaceState};
