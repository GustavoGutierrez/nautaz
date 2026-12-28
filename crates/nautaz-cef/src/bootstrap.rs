//! CEF bootstrap, profile selection and transport/desktop mode wiring.
//!
//! Spec 034: one path for every platform. Windows reaches it from `nautaz.dll` with the
//! bootstrap's sandbox info; macOS loads the framework first and, in the helper apps, starts
//! the macOS sandbox. The macOS desktop window is still pending (winit and CEF must share the
//! `NSApplication`); services (`serve`, `--service`) run there.

use crate::engine::{Engine, FileRoots};
use cef::{
    App, BrowserProcessHandler, CefString, CommandLine, ImplApp, ImplBrowserProcessHandler,
    ImplCommandLine, RenderProcessHandler, Settings, WrapApp, WrapBrowserProcessHandler, api_hash,
    execute_process, initialize, rc::Rc as _, shutdown, sys, wrap_app,
    wrap_browser_process_handler,
};
use nautaz_runtime::cancel::CancelRegistry;
use nautaz_runtime::host::HostEngine;
use nautaz_runtime::options::path_arg;
use nautaz_runtime::profile::{ENV_PROFILE, ProfileGuard, select_profile};
use nautaz_runtime::retention::{QuotaPolicy, artifacts_dir, create_private_dir};
use nautaz_runtime::window::{WindowEngine, WindowInputs, WindowRunner, WindowSocket};
use nautaz_runtime::{ServeOptions, bind_socket, serve, service};
use serde::Serialize;
use std::{
    ffi::c_void,
    io::{self, Write},
    sync::{
        Arc,
        atomic::{AtomicPtr, Ordering},
    },
};

/// Spec 028: Windows `sandbox_info` handed over by CEF's `bootstrap.exe`/`bootstrapc.exe`
/// through `RunWinMain`/`RunConsoleMain`; `execute_process`/`initialize` receive it. Never set
/// on Linux/macOS, where it stays null as before.
static SANDBOX_INFO: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());

/// Spec 028: stores the bootstrap's sandbox info (Windows) before `run*` is called.
pub fn set_sandbox_info(info: *mut c_void) {
    SANDBOX_INFO.store(info, Ordering::Release);
}

fn sandbox_info() -> *mut c_void {
    SANDBOX_INFO.load(Ordering::Acquire)
}

/// CEF version this build was compiled against: (major, minor, patch).
pub const CEF_VERSION: (i32, i32, i32) = (
    sys::CEF_VERSION_MAJOR,
    sys::CEF_VERSION_MINOR,
    sys::CEF_VERSION_PATCH,
);

/// What this build of Chromium is, for `status`, reports and `capabilities.engines[]`. The
/// build id is the installed one when the engine runs from its own package (spec 055).
pub fn engine_identity() -> nautaz_protocol::EngineIdentity {
    let full = std::str::from_utf8(sys::CEF_VERSION)
        .unwrap_or_default()
        .trim_end_matches('\0');
    let version = full.rsplit("chromium-").next().unwrap_or(full).to_owned();
    nautaz_protocol::EngineIdentity {
        name: nautaz_protocol::EngineName::Chromium,
        build: nautaz_runtime::router::embedded_build()
            .unwrap_or_else(|| format!("cef-{}", full.split('+').next().unwrap_or(full))),
        version,
    }
}

#[derive(Debug, Clone)]
enum RunMode {
    Stdin,
    Serve(std::path::PathBuf),
}

wrap_browser_process_handler! {
    // Spec 010: CEF tells the host when to pump next (external message pump).
    struct PumpHandler;
    impl BrowserProcessHandler {
        fn on_schedule_message_pump_work(&self, delay_ms: i64) {
            crate::pump::schedule(delay_ms);
        }
    }
}

wrap_app! {
    // F43: appends the display-mode switches to the browser process command line;
    // Chromium propagates them to the GPU/renderer/zygote helpers.
    struct HostApp {
        switches: Vec<(String, String)>,
        pump: BrowserProcessHandler,
    }
    impl App {
        fn browser_process_handler(&self) -> Option<BrowserProcessHandler> {
            Some(self.pump.clone())
        }
        fn on_before_command_line_processing(
            &self,
            process_type: Option<&CefString>,
            command_line: Option<&mut CommandLine>,
        ) {
            let browser = process_type
                .map(|value| value.to_string().is_empty())
                .unwrap_or(true);
            let Some(command_line) = command_line else { return };
            if !browser {
                return;
            }
            // Spec 008: Nautaz's own `--headless` flag is in argv, but Chromium reads it as
            // its headless mode (`headless::IsHeadlessMode()`), which swaps the
            // PrintViewManager used by `PrintToPDF` for HeadlessPrintManager ("PrintToPDF was
            // not handled"). Nautaz headless is the ozone switches below, not that mode.
            command_line.remove_switch(Some(&CefString::from("headless")));
            for (name, value) in &self.switches {
                command_line.append_switch_with_value(
                    Some(&CefString::from(name.as_str())),
                    Some(&CefString::from(value.as_str())),
                );
            }
        }
    }
}

wrap_app! {
    // Spec 011: App of the Chromium subprocesses (zygote, renderers, utilities). Only the
    // renderer handler is set: it publishes the renderer's child id for memory attribution.
    struct SubprocessApp {
        renderer: RenderProcessHandler,
    }
    impl App {
        fn render_process_handler(&self) -> Option<RenderProcessHandler> {
            Some(self.renderer.clone())
        }
    }
}

pub fn run() -> Result<(), String> {
    run_with(RunMode::Stdin, None, None, None, flag("--headless"))
}

/// Desktop window. `socket` is the endpoint it also serves (spec 009); `None` = stdin only.
pub fn run_with_desktop(
    desktop: WindowRunner,
    socket: Option<std::path::PathBuf>,
) -> Result<(), String> {
    run_with(
        RunMode::Stdin,
        None,
        None,
        Some((desktop, socket)),
        flag("--headless"),
    )
}

fn flag(name: &str) -> bool {
    std::env::args().skip(1).any(|arg| arg == name)
}

pub fn run_serve(options: ServeOptions) -> Result<(), String> {
    let files = (options.downloads_dir, options.uploads_dir);
    run_with(
        RunMode::Serve(options.socket),
        options.profile,
        Some(files),
        None,
        options.headless,
    )
}

fn run_with(
    mode: RunMode,
    cli_profile_override: Option<std::path::PathBuf>,
    cli_files: Option<(Option<std::path::PathBuf>, Option<std::path::PathBuf>)>,
    desktop: Option<(WindowRunner, Option<std::path::PathBuf>)>,
    headless_flag: bool,
) -> Result<(), String> {
    {
        // No insecure example flags: no remote-debugging port, no --no-sandbox,
        // no ignore-certificate-errors, no disable-web-security.
        if std::env::args().any(|a| a == "--no-sandbox") {
            return Err("Sandbox may not be disabled".into());
        }
        // Spec 034: on macOS nothing of CEF exists until the framework is loaded (helpers
        // start the macOS sandbox just before).
        #[cfg(target_os = "macos")]
        crate::mac::load_framework()?;
        let _ = api_hash(sys::CEF_API_VERSION_LAST, 0);
        let args = cef::args::Args::new();
        let mut subprocess = SubprocessApp::new(crate::memory::RendererMarker::new());
        let exit = execute_process(
            Some(args.as_main_args()),
            Some(&mut subprocess),
            sandbox_info().cast(),
        );
        if exit >= 0 {
            std::process::exit(exit)
        }
        let desktop_ui = desktop.is_some() && !flag("--service");
        #[cfg(target_os = "macos")]
        if desktop_ui {
            return Err(
                "UNSUPPORTED_PLATFORM: the Nautaz desktop window is not enabled on macOS yet \
(winit and CEF must share the NSApplication, spec 034). The browser engine runs as a service: \
use `nautaz serve` or `--service`."
                    .into(),
            );
        }
        let resolution = nautaz_runtime::display::resolve(headless_flag, desktop_ui)?;
        let quotas = QuotaPolicy::from_env()?;
        tracing::info!(
            mode = resolution.mode.as_str(),
            source = resolution.source,
            reason = %resolution.reason,
            "display mode"
        );
        let cli_profile = match cli_profile_override {
            Some(path) => Some(path),
            None => profile_arg()?,
        };
        let env_profile = std::env::var_os(ENV_PROFILE);
        let nonce = uuid::Uuid::new_v4().to_string();
        let selection = select_profile(
            cli_profile.as_deref(),
            env_profile.as_deref(),
            std::process::id(),
            &nonce,
        )
        .map_err(|error| error.to_string())?;
        let profile = ProfileGuard::acquire(selection).map_err(|error| error.to_string())?;
        let profile_info = profile.info();
        tracing::info!(
            mode = ?mode,
            profile = %profile.path().display(),
            "cef host starting"
        );
        let socket_path = match &mode {
            RunMode::Serve(path) => Some(path.clone()),
            RunMode::Stdin => None,
        };
        let (listener, socket_file) = if let Some(path) = socket_path.as_deref() {
            let (listener, socket_file) = bind_socket(path)?;
            tracing::info!(socket = %path.display(), "serving over Unix socket");
            (Some(listener), Some(socket_file))
        } else {
            (None, None)
        };
        // Spec 009: the window also serves the daemon socket. Never fatal: a busy or
        // invalid endpoint leaves the window stdin-only with a warning.
        let window_socket = match &desktop {
            Some((_, path)) if desktop_ui => Some(WindowSocket::bind(path.as_deref())),
            _ => None,
        };
        // Spec 042-B: QA profiles are linked under this root (Chromium only accepts a
        // request-context folder inside it).
        nautaz_runtime::qa_profiles::set_browser_root(profile.path());
        let root_cache_path =
            CefString::from(profile.path().to_string_lossy().to_string().as_str());
        let settings = Settings {
            windowless_rendering_enabled: 1,
            external_message_pump: 1,
            no_sandbox: 0,
            root_cache_path,
            // Spec 051 (E01): V8 keeps the stack of uncaught exceptions for the renderer hook.
            uncaught_exception_stack_size: crate::renderer_errors::UNCAUGHT_STACK_SIZE,
            ..Default::default()
        };
        let switches = resolution
            .mode
            .chromium_switches()
            .iter()
            .map(|(name, value)| (name.to_string(), value.to_string()))
            .collect();
        let mut app = HostApp::new(switches, PumpHandler::new());
        // Spec 034: CEF needs an NSApplication that speaks CrAppControlProtocol.
        #[cfg(target_os = "macos")]
        crate::mac::prepare_application(true)?;
        if initialize(
            Some(args.as_main_args()),
            Some(&settings),
            Some(&mut app),
            sandbox_info().cast(),
        ) != 1
        {
            return Err(format!(
                "CEF initialize failed (display mode {}: {})",
                resolution.mode.as_str(),
                resolution.reason
            ));
        }
        // After CEF: replace Chromium's handlers so SIGTERM/SIGINT/SIGHUP close
        // spaces, helpers and the temporary profile in order (F47).
        nautaz_runtime::signals::install_termination_handlers();
        let cancel = Arc::new(CancelRegistry::new());
        let (downloads, uploads) = match cli_files {
            Some(files) => files,
            None => (path_arg("--downloads-dir")?, path_arg("--uploads-dir")?),
        };
        // Spec 019: per-kind output folders (`--recordings-dir`, `--screenshots-dir`,
        // `--pdf-dir`, `--evidence-dir`) over env, the saved setting and the base.
        let mut dir_flags = std::collections::BTreeMap::new();
        for kind in nautaz_protocol::ArtifactKind::ALL {
            if let Some(dir) = path_arg(kind.flag())? {
                dir_flags.insert(kind, dir);
            }
        }
        if let Some(warning) =
            nautaz_runtime::artifact_dirs::init(dir_flags, Some(profile.path().to_path_buf()))
        {
            tracing::warn!(%warning, "artifacts settings");
        }
        // Default artifacts dir (XDG data dir for installed bundles), private to the user.
        let artifacts = artifacts_dir();
        if let Err(error) = create_private_dir(&artifacts) {
            tracing::warn!(dir = %artifacts.display(), error = %error, "cannot create artifacts dir");
        }
        tracing::info!(dir = %artifacts.display(), "artifacts dir");
        // Spec 017: `--cookie-source <browser>[:<profile>]` (serve, stdin and window).
        let cookie_flag = match string_arg(nautaz_import::defaults::FLAG)? {
            Some(spec) => Some(
                nautaz_import::defaults::parse_source_spec(&spec, false)
                    .map_err(|error| error.to_string())?,
            ),
            None => None,
        };
        let mut engine = Engine::new(
            profile_info,
            cancel.clone(),
            FileRoots::resolve(downloads, uploads),
        );
        engine.set_cookie_source_flag(cookie_flag);
        // Spec 027: the process half of the evaluate double key (user command line or env).
        let allow_evaluate = nautaz_protocol::process_allows_evaluate(
            flag(nautaz_protocol::ALLOW_EVALUATE_FLAG),
            std::env::var(nautaz_protocol::ENV_ALLOW_EVALUATE)
                .ok()
                .as_deref(),
        );
        if allow_evaluate {
            tracing::warn!(
                "evaluate enabled for this process (--allow-evaluate); each space still needs policy evaluate:allow"
            );
        }
        // Spec 033 (R4): the third key of `world:"main"`, only on top of the evaluate switch.
        let main_world = nautaz_protocol::process_allows_evaluate(
            flag(nautaz_protocol::ALLOW_EVALUATE_MAIN_WORLD_FLAG),
            std::env::var(nautaz_protocol::ENV_ALLOW_EVALUATE_MAIN_WORLD)
                .ok()
                .as_deref(),
        );
        if main_world && !allow_evaluate {
            return Err(format!(
                "{} needs {} (or {}=1)",
                nautaz_protocol::ALLOW_EVALUATE_MAIN_WORLD_FLAG,
                nautaz_protocol::ALLOW_EVALUATE_FLAG,
                nautaz_protocol::ENV_ALLOW_EVALUATE
            ));
        }
        if main_world {
            tracing::warn!(
                "evaluate world main enabled for this process (--allow-evaluate-main-world); each space still needs policy evaluate:main"
            );
        }
        engine.set_evaluate_switches(nautaz_protocol::EvaluateSwitches {
            evaluate: allow_evaluate,
            main_world,
        });
        let host = |engine: Box<dyn WindowEngine>, window: serde_json::Value| {
            HostEngine::new(engine, quotas, artifacts.clone())
                .with_cancel(cancel.clone())
                .with_live_dirs()
                .with_saved_presets()
                .with_saved_stops()
                .with_fact("window", window)
                .with_fact("display", resolution.to_json())
                .with_fact(
                    "headlessNativeValidated",
                    serde_json::json!(cfg!(target_os = "linux")),
                )
        };
        let embedded = nautaz_runtime::router::Embedded {
            identity: engine_identity(),
            modes: if cfg!(all(feature = "desktop", not(target_os = "macos"))) {
                vec!["headless", "desktop"]
            } else {
                vec!["headless"]
            },
        };
        // Spec 056 (M02): the other engines of the machine, each space in its own process.
        let engine = nautaz_runtime::router::wrap(Box::new(engine), Some(embedded), cancel.clone());
        if let Some(listener) = listener {
            let window = serde_json::json!({"present": false, "control": "socket"});
            serve(host(engine, window), listener, cancel, || {
                watched_shutdown("serve", profile.disposable())
            });
            drop(socket_file);
            finish_profile(profile);
            return Ok(());
        }
        let rx = nautaz_runtime::window::read_stdin();
        if let (Some((run_desktop, _)), Some(window_socket)) = (desktop, window_socket) {
            tracing::info!("desktop mode");
            let window = window_socket.fact();
            let (listener, socket) = window_socket.listen(cancel.clone());
            let inputs = WindowInputs {
                stdin: rx,
                socket,
                pump: Some(crate::pump::PUMP),
            };
            let result = run_desktop(host(engine, window), inputs);
            // Window closed (button, `shutdown` from stdin/socket, SIGTERM): stop accepting
            // and remove the socket file before tearing CEF down.
            listener.stop();
            watched_shutdown("window", None);
            finish_profile(profile);
            return result;
        }
        tracing::info!("stdin service mode");
        let window = serde_json::json!({"present": false, "control": "stdin"});
        service(host(engine, window), rx, output, || {
            watched_shutdown("service", profile.disposable())
        });
        finish_profile(profile);
        Ok(())
    }
}

fn profile_arg() -> Result<Option<std::path::PathBuf>, String> {
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--profile" {
            let value = args
                .next()
                .ok_or("PROFILE_INVALID: --profile requires a directory")?;
            return Ok(Some(value.into()));
        }
        if let Some(value) = arg.strip_prefix("--profile=") {
            if value.is_empty() {
                return Err("PROFILE_INVALID: --profile requires a directory".into());
            }
            return Ok(Some(value.into()));
        }
    }
    Ok(None)
}

/// `--flag <value>` / `--flag=<value>` (any mode; the value must be non-empty).
fn string_arg(flag: &str) -> Result<Option<String>, String> {
    Ok(path_arg(flag)
        .map_err(|_| format!("INVALID_ARGUMENT: {flag} requires a value"))?
        .map(|path| path.display().to_string()))
}

fn output(value: &impl Serialize) {
    let mut stdout = io::stdout().lock();
    let _ = serde_json::to_writer(&mut stdout, value);
    let _ = writeln!(stdout);
    let _ = stdout.flush();
}

/// CEF teardown with slow-shutdown evidence on stderr (`shutdown_watch`, armed until the
/// process exits, so it also covers the profile cleanup). Spec 058 (C18): every space is
/// closed and saved by now, so with a temporary profile a teardown held by the disk is left
/// after a limit: the folder is removed and the process ends (Chromium's helpers end with
/// it). `disposable` = that folder; `None` never cuts the teardown (a persistent profile, or
/// the window, which may start Nautaz again in this same process).
fn watched_shutdown(context: &'static str, disposable: Option<std::path::PathBuf>) {
    use nautaz_runtime::shutdown_watch::{TEMPORARY_LIMIT, Teardown, arm};
    arm(context);
    let started = std::time::Instant::now();
    let teardown = Teardown::default();
    if let Some(folder) = disposable {
        teardown.limit(TEMPORARY_LIMIT, move || {
            tracing::warn!(
                context,
                "cef shutdown waits for the disk; leaving its temporary profile"
            );
            // Chromium may still be writing: what appears meanwhile goes in the next pass.
            for _ in 0..5 {
                if std::fs::remove_dir_all(&folder).is_ok() || !folder.exists() {
                    break;
                }
            }
            nautaz_runtime::shutdown_watch::exit_now();
        });
    }
    shutdown();
    if !teardown.finish() {
        // The limit is removing the profile and ending the process.
        loop {
            std::thread::park();
        }
    }
    tracing::info!(
        context,
        ms = started.elapsed().as_millis() as u64,
        "cef shutdown done"
    );
}

/// Releases the profile lock and removes a temporary profile, timed.
fn finish_profile(profile: ProfileGuard) {
    let started = std::time::Instant::now();
    if let Err(error) = profile.finish() {
        tracing::warn!(error = %error, "profile shutdown failed");
    }
    tracing::info!(
        ms = started.elapsed().as_millis() as u64,
        "profile cleanup done"
    );
}
