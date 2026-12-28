//! Port between the desktop window and whatever runs the pages (spec 056, M17).
//!
//! The window needs more than [`BrowserEngine`]: the painted surfaces, page-local input that
//! does not wait for the engine, the message pump and a few operations of its own. All of it
//! is here in neutral types, so the window links no engine: `nautaz-cef` implements it and
//! [`crate::no_engine::NoEngine`] is the implementation with nothing behind it.
//!
//! Trait objects and not a generic: the window is one type with methods in many files, it
//! gets one engine per process, and what is hot (a frame) is borrowed through the same lock
//! as before, never copied.

use crate::cancel::CancelRegistry;
use crate::daemon::{ListenerHandle, SocketRequest, read_request, spawn_listener};
use crate::engine::{BrowserEngine, ScrollFollow, SyncSample};
use crate::host::HostEngine;
use crate::spaces::SpaceState;
use nautaz_protocol::{
    ActivitySource, AppMemory, CanopyTool, ClientTag, Command, CommandError, FaviconState, Frame,
    LayoutState, ScrollApply, SslFacts,
};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

/// OSR paint rate of a new space (`serve`, stdin, headless and spaces the window does not
/// draw). Spec 016 raises it only for spaces drawn in the desktop window.
pub const DEFAULT_FRAME_RATE: i32 = 15;

/// What the window draws of one space, read under the lock the engine paints with.
pub trait PageSurface: Send {
    fn state(&self) -> &SpaceState;
    fn frame(&self) -> &Frame;
    fn favicon(&self) -> &FaviconState;
    /// TLS facts of the visible navigation entry.
    fn security(&self) -> Option<&SslFacts>;
    /// A recording is running.
    fn recording(&self) -> bool;
    /// The engine, when it is not the one inside this process.
    fn engine(&self) -> Option<&nautaz_protocol::EngineIdentity> {
        None
    }
    /// `false`: the frame is the last capture, not what the page shows now, and the window
    /// cannot send input.
    fn live(&self) -> bool {
        true
    }
}

/// A surface shared by the engine that paints it and the window.
pub type SharedSurface = Arc<Mutex<dyn PageSurface>>;

/// Spec 016 D1b: input that only needs its own page, run without borrowing the engine so the
/// window can interleave it with another space's waiting command.
pub trait InputLane {
    fn space(&self) -> &str;
    /// Same validation, lease check and secret scrub as the engine's `execute`.
    fn execute(&self, command: Command) -> Result<Value, CommandError>;
}

/// Commands an [`InputLane`] accepts.
pub fn lane_accepts(command: &Command) -> bool {
    matches!(
        command,
        Command::MouseMove { .. }
            | Command::Hover { .. }
            | Command::Click { .. }
            | Command::Wheel { .. }
            | Command::ScrollBy { .. }
            | Command::Touch { .. }
    )
}

/// The engine as the window uses it.
pub trait WindowEngine: BrowserEngine {
    fn surfaces(&self) -> Vec<SharedSurface>;
    /// Spec 011: latest app memory total.
    fn app_memory(&self) -> AppMemory;
    /// Spec 015: layers currently drawing something in `space`. Host state only, no probe.
    fn canopy_active(&self, space: &str) -> Vec<CanopyTool>;
    /// `None` when the space is unknown or may not use a side lane (it records evidence).
    fn input_lane(&self, space: &str) -> Option<Rc<dyn InputLane>>;
    /// Called once by the window: from now on `layout` applies instead of `NO_DESKTOP`.
    fn attach_layout(&mut self) -> Arc<Mutex<LayoutState>>;
    /// Spec 016: lets the window answer a stdin `cancel` while a task holds the engine.
    fn cancel_registry(&self) -> Arc<CancelRegistry>;
    /// Spec 014: a read-only command of the inspector (never an evidence entry).
    fn execute_observe(&mut self, command: Command) -> Result<Value, CommandError>;
    /// A command of the person (layout `source:"user"`).
    fn execute_user(&mut self, command: Command) -> Result<Value, CommandError>;
    /// Spec 016: OSR paint rate of a space; `false` for an unknown space.
    fn set_frame_rate(&self, space: &str, fps: i32) -> bool;
    /// Spec 056: spaces open in other engines, which count for the limit of spaces (popups
    /// included).
    fn set_other_spaces(&mut self, count: usize);
}

/// The host the window drives.
pub type WindowHost = HostEngine<Box<dyn WindowEngine>>;

/// Every method is forwarded, the ones with a default included: a missing one would
/// silently answer for the engine.
impl BrowserEngine for Box<dyn WindowEngine> {
    fn tick(&mut self) {
        (**self).tick()
    }
    fn execute(&mut self, command: Command) -> Result<Value, CommandError> {
        (**self).execute(command)
    }
    fn execute_from(
        &mut self,
        command: Command,
        source: ActivitySource,
    ) -> Result<Value, CommandError> {
        (**self).execute_from(command, source)
    }
    fn execute_tagged(
        &mut self,
        command: Command,
        source: ActivitySource,
        client: Option<&ClientTag>,
    ) -> Result<Value, CommandError> {
        (**self).execute_tagged(command, source, client)
    }
    fn observe_status(&mut self, space: &str) -> Result<Value, CommandError> {
        (**self).observe_status(space)
    }
    fn sync_sample(&mut self, space: &str, scroll: bool) -> Result<SyncSample, CommandError> {
        (**self).sync_sample(space, scroll)
    }
    fn scroll_follow(&mut self, apply: &ScrollApply) -> Result<ScrollFollow, CommandError> {
        (**self).scroll_follow(apply)
    }
    fn record_handoff_event(&mut self, space: &str, event: Value) {
        (**self).record_handoff_event(space, event)
    }
    fn handoff_lease(&mut self, space: &str) -> Option<String> {
        (**self).handoff_lease(space)
    }
    fn try_park(
        &mut self,
        command: &Command,
        source: ActivitySource,
        client: Option<&ClientTag>,
    ) -> Option<Result<u64, CommandError>> {
        (**self).try_park(command, source, client)
    }
    fn poll_parked(&mut self, id: u64) -> Option<Result<Value, CommandError>> {
        (**self).poll_parked(id)
    }
    fn drop_parked(&mut self) -> Vec<(u64, CommandError)> {
        (**self).drop_parked()
    }
    fn browser_available(&self) -> bool {
        (**self).browser_available()
    }
    fn admits(&self, command: &Command) -> Result<(), CommandError> {
        (**self).admits(command)
    }
    fn runs_apart(&self, command: &Command) -> bool {
        (**self).runs_apart(command)
    }
    fn close_all(&mut self) {
        (**self).close_all()
    }
    fn closing_done(&self) -> bool {
        (**self).closing_done()
    }
}

/// The engine's message loop, pumped by the window. Plain functions: the window also pumps
/// while a command task holds the engine.
#[derive(Clone, Copy)]
pub struct Pump {
    pub once: fn(),
    /// Installs what the engine calls, from any thread, when it wants a pump after a delay.
    pub set_waker: fn(Box<dyn Fn(Duration) + Send + Sync>),
}

/// Command sources of the window (stdin always and, since spec 009, the daemon socket unless
/// it is disabled or busy) and the pump of its engine (`None` = nothing to pump).
pub struct WindowInputs {
    pub stdin: mpsc::Receiver<Vec<u8>>,
    pub socket: Option<mpsc::Receiver<SocketRequest>>,
    pub pump: Option<Pump>,
}

pub type WindowRunner = fn(WindowHost, WindowInputs) -> Result<(), String>;

/// Stdin lines, read on their own thread. The channel closes on EOF.
pub fn read_stdin() -> mpsc::Receiver<Vec<u8>> {
    let (tx, rx) = mpsc::sync_channel(32);
    std::thread::spawn(move || {
        let stdin = std::io::stdin();
        let mut input = stdin.lock();
        loop {
            match read_request(&mut input) {
                Ok(Some(line)) => {
                    if tx.send(line).is_err() {
                        break;
                    }
                }
                Ok(None) => break,
                Err(e) => {
                    tracing::warn!(error = %e, "stdin reader failed");
                    break;
                }
            }
        }
    });
    rx
}

/// Socket of the desktop window (spec 009) and the `capabilities.window` fact. Never fatal:
/// a busy or invalid endpoint leaves the window stdin-only with a warning.
pub struct WindowSocket {
    path: Option<PathBuf>,
    status: &'static str,
    error: Option<String>,
    listener: Option<crate::transport::PlatformListener>,
    file: Option<crate::transport::SocketFile>,
}

/// The running listener; dropping the socket file is what frees the endpoint.
pub struct WindowListener {
    handle: Option<ListenerHandle>,
    file: Option<crate::transport::SocketFile>,
}

impl WindowListener {
    /// Stops accepting and removes the socket file.
    pub fn stop(self) {
        if let Some(handle) = self.handle {
            handle.stop();
        }
        drop(self.file);
    }
}

impl WindowSocket {
    /// `None` = the window serves no socket.
    pub fn bind(path: Option<&Path>) -> Self {
        let Some(path) = path else {
            return Self {
                path: None,
                status: "disabled",
                error: None,
                listener: None,
                file: None,
            };
        };
        match crate::transport::bind_socket_recovering_stale(path) {
            Ok((listener, file, recovered)) => {
                if recovered {
                    tracing::warn!(socket = %path.display(), "removed a stale socket left by a previous process");
                }
                tracing::info!(socket = %path.display(), "desktop window serving over the socket");
                Self {
                    path: Some(path.to_path_buf()),
                    status: "listening",
                    error: None,
                    listener: Some(listener),
                    file: Some(file),
                }
            }
            Err(error) => {
                let status = if error.starts_with("SOCKET_BUSY") {
                    "busy"
                } else {
                    "error"
                };
                tracing::warn!(
                    socket = %path.display(),
                    error = %error,
                    "desktop window socket unavailable; the window stays stdin-only (another `nautaz serve` or window owns it? use --socket <path> or --no-socket)"
                );
                Self {
                    path: Some(path.to_path_buf()),
                    status,
                    error: Some(error),
                    listener: None,
                    file: None,
                }
            }
        }
    }

    pub fn fact(&self) -> Value {
        json!({
            "present": true,
            "control": if self.listener.is_some() { "socket+stdin" } else { "stdin" },
            "socket": {
                "path": self.path.as_ref().map(|p| p.display().to_string()),
                "status": self.status,
                "error": self.error,
            },
        })
    }

    /// Starts answering; the receiver is `None` without a socket.
    pub fn listen(
        self,
        cancel: Arc<CancelRegistry>,
    ) -> (WindowListener, Option<mpsc::Receiver<SocketRequest>>) {
        let (handle, requests) = match self.listener {
            Some(listener) => {
                let (handle, requests) = spawn_listener(listener, cancel);
                (Some(handle), Some(requests))
            }
            None => (None, None),
        };
        (
            WindowListener {
                handle,
                file: self.file,
            },
            requests,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::no_engine::NoEngine;

    /// Overrides every method that has a default, so a forward that is missing shows.
    struct Loud(NoEngine);

    impl BrowserEngine for Loud {
        fn tick(&mut self) {}
        fn execute(&mut self, _: Command) -> Result<Value, CommandError> {
            Ok(json!("execute"))
        }
        fn execute_from(&mut self, _: Command, _: ActivitySource) -> Result<Value, CommandError> {
            Ok(json!("execute_from"))
        }
        fn execute_tagged(
            &mut self,
            _: Command,
            _: ActivitySource,
            _: Option<&ClientTag>,
        ) -> Result<Value, CommandError> {
            Ok(json!("execute_tagged"))
        }
        fn observe_status(&mut self, _: &str) -> Result<Value, CommandError> {
            Ok(json!("observe_status"))
        }
        fn sync_sample(&mut self, _: &str, _: bool) -> Result<SyncSample, CommandError> {
            Err(CommandError::new("LOUD", "sync_sample"))
        }
        fn scroll_follow(&mut self, _: &ScrollApply) -> Result<ScrollFollow, CommandError> {
            Err(CommandError::new("LOUD", "scroll_follow"))
        }
        fn record_handoff_event(&mut self, _: &str, _: Value) {
            self.0.close_all();
        }
        fn handoff_lease(&mut self, _: &str) -> Option<String> {
            Some("lease".into())
        }
        fn try_park(
            &mut self,
            _: &Command,
            _: ActivitySource,
            _: Option<&ClientTag>,
        ) -> Option<Result<u64, CommandError>> {
            Some(Ok(7))
        }
        fn poll_parked(&mut self, _: u64) -> Option<Result<Value, CommandError>> {
            Some(Ok(json!("poll_parked")))
        }
        fn drop_parked(&mut self) -> Vec<(u64, CommandError)> {
            vec![(7, CommandError::new("LOUD", "drop_parked"))]
        }
        fn browser_available(&self) -> bool {
            false
        }
        fn admits(&self, _: &Command) -> Result<(), CommandError> {
            Err(CommandError::new("LOUD", "admits"))
        }
        fn runs_apart(&self, _: &Command) -> bool {
            true
        }
        fn close_all(&mut self) {}
        fn closing_done(&self) -> bool {
            self.0.closing_done()
        }
    }

    impl WindowEngine for Loud {
        fn surfaces(&self) -> Vec<SharedSurface> {
            self.0.surfaces()
        }
        fn app_memory(&self) -> AppMemory {
            self.0.app_memory()
        }
        fn canopy_active(&self, space: &str) -> Vec<CanopyTool> {
            self.0.canopy_active(space)
        }
        fn input_lane(&self, space: &str) -> Option<Rc<dyn InputLane>> {
            self.0.input_lane(space)
        }
        fn attach_layout(&mut self) -> Arc<Mutex<LayoutState>> {
            self.0.attach_layout()
        }
        fn cancel_registry(&self) -> Arc<CancelRegistry> {
            self.0.cancel_registry()
        }
        fn execute_observe(&mut self, command: Command) -> Result<Value, CommandError> {
            self.0.execute_observe(command)
        }
        fn execute_user(&mut self, command: Command) -> Result<Value, CommandError> {
            self.0.execute_user(command)
        }
        fn set_frame_rate(&self, space: &str, fps: i32) -> bool {
            self.0.set_frame_rate(space, fps)
        }
        fn set_other_spaces(&mut self, count: usize) {
            self.0.set_other_spaces(count);
        }
    }

    #[test]
    fn m17_the_boxed_engine_forwards_every_method_with_a_default() {
        let loud = Loud(NoEngine::new(Arc::new(CancelRegistry::new())));
        let mut engine: Box<dyn WindowEngine> = Box::new(loud);
        // Through the trait on the box itself, as `HostEngine` calls it.
        fn check(engine: &mut impl BrowserEngine) {
            let source = ActivitySource::Socket;
            assert_eq!(engine.execute(Command::List).unwrap(), "execute");
            assert_eq!(
                engine.execute_from(Command::List, source).unwrap(),
                "execute_from"
            );
            assert_eq!(
                engine.execute_tagged(Command::List, source, None).unwrap(),
                "execute_tagged"
            );
            assert_eq!(engine.observe_status("s").unwrap(), "observe_status");
            assert_eq!(
                engine.sync_sample("s", true).unwrap_err().message,
                "sync_sample"
            );
            assert_eq!(engine.handoff_lease("s").unwrap(), "lease");
            assert_eq!(
                engine
                    .try_park(&Command::List, source, None)
                    .unwrap()
                    .unwrap(),
                7
            );
            assert_eq!(engine.poll_parked(7).unwrap().unwrap(), "poll_parked");
            assert_eq!(engine.drop_parked().len(), 1);
            assert!(!engine.browser_available());
            assert_eq!(engine.admits(&Command::List).unwrap_err().message, "admits");
            assert!(engine.runs_apart(&Command::List));
            assert!(!engine.closing_done());
            engine.record_handoff_event("s", Value::Null);
            assert!(engine.closing_done());
        }
        check(&mut engine);
    }

    #[test]
    fn m17_only_page_local_input_may_use_a_lane() {
        let command = |value: Value| serde_json::from_value::<Command>(value).unwrap();
        assert!(lane_accepts(&command(
            json!({"method": "click", "params": {"space": "s", "x": 1, "y": 1}})
        )));
        assert!(!lane_accepts(&command(
            json!({"method": "type", "params": {"space": "s", "text": "a"}})
        )));
        assert!(!lane_accepts(&Command::Shutdown));
    }
}
