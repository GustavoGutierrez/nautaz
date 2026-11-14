//! CEF bootstrap, profile selection and transport/desktop mode wiring.

use crate::engine::{Engine, FileRoots};
use cef::{
    App, CefString, CommandLine, ImplApp, ImplCommandLine, Settings, WrapApp, api_hash,
    execute_process, initialize, rc::Rc as _, shutdown, sys, wrap_app,
};
use nautaz_runtime::cancel::CancelRegistry;
use nautaz_runtime::display::{
    DisplayResolution, ENV_HEADLESS, parse_display_request, resolve_display_mode,
};
use nautaz_runtime::host::HostEngine;
use nautaz_runtime::profile::{ENV_PROFILE, ProfileGuard, select_profile};
use nautaz_runtime::retention::{QuotaPolicy, artifacts_dir, create_private_dir};
use nautaz_runtime::{ServeOptions, bind_socket, read_request, serve, service};
use serde::Serialize;
use std::{
    io::{self, Write},
    sync::{Arc, mpsc},
};

#[derive(Debug, Clone)]
enum RunMode {
    Stdin,
    Serve(std::path::PathBuf),
}

wrap_app! {
    // F43: appends the display-mode switches to the browser process command line;
    // Chromium propagates them to the GPU/renderer/zygote helpers.
    struct HostApp {
        switches: Vec<(String, String)>,
    }
    impl App {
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
            for (name, value) in &self.switches {
                command_line.append_switch_with_value(
                    Some(&CefString::from(name.as_str())),
                    Some(&CefString::from(value.as_str())),
                );
            }
        }
    }
}

pub type DesktopRunner = fn(Engine, mpsc::Receiver<Vec<u8>>) -> Result<(), String>;

pub fn run() -> Result<(), String> {
    run_with(RunMode::Stdin, None, None, None, flag("--headless"))
}

pub fn run_with_desktop(desktop: DesktopRunner) -> Result<(), String> {
    run_with(
        RunMode::Stdin,
        None,
        None,
        Some(desktop),
        flag("--headless"),
    )
}

fn flag(name: &str) -> bool {
    std::env::args().skip(1).any(|arg| arg == name)
}

/// F43: `--headless`, `NAUTAZ_HEADLESS`, then auto-detection from DISPLAY.
fn resolve_display(headless_flag: bool, desktop_ui: bool) -> Result<DisplayResolution, String> {
    let env = std::env::var(ENV_HEADLESS).ok();
    let (request, source) = parse_display_request(headless_flag, env.as_deref())?;
    resolve_display_mode(
        request,
        source,
        std::env::var_os("DISPLAY").as_deref(),
        std::env::var_os("WAYLAND_DISPLAY").as_deref(),
        desktop_ui,
    )
}

pub fn run_serve(options: ServeOptions) -> Result<(), String> {
    #[cfg(not(target_os = "linux"))]
    {
        let _ = options;
        return Err(
            "serve over Unix sockets is implemented for Linux first; this target is gated".into(),
        );
    }
    #[cfg(target_os = "linux")]
    {
        let files = (options.downloads_dir, options.uploads_dir);
        run_with(
            RunMode::Serve(options.socket),
            options.profile,
            Some(files),
            None,
            options.headless,
        )
    }
}

fn run_with(
    mode: RunMode,
    cli_profile_override: Option<std::path::PathBuf>,
    cli_files: Option<(Option<std::path::PathBuf>, Option<std::path::PathBuf>)>,
    desktop: Option<DesktopRunner>,
    headless_flag: bool,
) -> Result<(), String> {
    #[cfg(target_os="windows")]
 return Err("Windows sandbox bootstrap integration is pending. Do not disable sandbox to bypass this gate.".into());
    #[cfg(target_os = "macos")]
    return Err("macOS app/helper bundle and NSApplication integration are pending.".into());
    #[cfg(target_os = "linux")]
    {
        // No insecure example flags: no remote-debugging port, no --no-sandbox,
        // no ignore-certificate-errors, no disable-web-security.
        if std::env::args().any(|a| a == "--no-sandbox") {
            return Err("Sandbox may not be disabled".into());
        }
        let _ = api_hash(sys::CEF_API_VERSION_LAST, 0);
        let args = cef::args::Args::new();
        let exit = execute_process(Some(args.as_main_args()), None, std::ptr::null_mut());
        if exit >= 0 {
            std::process::exit(exit)
        }
        let desktop_ui = desktop.is_some() && !flag("--service");
        let resolution = resolve_display(headless_flag, desktop_ui)?;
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
        let root_cache_path =
            CefString::from(profile.path().to_string_lossy().to_string().as_str());
        let settings = Settings {
            windowless_rendering_enabled: 1,
            external_message_pump: 1,
            no_sandbox: 0,
            root_cache_path,
            ..Default::default()
        };
        let switches = resolution
            .mode
            .chromium_switches()
            .iter()
            .map(|(name, value)| (name.to_string(), value.to_string()))
            .collect();
        let mut app = HostApp::new(switches);
        if initialize(
            Some(args.as_main_args()),
            Some(&settings),
            Some(&mut app),
            std::ptr::null_mut(),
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
        // Default artifacts dir (XDG data dir for installed bundles), private to the user.
        let artifacts = artifacts_dir();
        if let Err(error) = create_private_dir(&artifacts) {
            tracing::warn!(dir = %artifacts.display(), error = %error, "cannot create artifacts dir");
        }
        tracing::info!(dir = %artifacts.display(), "artifacts dir");
        let engine = Engine::new(
            profile_info,
            cancel.clone(),
            FileRoots::resolve(downloads, uploads),
        );
        let host = |engine| {
            HostEngine::new(engine, quotas, artifacts.clone())
                .with_fact("display", resolution.to_json())
                .with_fact(
                    "headlessNativeValidated",
                    serde_json::json!(cfg!(target_os = "linux")),
                )
        };
        if let Some(listener) = listener {
            serve(host(engine), listener, cancel, shutdown);
            drop(socket_file);
            if let Err(error) = profile.finish() {
                tracing::warn!(error = %error, "profile shutdown failed");
            }
            return Ok(());
        }
        let (tx, rx) = mpsc::sync_channel(32);
        std::thread::spawn(move || {
            let stdin = io::stdin();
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
        if let Some(run_desktop) = desktop
            && !std::env::args().any(|a| a == "--service")
        {
            tracing::info!("desktop mode");
            let result = run_desktop(engine, rx);
            shutdown();
            if let Err(error) = profile.finish() {
                tracing::warn!(error = %error, "profile shutdown failed");
            }
            return result;
        }
        tracing::info!("stdin service mode");
        service(host(engine), rx, output, shutdown);
        if let Err(error) = profile.finish() {
            tracing::warn!(error = %error, "profile shutdown failed");
        }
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

/// `--downloads-dir <dir>` / `--uploads-dir=<dir>` for stdin/desktop mode.
fn path_arg(flag: &str) -> Result<Option<std::path::PathBuf>, String> {
    let mut args = std::env::args().skip(1);
    let prefix = format!("{flag}=");
    while let Some(arg) = args.next() {
        let value = if arg == flag {
            args.next()
        } else {
            arg.strip_prefix(&prefix).map(str::to_string)
        };
        if arg == flag || arg.starts_with(&prefix) {
            return match value.filter(|v| !v.is_empty()) {
                Some(value) => Ok(Some(value.into())),
                None => Err(format!("INVALID_ARGUMENT: {flag} requires a directory")),
            };
        }
    }
    Ok(None)
}

fn output(value: &impl Serialize) {
    let mut stdout = io::stdout().lock();
    let _ = serde_json::to_writer(&mut stdout, value);
    let _ = writeln!(stdout);
    let _ = stdout.flush();
}
