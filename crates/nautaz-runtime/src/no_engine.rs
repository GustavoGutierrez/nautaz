//! Spec 057: Nautaz without any browser engine. [`NoEngine`] is the engine port with
//! nothing behind it: [`HostEngine`] keeps answering what is host state (output folders,
//! connections, QA profiles, presets) and everything that needs a page is refused with
//! `ENGINE_NOT_INSTALLED` before any side effect. [`run_serve`] is `nautaz serve` on top and
//! [`run_window`] the desktop window.

use crate::cancel::{CancelRegistry, cancel_result};
use crate::diagnostic::diagnostic;
use crate::engine::BrowserEngine;
use crate::host::HostEngine;
use crate::options::ServeOptions;
use crate::window::{InputLane, SharedSurface, WindowEngine};
use nautaz_protocol::{
    AppMemory, CanopyTool, Command, CommandError, LayoutAction, LayoutSource, LayoutState,
    engine_not_installed, layout_capabilities, layout_result, needs_engine, parse_layout_request,
};
use serde_json::{Value, json};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

/// Spec 057 (N04): `capabilities.commands` without an engine, host commands included.
fn available_commands() -> Vec<&'static str> {
    let mut commands = vec![
        "capabilities",
        "space.list",
        "cancel",
        "layout",
        "artifacts",
        "connections",
        "profiles",
        "group",
        "shutdown",
    ];
    if cfg!(feature = "crux") {
        commands.push("crux");
    }
    commands
}

pub struct NoEngine {
    cancel: Arc<CancelRegistry>,
    closing: bool,
    /// Set by the desktop window; it stays an empty mosaic.
    layout: Option<Arc<Mutex<LayoutState>>>,
}

impl NoEngine {
    pub fn new(cancel: Arc<CancelRegistry>) -> Self {
        Self {
            cancel,
            closing: false,
            layout: None,
        }
    }
}

impl BrowserEngine for NoEngine {
    fn tick(&mut self) {}

    fn execute(&mut self, command: Command) -> Result<Value, CommandError> {
        command.validate()?;
        if needs_engine(&command) {
            return Err(engine_not_installed());
        }
        match command {
            Command::Capabilities => {
                let mut capabilities = diagnostic(Command::Capabilities)?;
                capabilities["engines"] = json!([]);
                capabilities["commands"] = json!(available_commands());
                if self.layout.is_some() {
                    capabilities["layout"] = layout_capabilities(true);
                }
                Ok(capabilities)
            }
            Command::List => Ok(json!([])),
            Command::Cancel { space, reason } => Ok(cancel_result(&self.cancel, space, reason)),
            Command::Shutdown => {
                self.close_all();
                Ok(json!({"shuttingDown": true}))
            }
            Command::Layout {
                action,
                space,
                fit_viewport,
                ..
            } if self.layout.is_some() => {
                let action = parse_layout_request(&action, space.as_deref(), fit_viewport)?;
                let layout = self.layout.as_ref().expect("checked above");
                let mut state = layout.lock().unwrap();
                match action {
                    LayoutAction::Status => Ok(state.status()),
                    LayoutAction::Maximize { .. } => Err("Unknown space".into()),
                    LayoutAction::Restore => {
                        let outcome = state.restore(LayoutSource::Agent, |_| None);
                        Ok(layout_result(&state, &outcome))
                    }
                }
            }
            // CrUX and the no-op `layout`: same answers as the protocol-only process.
            other => diagnostic(other),
        }
    }

    fn browser_available(&self) -> bool {
        false
    }

    fn close_all(&mut self) {
        self.closing = true;
    }

    fn closing_done(&self) -> bool {
        self.closing
    }
}

impl WindowEngine for NoEngine {
    fn surfaces(&self) -> Vec<SharedSurface> {
        Vec::new()
    }
    fn app_memory(&self) -> AppMemory {
        AppMemory::unsupported()
    }
    fn canopy_active(&self, _: &str) -> Vec<CanopyTool> {
        Vec::new()
    }
    fn input_lane(&self, _: &str) -> Option<Rc<dyn InputLane>> {
        None
    }
    fn attach_layout(&mut self) -> Arc<Mutex<LayoutState>> {
        self.layout.get_or_insert_default().clone()
    }
    fn cancel_registry(&self) -> Arc<CancelRegistry> {
        self.cancel.clone()
    }
    fn execute_observe(&mut self, command: Command) -> Result<Value, CommandError> {
        self.execute(command)
    }
    fn execute_user(&mut self, command: Command) -> Result<Value, CommandError> {
        self.execute(command)
    }
    fn set_frame_rate(&self, _: &str, _: i32) -> bool {
        false
    }
    fn set_other_spaces(&mut self, _: usize) {}
}

/// Options of `serve` that configure a browser; accepted and named in a warning, so the
/// same command line works with and without an engine.
fn ignored_options(options: &ServeOptions) -> Vec<&'static str> {
    [
        ("--profile", options.profile.is_some()),
        ("--cookie-source", options.cookie_source.is_some()),
        ("--allow-evaluate", options.allow_evaluate),
    ]
    .into_iter()
    .filter_map(|(flag, given)| given.then_some(flag))
    .collect()
}

/// `nautaz serve` in a build without an engine: the same socket, daemon loop and orderly
/// close as with one. Needs no display and opens no network connection.
#[cfg(any(unix, windows))]
pub fn run_serve(options: ServeOptions) -> Result<(), String> {
    let ignored = ignored_options(&options);
    if !ignored.is_empty() {
        tracing::warn!(options = ?ignored, "ignored: no browser engine is installed in this build");
    }
    // Before the socket exists, so a signal never leaves it behind.
    crate::signals::install_termination_handlers();
    let (listener, socket_file) = crate::transport::bind_socket(&options.socket)?;
    let cancel = Arc::new(CancelRegistry::new());
    let engine: Box<dyn WindowEngine> = Box::new(NoEngine::new(cancel.clone()));
    let host = host(
        crate::router::wrap(engine, None, cancel.clone()),
        cancel.clone(),
        options.uploads_dir,
        options.artifact_dirs.into_iter().collect(),
        json!({"present": false, "control": "socket"}),
    )?;
    tracing::info!(socket = %options.socket.display(), "serving without a browser engine");
    crate::daemon::serve(host, listener, cancel, || {});
    drop(socket_file);
    Ok(())
}

/// Spec 057 (N01): the desktop window with no engine: same socket, stdin and orderly close as
/// with one. Creates no profile, opens no network connection and changes no configuration.
#[cfg(any(unix, windows))]
pub fn run_window(
    window: crate::window::WindowRunner,
    socket: Option<&std::path::Path>,
) -> Result<(), String> {
    use crate::options::path_arg;
    use crate::window::{WindowInputs, WindowSocket, read_stdin};

    let display = crate::display::resolve(std::env::args().any(|a| a == "--headless"), true)?;
    let uploads = path_arg("--uploads-dir")?;
    let mut dirs = std::collections::BTreeMap::new();
    for kind in nautaz_protocol::ArtifactKind::ALL {
        if let Some(dir) = path_arg(kind.flag())? {
            dirs.insert(kind, dir);
        }
    }
    crate::signals::install_termination_handlers();
    let cancel = Arc::new(CancelRegistry::new());
    let socket = WindowSocket::bind(socket);
    let engine: Box<dyn WindowEngine> = Box::new(NoEngine::new(cancel.clone()));
    let engine = crate::router::wrap(engine, None, cancel.clone());
    let host = host(engine, cancel.clone(), uploads, dirs, socket.fact())?
        .with_fact("display", display.to_json());
    let (listener, requests) = socket.listen(cancel);
    let result = window(
        host,
        WindowInputs {
            stdin: read_stdin(),
            socket: requests,
            pump: None,
        },
    );
    listener.stop();
    result
}

/// The host of both modes: output folders, quotas, uploads and the `window` fact.
#[cfg(any(unix, windows))]
fn host<E: BrowserEngine>(
    engine: E,
    cancel: Arc<CancelRegistry>,
    uploads: Option<std::path::PathBuf>,
    dirs: std::collections::BTreeMap<nautaz_protocol::ArtifactKind, std::path::PathBuf>,
    window: Value,
) -> Result<HostEngine<E>, String> {
    use crate::retention::{QuotaPolicy, artifacts_dir, create_private_dir};

    let quotas = QuotaPolicy::from_env()?;
    if let Some(uploads) = uploads {
        // `artifacts setReportBrand {logoRoot:"uploads"}` reads logos from it.
        crate::report_brands::set_uploads_dir(uploads);
    }
    if let Some(warning) = crate::artifact_dirs::init(dirs, None) {
        tracing::warn!(%warning, "artifacts settings");
    }
    let artifacts = artifacts_dir();
    if let Err(error) = create_private_dir(&artifacts) {
        tracing::warn!(dir = %artifacts.display(), error = %error, "cannot create artifacts dir");
    }
    Ok(HostEngine::new(engine, quotas, artifacts)
        .with_cancel(cancel)
        .with_live_dirs()
        .with_saved_presets()
        .with_saved_stops()
        .with_fact("window", window))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::retention::QuotaPolicy;
    use nautaz_protocol::{ActivitySource, ClientTag};
    use std::path::PathBuf;

    struct Temp(PathBuf);
    impl Temp {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!("nautaz-057-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn host(temp: &Temp) -> HostEngine<NoEngine> {
        let quotas = QuotaPolicy {
            artifacts: 0,
            recordings: 0,
            evidence: 0,
            har: 0,
            traces: 0,
            heap: 0,
        };
        HostEngine::new(
            NoEngine::new(Arc::new(CancelRegistry::new())),
            quotas,
            temp.0.join("artifacts"),
        )
        .with_qa_store(crate::qa_profiles::QaStore::new(temp.0.join("qa")))
        .with_fact("window", json!({"present": false, "control": "socket"}))
    }

    fn command(value: Value) -> Command {
        serde_json::from_value(value).unwrap()
    }

    fn code(result: Result<Value, CommandError>) -> String {
        result.unwrap_err().code
    }

    #[test]
    fn n01_list_is_empty_and_shutdown_closes() {
        let temp = Temp::new();
        let mut host = host(&temp);
        assert_eq!(host.execute(Command::List).unwrap(), json!([]));
        assert!(!host.closing_done());
        assert_eq!(
            host.execute(Command::Shutdown).unwrap(),
            json!({"shuttingDown": true})
        );
        assert!(host.closing_done());
    }

    #[test]
    fn n01_close_all_is_enough_to_stop_on_a_signal() {
        let temp = Temp::new();
        let mut host = host(&temp);
        host.close_all();
        host.tick();
        assert!(host.closing_done());
    }

    #[test]
    fn n04_capabilities_say_no_engine_and_which_commands_work() {
        let temp = Temp::new();
        let caps = host(&temp).execute(Command::Capabilities).unwrap();
        assert_eq!(caps["engine"], "none");
        assert_eq!(caps["browserAvailable"], false);
        assert_eq!(caps["engines"], json!([]));
        assert_eq!(caps["window"]["present"], false);
        let mut listed: Vec<&str> = caps["commands"]
            .as_array()
            .unwrap()
            .iter()
            .map(|name| name.as_str().unwrap())
            .collect();
        listed.sort_unstable();
        let mut expected = vec![
            "artifacts",
            "cancel",
            "capabilities",
            "connections",
            "group",
            "layout",
            "profiles",
            "shutdown",
            "space.list",
        ];
        if cfg!(feature = "crux") {
            expected.push("crux");
        }
        expected.sort_unstable();
        assert_eq!(listed, expected);
    }

    #[test]
    fn n04_host_commands_keep_working() {
        let temp = Temp::new();
        let mut host = host(&temp);
        for (request, key) in [
            (
                json!({"method": "connections", "params": {"action": "list"}}),
                "connections",
            ),
            (
                json!({"method": "group", "params": {"action": "presets"}}),
                "presets",
            ),
            (
                json!({"method": "profiles", "params": {"action": "create", "name": "qa"}}),
                "created",
            ),
            (
                json!({"method": "profiles", "params": {"action": "list"}}),
                "profiles",
            ),
        ] {
            let result = host.execute(command(request.clone())).unwrap();
            assert!(!result[key].is_null(), "{request} -> {result}");
        }
        let layout = host
            .execute(command(
                json!({"method": "layout", "params": {"action": "status"}}),
            ))
            .unwrap();
        assert_eq!(layout["desktop"], false);
        host.execute(command(json!({"method": "cancel", "params": {}})))
            .unwrap();
    }

    #[test]
    fn n01_the_window_layout_is_an_empty_mosaic() {
        let mut engine = NoEngine::new(Arc::new(CancelRegistry::new()));
        engine.attach_layout();
        let mut layout =
            |params: Value| engine.execute(command(json!({"method": "layout", "params": params})));
        assert_eq!(
            layout(json!({"action": "status"})).unwrap()["desktop"],
            true
        );
        assert_eq!(
            layout(json!({"action": "restore"})).unwrap()["changed"],
            false
        );
        assert!(layout(json!({"action": "maximize", "space": "s"})).is_err());
        assert_eq!(
            engine.execute(Command::Capabilities).unwrap()["layout"]["desktop"],
            true
        );
        assert!(engine.surfaces().is_empty());
        assert!(engine.input_lane("s").is_none());
        assert!(!engine.set_frame_rate("s", 30));
    }

    #[test]
    fn n04_what_needs_a_page_is_refused_whatever_the_host_would_do_first() {
        let temp = Temp::new();
        let mut host = host(&temp);
        for request in [
            json!({"method": "space.create", "params": {}}),
            // The host opens the profile, decides the name or checks the quota first.
            json!({"method": "space.create", "params": {"profile": "qa"}}),
            json!({"method": "space.create", "params": {"name": "shop", "reuse": true}}),
            json!({"method": "status", "params": {"space": "s"}}),
            json!({"method": "status", "params": {"space": "@shop"}}),
            json!({"method": "screenshot", "params": {"space": "s"}}),
            json!({"method": "activity", "params": {"space": "s"}}),
            json!({"method": "handoff", "params": {"space": "s", "action": "request", "reason": "x", "allowHeadless": true}}),
            json!({"method": "wait", "params": {"space": "s", "condition": {"kind": "handoff"}}}),
            json!({"method": "group", "params": {"action": "create", "presets": ["mobile", "desktop"]}}),
        ] {
            assert_eq!(
                code(host.execute(command(request.clone()))),
                "ENGINE_NOT_INSTALLED",
                "{request}"
            );
        }
        // Nothing was opened, claimed or written.
        assert_eq!(host.execute(Command::List).unwrap(), json!([]));
        assert!(!temp.0.join("qa").exists());
        assert!(!temp.0.join("artifacts").exists());
        // A malformed request is still told so.
        assert_eq!(
            code(host.execute(command(
                json!({"method": "space.create", "params": {"name": "Not A Name"}})
            ))),
            "INVALID_ARGUMENT"
        );
    }

    #[test]
    fn n04_a_handoff_wait_is_answered_not_parked() {
        let temp = Temp::new();
        let mut host = host(&temp);
        for space in ["s", "@shop"] {
            let wait = command(
                json!({"method": "wait", "params": {"space": space, "condition": {"kind": "handoff"}}}),
            );
            let parked = host.try_park(&wait, ActivitySource::Socket, None);
            assert_eq!(parked.unwrap().unwrap_err().code, "ENGINE_NOT_INSTALLED");
        }
    }

    #[test]
    fn n06_a_refused_client_is_still_a_known_connection() {
        let temp = Temp::new();
        let mut host = host(&temp);
        let tag = ClientTag {
            id: "mcp-1".into(),
            kind: "mcp".into(),
            name: Some("claude-code".into()),
            version: None,
        };
        let create = command(json!({"method": "space.create", "params": {}}));
        assert_eq!(
            code(host.execute_tagged(create.clone(), ActivitySource::Socket, Some(&tag))),
            "ENGINE_NOT_INSTALLED"
        );
        let list = host
            .execute(command(
                json!({"method": "connections", "params": {"action": "list"}}),
            ))
            .unwrap();
        assert_eq!(list["connections"][0]["id"], "mcp-1", "{list}");
        // A revoked connection keeps its own error.
        host.execute(command(
            json!({"method": "connections", "params": {"action": "revoke", "connection": "mcp-1"}}),
        ))
        .unwrap();
        assert_eq!(
            code(host.execute_tagged(create, ActivitySource::Socket, Some(&tag))),
            "CONNECTION_REVOKED"
        );
    }
}
