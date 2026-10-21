use nautaz::cli::{Invocation, parse_invocation, run_client};
#[cfg(not(feature = "cef-engine"))]
use nautaz::diagnostic::diagnostic;
#[cfg(not(feature = "cef-engine"))]
use nautaz::{Request, respond};
use std::io;
#[cfg(feature = "cef-engine")]
use std::io::Write;
#[cfg(not(feature = "cef-engine"))]
use std::time::Instant;
#[cfg(feature = "desktop")]
mod desktop;
#[cfg(feature = "cef-engine")]
mod native;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let xdg = std::env::var_os("XDG_RUNTIME_DIR").map(std::path::PathBuf::from);
    let user = std::env::var("USER").ok();
    let invocation = match parse_invocation(&args, xdg.as_deref(), user.as_deref()) {
        Ok(invocation) => invocation,
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(2)
        }
    };
    match invocation {
        Invocation::Cli(options) => match run_client(&options) {
            Ok(code) => std::process::exit(code),
            Err(error) => {
                eprintln!("{error}");
                std::process::exit(2)
            }
        },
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
                if let Err(error) = native::run_serve(options) {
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
            #[cfg(feature = "cef-engine")]
            {
                if let Err(e) = native::run() {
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
#[cfg(feature = "cef-engine")]
fn output(value: &impl serde::Serialize) {
    let mut stdout = io::stdout().lock();
    let _ = serde_json::to_writer(&mut stdout, value);
    let _ = writeln!(stdout);
    let _ = stdout.flush();
}
