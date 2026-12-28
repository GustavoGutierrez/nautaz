//! Process entry shared by the `nautaz` binary (`src/main.rs`) and, on Windows, the
//! `nautaz.dll` loaded by CEF's bootstrap executables (`src/win_entry.rs`, spec 028).

use crate::cli::{
    Invocation, effective_connect_timeout, parse_invocation, run_client, set_connect_timeout,
};
#[cfg(not(feature = "cef-engine"))]
use crate::diagnostic::diagnostic;
#[cfg(not(feature = "cef-engine"))]
use crate::{Request, respond};
#[cfg(not(feature = "cef-engine"))]
use std::io;
use std::sync::OnceLock;
#[cfg(not(feature = "cef-engine"))]
use std::time::Instant;

/// Extra destination for fatal errors besides stderr (the Windows window build has no
/// console, so `RunWinMain` shows them in a message box).
static ERROR_SINK: OnceLock<fn(&str)> = OnceLock::new();

/// Spec 028: registers an extra sink for fatal startup errors (set once, before `run`).
pub fn set_error_sink(sink: fn(&str)) {
    let _ = ERROR_SINK.set(sink);
}

/// The sink registered with [`set_error_sink`], if any.
pub fn error_sink() -> Option<fn(&str)> {
    ERROR_SINK.get().copied()
}

fn fail(message: impl std::fmt::Display, code: i32) -> i32 {
    let message = message.to_string();
    eprintln!("{message}");
    if let Some(sink) = ERROR_SINK.get() {
        sink(&message);
    }
    code
}

/// Runs the invocation from the process arguments and returns the exit code. Subprocesses of
/// CEF and some modes still end the process themselves (`std::process::exit`).
pub fn run() -> i32 {
    // Spec 055 (E02): first of all, while the process has a single thread.
    #[cfg(unix)]
    let handed_off: HandedOff = nautaz_engines::handoff::adopt();
    #[cfg(not(unix))]
    let handed_off: HandedOff = None;
    crate::init_logging();
    #[cfg(unix)]
    if let Some(adopted) = &handed_off {
        nautaz_interfaces::connect::exec::set_base(adopted.base.clone());
        crate::updates::set_base(adopted.base.clone());
    }
    // Spec 044-A: report brand palettes come from the theme, the version from this crate.
    nautaz_runtime::report_brands::set_default_palettes(
        nautaz_theme::report_palette(&nautaz_theme::LIGHT),
        nautaz_theme::report_palette(&nautaz_theme::DARK),
    );
    #[cfg(feature = "cef-engine")]
    nautaz_cef::set_product_version(env!("CARGO_PKG_VERSION"));
    let args: Vec<String> = std::env::args().skip(1).collect();
    // F46 and spec 059: updates of this copy; never starts CEF.
    if args.first().map(String::as_str) == Some("update") {
        return crate::updates::cli::run(&args[1..]);
    }
    // Spec 056: engine packages on this machine; no daemon, no CEF.
    if args.first().map(String::as_str) == Some("engines") {
        return engines(&args[1..]);
    }
    // Spec 052 (C03): the user's credential vault; works on the sealed file, no daemon.
    if args.first().map(String::as_str) == Some("credentials") {
        return nautaz_interfaces::credentials::run(&args[1..], env!("CARGO_PKG_VERSION"));
    }
    // Spec 057 (N12): QA projects and past reports; files only, except `projects run`.
    match args.first().map(String::as_str) {
        Some("projects") => return nautaz_interfaces::projects::run(&args[1..]),
        Some("reports") => return nautaz_interfaces::reports::run(&args[1..]),
        _ => {}
    }
    // Spec 042: XDG_RUNTIME_DIR, else /run/user/<uid> on Linux; the account name, not $USER.
    let endpoint_env = crate::transport::EndpointEnv::current();
    let invocation = match parse_invocation(
        &args,
        endpoint_env.xdg_runtime.as_deref(),
        endpoint_env.user.as_deref(),
    ) {
        Ok(invocation) => invocation,
        Err(error) => return fail(error, 2),
    };
    // F16: clients retry the connect while `nautaz serve` is still starting.
    let connect_timeout = match &invocation {
        Invocation::Cli(options) => Some(options.connect_timeout),
        Invocation::Mcp(options) => Some(options.connect_timeout),
        Invocation::Gherkin(options) => Some(options.connect_timeout),
        _ => None,
    };
    if let Some(flag) = connect_timeout {
        match effective_connect_timeout(flag) {
            Ok(budget) => set_connect_timeout(budget),
            Err(error) => return fail(error, 2),
        }
    }
    match invocation {
        Invocation::Cli(options) => match run_client(&options) {
            Ok(code) => code,
            Err(error) => fail(error, 2),
        },
        Invocation::Artifacts(options) => crate::artifacts::run(&options),
        Invocation::Connect(options) => crate::connect::run(&options),
        Invocation::Doctor(options) => crate::doctor::run(&options),
        Invocation::Gherkin(options) => crate::gherkin_runner::run(&options),
        Invocation::Mcp(options) => {
            crate::mcp::set_version(env!("CARGO_PKG_VERSION"));
            match crate::mcp::run(options.socket) {
                Ok(()) => 0,
                Err(error) => fail(error, 1),
            }
        }
        Invocation::Serve(options) => {
            let started =
                start_engines(nautaz_engines::Mode::Headless, options.engine, &handed_off)
                    // Spec 057 (N05): before the profile, the socket or the engine exist.
                    .and_then(|()| {
                        crate::engines::check(options.require_engine)
                            .map_err(|error| error.to_string())
                    });
            if let Err(error) = started {
                return fail(error, 1);
            }
            crate::updates::watch::start();
            #[cfg(feature = "cef-engine")]
            let served = nautaz_cef::run_serve(options);
            // Spec 057 (N01): without an engine the service still starts.
            #[cfg(not(feature = "cef-engine"))]
            let served = nautaz_runtime::no_engine::run_serve(options);
            match served {
                Ok(()) => 0,
                Err(error) => fail(error, 1),
            }
        }
        Invocation::Native => {
            let mode = if args.iter().any(|arg| arg == "--service") {
                nautaz_engines::Mode::Headless
            } else {
                nautaz_engines::Mode::Desktop
            };
            if let Err(error) = start_engines(mode, None, &handed_off) {
                // The window opens anyway: it says what is wrong and is where the user
                // installs an engine that works (after updating Nautaz, for example).
                #[cfg(feature = "window")]
                if mode == nautaz_engines::Mode::Desktop && handed_off.is_none() {
                    eprintln!("{error}");
                    nautaz_desktop::engines_port::set_start_error(error);
                } else {
                    return fail(error, 1);
                }
                #[cfg(not(feature = "window"))]
                return fail(error, 1);
            }
            #[cfg(feature = "window")]
            nautaz_desktop::updates_port::install(Box::<crate::updates::window::Updates>::default());
            #[cfg(feature = "window")]
            nautaz_desktop::engines_port::install(Box::new(
                #[cfg(unix)]
                crate::engine_manager::Engines::new(
                    handed_off
                        .as_ref()
                        .map(|adopted| (adopted.base.clone(), adopted.build.clone())),
                ),
                #[cfg(not(unix))]
                crate::engine_manager::Engines::new(None),
            ));
            let code = run_native(
                &args,
                endpoint_env.xdg_runtime.as_deref(),
                endpoint_env.user.as_deref(),
            );
            // Spec 057 (N02): the window, its socket and its engine are closed by now.
            #[cfg(all(unix, feature = "window"))]
            if nautaz_desktop::engines_port::restart_requested()
                && !nautaz_runtime::signals::termination_requested()
            {
                return restart();
            }
            code
        }
    }
}

/// Starts Nautaz again in this process with the arguments the user gave. Only returns if
/// the system refused.
#[cfg(all(unix, feature = "window"))]
fn restart() -> i32 {
    // After an update, the new version (spec 059).
    let Some(base) = crate::updates::restart_command() else {
        let error = "NAUTAZ_RESTART_FAILED: Nautaz does not know its own path";
        return fail(error, 1);
    };
    let args = std::env::args_os().skip(1);
    let clean = &crate::updates::clean;
    fail(nautaz_engines::handoff::relaunch(&base, args, clean), 1)
}

// Spec 055 (E05): a base accepts exactly the CEF its own version is built with.
#[cfg(feature = "cef-engine")]
const _: () = {
    let (built, expected) = (nautaz_cef::CEF_VERSION, nautaz_engines::CHROMIUM_CEF);
    assert!(
        built.0 == expected.0 && built.1 == expected.1 && built.2 == expected.2,
        "CEF changed: update CHROMIUM_VERSION and CHROMIUM_CEF in nautaz-engines"
    );
};

/// Spec 056: `nautaz engines`. A build with CEF inside does not use separate engines.
fn engines(args: &[String]) -> i32 {
    #[cfg(all(unix, not(feature = "cef-engine")))]
    if let Some((engines, yes)) = nautaz_engines::cli::published(args) {
        // Spec 059: the only command here that uses the network.
        return crate::updates::engine::run(&engines, yes);
    }
    #[cfg(all(unix, not(feature = "cef-engine")))]
    return nautaz_engines::cli::run(args, env!("CARGO_PKG_VERSION"), &engine_health);
    #[cfg(not(all(unix, not(feature = "cef-engine"))))]
    {
        let _ = args;
        let message = if cfg!(feature = "cef-engine") {
            "this Nautaz includes Chromium and cannot install other engines: `nautaz engines` is for a Nautaz without one inside: the Debian package or nautaz-base"
        } else {
            "there are no separate engine packages for this system"
        };
        println!(
            "{}",
            serde_json::json!({"ok": false, "error": {"code": "ENGINE_PLATFORM_UNSUPPORTED", "message": message}})
        );
        1
    }
}

/// The health check every install runs before its engine becomes active.
#[cfg(unix)]
#[cfg_attr(all(feature = "cef-engine", not(feature = "window")), allow(dead_code))]
pub(crate) fn engine_health(
    target: &nautaz_engines::install::HealthTarget,
) -> nautaz_engines::Result<()> {
    let checked = match target.execution {
        nautaz_engines::descriptor::Execution::Embedded => {
            nautaz_engines::sandbox::check(nautaz_protocol::EngineName::Chromium)?;
            nautaz_interfaces::engine_health::check(
                &target.entrypoint,
                &target.runtime,
                &target.work,
            )
        }
        nautaz_engines::descriptor::Execution::Executor => {
            let launch = crate::engines::installed::candidate(target);
            nautaz_interfaces::engine_health::check_executor(launch, &target.work)
        }
    };
    checked.map_err(|error| {
        let code = match error.code.as_str() {
            "ENGINE_DEPENDENCY_MISSING" => "ENGINE_DEPENDENCY_MISSING",
            _ => "ENGINE_HEALTHCHECK_FAILED",
        };
        nautaz_engines::EngineError::new(code, error.message)
    })
}

/// What [`nautaz_engines::handoff::adopt`] says of this process.
#[cfg(unix)]
type HandedOff = Option<nautaz_engines::handoff::Adopted>;
#[cfg(not(unix))]
type HandedOff = Option<()>;

/// Spec 055 (E02) and 056 (M02, M03): with a separate Chromium installed, this process becomes
/// it. Otherwise it goes on and the router knows the engines of the machine.
fn start_engines(
    mode: nautaz_engines::Mode,
    engine: Option<nautaz_protocol::EngineName>,
    handed_off: &HandedOff,
) -> Result<(), String> {
    let base = cfg!(not(feature = "cef-engine"));
    let managed = base || handed_off.is_some();
    let choices =
        crate::engines::Choices::read(engine, mode, managed).map_err(|error| error.to_string())?;
    #[cfg(unix)]
    let build = handed_off
        .as_ref()
        .and_then(|adopted| adopted.build.clone());
    #[cfg(not(unix))]
    let build = None;
    let mut chromium_error = None;
    let mut started = Ok(());
    #[cfg(all(unix, not(feature = "cef-engine")))]
    if let Err(error) = hand_off(mode, handed_off.is_some(), &choices) {
        // Another engine was chosen: Chromium is only missing for who asks for it.
        let elsewhere = matches!(
            choices.chosen(),
            Ok(Some(engine)) if engine != nautaz_protocol::EngineName::Chromium
        );
        if elsewhere && handed_off.is_none() {
            eprintln!("{error}");
        } else {
            started = Err(error.to_string());
        }
        chromium_error = Some(error);
    }
    let _ = (&mut chromium_error, &mut started);
    choices.install(build, chromium_error);
    started
}

/// Runs the installed Chromium in place of this process. Returns when there is none to run.
#[cfg(all(unix, not(feature = "cef-engine")))]
fn hand_off(
    mode: nautaz_engines::Mode,
    handed_off: bool,
    choices: &crate::engines::Choices,
) -> Result<(), nautaz_protocol::CommandError> {
    use nautaz_engines::{Host, handoff, store};
    use nautaz_protocol::{CommandError, EngineName};
    let failed = |error: nautaz_engines::EngineError| CommandError::new(error.code, error.message);
    if handed_off {
        return Err(CommandError::new(
            "ENGINE_HANDOFF_LOOP",
            "the installed engine is a Nautaz without a browser inside",
        ));
    }
    // Only Chromium runs in this process; asking for it by name makes its absence an error.
    let preferred = choices
        .chosen()?
        .filter(|engine| *engine == EngineName::Chromium);
    let root = store::default_root(&|name| std::env::var(name).ok());
    let store = match root {
        Some(root) => store::Store::open(&root).map_err(failed)?,
        None => None,
    };
    let host = Host::current(env!("CARGO_PKG_VERSION"));
    let prepared = handoff::prepare(store.as_ref(), &host, preferred, mode).map_err(failed)?;
    let Some(prepared) = prepared else {
        return Ok(());
    };
    nautaz_engines::sandbox::check(EngineName::Chromium).map_err(failed)?;
    let base = std::env::current_exe()
        .map_err(|error| CommandError::new("ENGINE_START_FAILED", error.to_string()))?;
    Err(failed(prepared.exec(std::env::args_os().skip(1), &base)))
}

#[cfg(feature = "window")]
fn run_native(args: &[String], xdg: Option<&std::path::Path>, user: Option<&str>) -> i32 {
    // Without an engine `--service` has no page to serve: the protocol-only answers, as in a
    // build with no window.
    #[cfg(not(feature = "cef-engine"))]
    if args.iter().any(|a| a == "--service") {
        diagnostic_loop();
        return 0;
    }
    // Spec 009: the window also serves the daemon socket unless opted out.
    let no_socket_env = std::env::var(crate::cli::ENV_NO_SOCKET).ok();
    let socket = match crate::cli::parse_window_socket(args, no_socket_env.as_deref(), xdg, user) {
        Ok(crate::cli::WindowSocket::Bind(path)) => Some(path),
        Ok(crate::cli::WindowSocket::Off { .. }) => None,
        Err(error) => return fail(error, 2),
    };
    // Spec 013: a bad `--monitor`/`NAUTAZ_MONITOR` fails before CEF starts.
    if !args.iter().any(|a| a == "--service") {
        let monitor_env = std::env::var(nautaz_desktop::monitor::ENV).ok();
        let checked = nautaz_desktop::monitor::parse_flag(args).and_then(|flag| {
            nautaz_desktop::monitor::resolve_request(
                flag,
                monitor_env.as_deref(),
                &nautaz_desktop::monitor::MonitorPref::Cursor,
            )
        });
        if let Err(error) = checked {
            return fail(format!("INVALID_ARGUMENT: {error}"), 2);
        }
    }
    nautaz_desktop::set_version(env!("CARGO_PKG_VERSION"));
    nautaz_desktop::library_port::install(Box::new(crate::library::Interfaces {
        socket: socket.clone(),
    }));
    // Spec 042-A: «Conectar mi agente» writes entries that point to this window's socket
    // (or the default endpoint when the window serves none) and checks against it.
    if let Some(endpoint) = socket
        .clone()
        .or_else(|| nautaz_interfaces::client::default_socket_path().ok())
    {
        nautaz_desktop::connect_port::install(Box::new(crate::agent_connect::InterfacesConnect {
            socket: endpoint,
        }));
    }
    #[cfg(feature = "cef-engine")]
    let result = nautaz_cef::run_with_desktop(nautaz_desktop::run, socket);
    // Spec 057 (N01): without an engine the window still opens.
    #[cfg(not(feature = "cef-engine"))]
    let result = nautaz_runtime::no_engine::run_window(nautaz_desktop::run, socket.as_deref());
    match result {
        Ok(()) => 0,
        Err(e) => fail(e, 1),
    }
}

#[cfg(all(feature = "cef-engine", not(feature = "window")))]
fn run_native(_args: &[String], _xdg: Option<&std::path::Path>, _user: Option<&str>) -> i32 {
    match nautaz_cef::run() {
        Ok(()) => 0,
        Err(e) => fail(e, 1),
    }
}

#[cfg(not(any(feature = "cef-engine", feature = "window")))]
fn run_native(_args: &[String], _xdg: Option<&std::path::Path>, _user: Option<&str>) -> i32 {
    diagnostic_loop();
    0
}

#[cfg(not(feature = "cef-engine"))]
fn diagnostic_loop() {
    let stdin = io::stdin();
    let mut reader = stdin.lock();
    loop {
        match crate::read_request(&mut reader) {
            Ok(Some(line)) => {
                let start = Instant::now();
                let reply = match serde_json::from_slice::<Request>(&line) {
                    Ok(r) => respond(r.id, start, diagnostic(r.command)),
                    Err(e) => respond("invalid".into(), start, Err(e.to_string())),
                };
                println!("{}", serde_json::to_string(&reply).unwrap());
            }
            Ok(None) => break,
            Err(e) => {
                eprintln!("{e}");
                break;
            }
        }
    }
}
