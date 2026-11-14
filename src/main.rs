use nautaz::cli::{
    Invocation, effective_connect_timeout, parse_invocation, run_client, set_connect_timeout,
};
#[cfg(not(feature = "cef-engine"))]
use nautaz::diagnostic::diagnostic;
#[cfg(not(feature = "cef-engine"))]
use nautaz::{Request, respond};
#[cfg(not(feature = "cef-engine"))]
use std::io;
#[cfg(not(feature = "cef-engine"))]
use std::time::Instant;

fn main() {
    nautaz::init_logging();
    let args: Vec<String> = std::env::args().skip(1).collect();
    // F46: offline update verification/apply/rollback; never starts CEF.
    if args.first().map(String::as_str) == Some("update") {
        std::process::exit(nautaz_update::cli::run(&args[1..]));
    }
    let xdg = std::env::var_os("XDG_RUNTIME_DIR").map(std::path::PathBuf::from);
    let user = nautaz::transport::current_user_hint();
    let invocation = match parse_invocation(&args, xdg.as_deref(), user.as_deref()) {
        Ok(invocation) => invocation,
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(2)
        }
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
            Err(error) => {
                eprintln!("{error}");
                std::process::exit(2)
            }
        }
    }
    match invocation {
        Invocation::Cli(options) => match run_client(&options) {
            Ok(code) => std::process::exit(code),
            Err(error) => {
                eprintln!("{error}");
                std::process::exit(2)
            }
        },
        Invocation::Artifacts(options) => std::process::exit(nautaz::artifacts::run(&options)),
        Invocation::Gherkin(options) => std::process::exit(nautaz::gherkin_runner::run(&options)),
        Invocation::Mcp(options) => match nautaz::mcp::run(options.socket) {
            Ok(()) => std::process::exit(0),
            Err(error) => {
                eprintln!("{error}");
                std::process::exit(1)
            }
        },
        Invocation::Serve(options) => {
            #[cfg(feature = "cef-engine")]
            {
                if let Err(error) = nautaz_cef::run_serve(options) {
                    eprintln!("{error}");
                    std::process::exit(1)
                }
            }
            #[cfg(not(feature = "cef-engine"))]
            {
                let _ = options;
                eprintln!("UNSUPPORTED_ACTION: serve requires --features cef-engine");
                std::process::exit(1)
            }
        }
        Invocation::Native => {
            #[cfg(feature = "desktop")]
            {
                if let Err(e) = nautaz_cef::run_with_desktop(nautaz_desktop::run) {
                    eprintln!("{e}");
                    std::process::exit(1)
                };
            }
            #[cfg(all(feature = "cef-engine", not(feature = "desktop")))]
            {
                if let Err(e) = nautaz_cef::run() {
                    eprintln!("{e}");
                    std::process::exit(1)
                };
            }
            #[cfg(not(feature = "cef-engine"))]
            {
                diagnostic_loop();
            }
        }
    }
}
#[cfg(not(feature = "cef-engine"))]
fn diagnostic_loop() {
    let stdin = io::stdin();
    let mut reader = stdin.lock();
    loop {
        match nautaz::read_request(&mut reader) {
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
