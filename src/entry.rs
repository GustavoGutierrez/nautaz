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
    crate::init_logging();
    // Spec 044-A: report brand palettes come from the theme, the version from this crate.
    nautaz_runtime::report_brands::set_default_palettes(
        nautaz_theme::report_palette(&nautaz_theme::LIGHT),
        nautaz_theme::report_palette(&nautaz_theme::DARK),
    );
    #[cfg(feature = "cef-engine")]
    nautaz_cef::set_product_version(env!("CARGO_PKG_VERSION"));
    let args: Vec<String> = std::env::args().skip(1).collect();
    // F46: offline update verification/apply/rollback; never starts CEF.
    if args.first().map(String::as_str) == Some("update") {
        return nautaz_update::cli::run(&args[1..]);
    }
    // Spec 052 (C03): the user's credential vault; works on the sealed file, no daemon.
    if args.first().map(String::as_str) == Some("credentials") {
        return nautaz_interfaces::credentials::run(&args[1..], env!("CARGO_PKG_VERSION"));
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
            #[cfg(feature = "cef-engine")]
            {
                match nautaz_cef::run_serve(options) {
                    Ok(()) => 0,
                    Err(error) => fail(error, 1),
                }
            }
            #[cfg(not(feature = "cef-engine"))]
            {
                let _ = options;
                fail(
                    "UNSUPPORTED_ACTION: serve requires --features cef-engine",
                    1,
                )
            }
        }
        Invocation::Native => run_native(
            &args,
            endpoint_env.xdg_runtime.as_deref(),
            endpoint_env.user.as_deref(),
        ),
    }
}

#[cfg(feature = "desktop")]
fn run_native(args: &[String], xdg: Option<&std::path::Path>, user: Option<&str>) -> i32 {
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
    match nautaz_cef::run_with_desktop(nautaz_desktop::run, socket) {
        Ok(()) => 0,
        Err(e) => fail(e, 1),
    }
}

#[cfg(all(feature = "cef-engine", not(feature = "desktop")))]
fn run_native(_args: &[String], _xdg: Option<&std::path::Path>, _user: Option<&str>) -> i32 {
    match nautaz_cef::run() {
        Ok(()) => 0,
        Err(e) => fail(e, 1),
    }
}

#[cfg(not(feature = "cef-engine"))]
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
