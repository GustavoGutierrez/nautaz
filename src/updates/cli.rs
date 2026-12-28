//! `nautaz update check|install|setup|auto-check|status|rollback` (spec 059): the copy that
//! runs. The commands that take files and keys stay in `nautaz_update::cli`.
//!
//! One JSON line on stdout, questions and progress on stderr. Exit codes: 0 success (for
//! `check`, nothing new), 1 refused or failed, 2 usage error, 100 there is a new version.

use super::watch;
use super::{Found, Installation, Step};
use nautaz_download::Https;
use nautaz_update::release::Offer;
use nautaz_update::settings::Settings;
use nautaz_update::{Result, UpdateError};
use serde_json::{Value, json};

/// As `dnf check-update`.
pub const EXIT_AVAILABLE: i32 = 100;

const USAGE: &str = "usage: nautaz update check
       nautaz update install [--yes]
       nautaz update setup [--root <dir>] [--yes]
       nautaz update auto-check [on|off]
       nautaz update status
       nautaz update rollback
       nautaz update keygen|manifest|sign|sign-release|verify|verify-release|apply ... (see docs/release-linux.md)";

pub fn run(args: &[String]) -> i32 {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    match words.as_slice() {
        ["check"] => check(),
        ["install"] => print(install(false)),
        ["install", "--yes"] => print(install(true)),
        ["auto-check"] => print(auto_check(None)),
        ["auto-check", "on"] => print(auto_check(Some(true))),
        ["auto-check", "off"] => print(auto_check(Some(false))),
        ["status"] => print(status()),
        ["rollback"] => print(rollback()),
        #[cfg(unix)]
        ["setup", rest @ ..] => match super::setup::arguments(rest) {
            Some((root, yes)) => print(super::setup::run(root, yes)),
            None => usage(),
        },
        #[cfg(unix)]
        [super::deb::PRIVILEGED] => print(super::deb::receive(
            &Installation::current(),
            &mut std::io::stdin().lock(),
        )),
        [] | ["check" | "install" | "auto-check", ..] => usage(),
        _ => nautaz_update::cli::run(args),
    }
}

fn usage() -> i32 {
    eprintln!("{USAGE}");
    2
}

pub(super) fn print(result: Result<Value>) -> i32 {
    match result {
        Ok(value) => {
            println!("{}", json!({"ok": true, "result": value}));
            0
        }
        Err(error) => {
            println!(
                "{}",
                json!({"ok": false, "error": {"code": error.code, "message": error.message}})
            );
            1
        }
    }
}

fn look(this: &Installation) -> Result<(Https, Found)> {
    let https = Https::new()?;
    let found = this.look(&https)?;
    Ok((https, found))
}

fn check() -> i32 {
    let this = Installation::current();
    match look(&this) {
        Ok((_, found)) => {
            let code = print(Ok(this.describe(&found)));
            if found.offer == Offer::UpToDate {
                code
            } else {
                EXIT_AVAILABLE
            }
        }
        Err(error) => print(Err(error)),
    }
}

#[cfg(not(unix))]
fn install(_yes: bool) -> Result<Value> {
    let this = Installation::current();
    let (_, found) = look(&this)?;
    match (found.offer, this.obstacle()) {
        (Offer::UpToDate, _) | (_, None) => {
            Ok(json!({"outcome": "upToDate", "version": this.version.to_string()}))
        }
        (_, Some(obstacle)) => Err(obstacle.error()),
    }
}

#[cfg(unix)]
fn install(yes: bool) -> Result<Value> {
    use nautaz_engines::cli::size;
    let this = Installation::current();
    let (https, found) = look(&this)?;
    let release = &found.release.release;
    if matches!(found.offer, Offer::Available | Offer::Skipped) {
        if let Some(obstacle) = this.obstacle() {
            return Err(obstacle.error());
        }
        if matches!(this.copy, nautaz_update::installed::Copy::Deb { .. }) && !super::is_root() {
            // Before the question: afterwards it is late to say that nobody can answer.
            super::deb::asker(false)?;
        }
        let plan = this.plan(release)?;
        let engines: Vec<String> = plan
            .engines
            .iter()
            .map(super::EnginePlan::summary)
            .collect();
        let engines = match engines.as_slice() {
            [] => String::new(),
            engines => format!(", with its {}", engines.join(" and its ")),
        };
        confirm(
            yes,
            &format!(
                "Update Nautaz {} to {}{engines}? It downloads {}. What is running goes on until you restart it.",
                this.version,
                release.version,
                size(plan.download_bytes())
            ),
        )?;
    }
    this.install(
        &https,
        &found,
        &std::sync::atomic::AtomicBool::new(false),
        &mut progress(),
        false,
    )
}

/// Asks at the terminal, or takes `--yes`: agents that only speak the protocol have neither.
#[cfg(unix)]
pub(super) fn confirm(yes: bool, question: &str) -> Result<()> {
    if yes {
        eprintln!("{}", question.replacen('?', ".", 1));
        return Ok(());
    }
    match nautaz_engines::cli::ask(question) {
        Some(true) => Ok(()),
        Some(false) => Err(UpdateError::new("CANCELLED", "nothing was changed")),
        None => Err(UpdateError::new(
            "CONFIRMATION_REQUIRED",
            format!("{question} There is no terminal to ask: repeat with --yes"),
        )),
    }
}

/// A line for each step, and one every tenth of the download.
#[cfg_attr(not(unix), allow(dead_code))]
pub fn progress() -> impl FnMut(Step, u64, u64) {
    let mut shown = None;
    move |step, done, total| {
        let tenth = done * 10 / total.max(1);
        if shown.replace((step, tenth)) == Some((step, tenth)) {
            return;
        }
        match step {
            Step::Downloading => eprintln!("downloading: {} %", tenth * 10),
            _ => eprintln!("{}", step.as_str()),
        }
    }
}

fn auto_check(change: Option<bool>) -> Result<Value> {
    let this = Installation::current();
    let settings = match change {
        None => this.load_settings()?,
        Some(on) => this.change_settings(|settings| settings.auto_check = on)?,
    };
    Ok(automatic(&this, &settings))
}

pub(super) fn automatic(this: &Installation, settings: &Settings) -> Value {
    let why = watch::automatic(this);
    json!({"autoCheck": settings.auto_check, "active": why.is_none(), "offBecause": why})
}

/// What this copy is, without using the network.
fn status() -> Result<Value> {
    let this = Installation::current();
    let settings = this.load_settings()?;
    let mut value = automatic(&this, &settings);
    value["version"] = json!(this.version.to_string());
    value["copy"] = json!({
        "kind": this.copy.kind(),
        "variant": this.copy.variant().as_str(),
        "command": this.copy.command(),
    });
    value["update"] = match this.obstacle() {
        None => json!({"ready": true, "command": "nautaz update install"}),
        Some(why) => json!({
            "ready": false, "code": why.code, "reason": why.message, "command": why.command,
        }),
    };
    value["newestSeen"] = json!(settings.newest_seen);
    value["skipped"] = json!(settings.skipped);
    if let nautaz_update::installed::Copy::Managed { root, .. } = &this.copy {
        let folder = nautaz_update::install::status(root)?;
        value["folder"] = serde_json::to_value(folder).expect("status serializes");
    }
    Ok(value)
}

fn rollback() -> Result<Value> {
    #[cfg(unix)]
    return Installation::current().rollback();
    #[cfg(not(unix))]
    Err(UpdateError::new(
        "ROLLBACK_UNAVAILABLE",
        "this copy does not keep a previous version",
    ))
}
