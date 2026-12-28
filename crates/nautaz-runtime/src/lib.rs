//! Application runtime for Nautaz: engine port, daemon and host services.
//!
//! This crate is deliberately independent of Chromium, CEF and the UI. The
//! browser implementation lives behind [`BrowserEngine`]; the daemon and the
//! host services can be tested with a fake engine.

pub mod agent_stops;
pub mod artifact_dirs;
pub mod cancel;
pub mod cooperative;
pub mod daemon;
pub mod diagnostic;
pub mod display;
pub mod engine;
pub mod executor;
pub mod ffmpeg;
pub mod file_lock;
pub mod groups;
pub mod host;
pub mod input_receipt;
pub mod logging;
pub mod memory;
pub mod no_engine;
pub mod options;
pub mod probe_channel;
pub mod profile;
pub mod qa_profiles;
pub mod report_brands;
pub mod retention;
pub mod router;
pub mod scheduler;
pub mod shutdown_watch;
pub mod signals;
pub mod spaces;
pub mod transport;
pub mod update_notice;
pub mod visual;
pub mod window;
pub mod worker;

#[cfg(feature = "crux")]
pub mod crux;

pub use daemon::{
    ListenerHandle, ParkedRequest, SocketRequest, answer_or_park, answer_socket_request,
    drop_parked_requests, park_socket_request, poll_parked_requests, read_request,
    response_timeout, serve, service, spawn_listener,
};
pub use engine::{BrowserEngine, ScrollFollow, SyncSample};
pub use logging::init_logging;
pub use options::ServeOptions;
pub use spaces::SpaceState;
#[cfg(any(unix, windows))]
pub use transport::{SocketFile, bind_socket, bind_socket_recovering_stale};
