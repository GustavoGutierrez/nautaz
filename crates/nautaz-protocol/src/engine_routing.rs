//! Several engines in one Nautaz (spec 056, M01–M07): which engine a new space gets, what each
//! engine can do, and what it must never be trusted with. Pure; the host applies it before
//! anything acts.

use super::*;
use serde::Serialize;
use serde_json::{Value, json};

pub const ENGINE_NOT_SELECTED: &str = "ENGINE_NOT_SELECTED";
pub const ENGINE_UNKNOWN: &str = "ENGINE_UNKNOWN";
pub const ENGINE_MISMATCH: &str = "ENGINE_MISMATCH";
pub const ENGINE_CAPABILITY_UNSUPPORTED: &str = "ENGINE_CAPABILITY_UNSUPPORTED";
/// Environment variable with the default engine of `serve` and the window.
pub const ENV_ENGINE: &str = "NAUTAZ_ENGINE";

/// Who chose the engine of a space, highest precedence first. An execution option
/// (`nautaz gherkin --engine`) reaches the service as a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum EngineSource {
    Request,
    Serve,
    Env,
    Preference,
    /// Nobody chose: Chromium, because it is installed.
    Recommended,
    /// A popup runs in the engine of the page that opened it.
    Popup,
}

/// One engine, exactly: what `status` and the reports say a result was obtained with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EngineIdentity {
    pub name: EngineName,
    pub version: String,
    pub build: String,
}

impl EngineIdentity {
    /// Adds `engine`, `engineVersion`, `engineBuild` and `engineSource`.
    pub fn describe(&self, source: EngineSource, value: &mut Value) {
        if let Some(object) = value.as_object_mut() {
            object.insert("engine".into(), json!(self.name));
            object.insert("engineVersion".into(), json!(self.version));
            object.insert("engineBuild".into(), json!(self.build));
            object.insert("engineSource".into(), json!(source));
        }
    }
}

/// The choices below the request, as this process was started.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EngineDefaults {
    pub serve: Option<EngineName>,
    pub env: Option<EngineName>,
    /// The user's default for the mode. A damaged file is an error only when it decides.
    pub preference: Option<Result<EngineName, CommandError>>,
}

fn names(engines: &[EngineName]) -> String {
    let names: Vec<&str> = engines.iter().map(|engine| engine.as_str()).collect();
    names.join(", ")
}

/// A name that is not an engine.
pub fn parse_engine(name: &str) -> Result<EngineName, CommandError> {
    EngineName::parse(name).ok_or_else(|| {
        CommandError::new(
            ENGINE_UNKNOWN,
            format!(
                "{name:?} is not an engine Nautaz knows; use one of {}",
                names(&EngineName::ALL)
            ),
        )
        .with_details(json!({"engines": EngineName::ALL}))
    })
}

/// M01/M03: the engine of a new space. Whoever chose, an engine that is not installed is an
/// error and never another engine.
pub fn select_engine(
    requested: Option<EngineName>,
    defaults: &EngineDefaults,
    installed: &[EngineName],
) -> Result<(EngineName, EngineSource), CommandError> {
    let chosen = [
        (requested, EngineSource::Request),
        (defaults.serve, EngineSource::Serve),
        (defaults.env, EngineSource::Env),
    ]
    .into_iter()
    .find_map(|(engine, source)| engine.map(|engine| (engine, source)));
    let chosen = match (chosen, &defaults.preference) {
        (Some(chosen), _) => Some(chosen),
        (None, Some(preference)) => Some((preference.clone()?, EngineSource::Preference)),
        (None, None) => None,
    };
    if let Some((engine, source)) = chosen {
        if installed.contains(&engine) {
            return Ok((engine, source));
        }
        if engine == EngineName::Chromium && installed.is_empty() {
            return Err(engine_not_installed());
        }
        let by = match source {
            EngineSource::Request => "asked for",
            EngineSource::Serve => "the default of this service (--engine)",
            EngineSource::Env => "the default of this service (NAUTAZ_ENGINE)",
            _ => "your default engine",
        };
        let available = match installed {
            [] => "no engine is installed".to_owned(),
            _ => format!("installed: {}", names(installed)),
        };
        return Err(CommandError::new(
            ENGINE_NOT_INSTALLED,
            format!(
                "{} is {by}, but it is not installed; {available}; {}",
                engine.as_str(),
                how_to_install(engine)
            ),
        )
        .with_details(json!({
            "engine": engine,
            "installed": installed,
            "suggestedCommand": install_command(engine),
        })));
    }
    if installed.contains(&EngineName::Chromium) {
        return Ok((EngineName::Chromium, EngineSource::Recommended));
    }
    if installed.is_empty() {
        return Err(engine_not_installed());
    }
    Err(CommandError::new(
        ENGINE_NOT_SELECTED,
        format!(
            "no engine was chosen and Chromium is not installed; pass `engine` ({}) or start Nautaz with --engine or {ENV_ENGINE}",
            names(installed)
        ),
    )
    .with_details(json!({"installed": installed})))
}

/// M02: a space keeps its engine and build, also when it is asked for again by name.
pub fn check_engine_reuse(
    status: &Value,
    engine: Option<EngineName>,
    build: Option<&str>,
) -> Result<(), CommandError> {
    // A space without the fields predates engines: Chromium.
    let current = status["engine"].as_str().unwrap_or("chromium");
    let current_build = status["engineBuild"].as_str().unwrap_or_default();
    let other = engine.is_some_and(|engine| engine.as_str() != current);
    if !other && build.is_none_or(|build| build == current_build) {
        return Ok(());
    }
    Err(CommandError::new(
        ENGINE_MISMATCH,
        format!(
            "the space runs {current} {current_build} until it is closed; close it or create another one"
        ),
    )
    .with_details(json!({"engine": current, "engineBuild": current_build})))
}

/// What Nautaz knows about a command in an engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Support {
    /// Tested with this engine.
    Verified,
    /// Refused before acting.
    Unsupported,
    /// Routed to the engine, not certified with it.
    Unknown,
}

/// How a command reaches an engine that runs in its own process.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Route {
    /// Host state: answered the same for every engine.
    Host,
    /// Needs these operations of the executor.
    Executor(&'static [ExecutorOp]),
    No,
    /// Handles credentials or sessions: refused until the engine's isolation and redaction
    /// are certified (M06), whatever the executor offers.
    Sensitive,
}

use ExecutorOp::{Capture, Input, Navigate, Probe, Resize};
use Route::{Executor, Host, No, Sensitive};

/// M04: every protocol command. One that is missing is refused outside Chromium, and
/// `m04_every_command_is_classified` fails.
const COMMANDS: [(&str, Route); 73] = [
    ("capabilities", Host),
    ("space.list", Host),
    ("space.create", Host),
    ("space.close", Host),
    ("navigate", Executor(&[Navigate])),
    ("status", Host),
    ("viewport", Executor(&[Resize])),
    ("click", Executor(&[Probe, Input])),
    ("type", Executor(&[Probe, Input])),
    ("press", Executor(&[Probe, Input])),
    ("fill", Executor(&[Probe, Input])),
    ("clear", Executor(&[Probe, Input])),
    ("hover", No),
    ("mouseMove", No),
    ("wheel", No),
    ("touch", No),
    ("drag", No),
    ("select", No),
    ("scrollTo", No),
    ("scrollBy", No),
    ("space.claim", Host),
    ("space.release", Host),
    ("back", No),
    ("forward", No),
    ("reload", No),
    ("scroll", No),
    ("screenshot", Executor(&[Capture])),
    ("cancel", Host),
    ("activity", Host),
    ("memory", No),
    ("crux", Host),
    ("metrics", No),
    ("consent", No),
    ("dialog", No),
    ("policy", No),
    ("upload", No),
    ("record", No),
    ("emulation", No),
    ("resources", No),
    ("console", No),
    ("assets", No),
    ("snapshot", No),
    ("find", Executor(&[Probe])),
    ("text", Executor(&[Probe])),
    ("html", No),
    ("meta", No),
    ("pdf", No),
    ("expect", Executor(&[Probe])),
    ("canopy", No),
    ("audit", No),
    ("group", No),
    ("handoff", Host),
    ("cookies", Sensitive),
    ("artifacts", Host),
    ("connections", Host),
    ("profiles", Host),
    ("route", No),
    ("har", No),
    ("trace", No),
    ("storage", Sensitive),
    ("state", Sensitive),
    ("evaluate", No),
    ("insights", No),
    ("heap", No),
    ("login", Sensitive),
    ("credentials", Host),
    ("frames", No),
    ("evidence", No),
    ("wait", Executor(&[Probe])),
    ("plan", No),
    ("act", No),
    ("layout", Host),
    ("shutdown", Host),
];

fn route(method: &str) -> Route {
    COMMANDS
        .iter()
        .find(|(name, _)| *name == method)
        .map_or(No, |(_, route)| *route)
}

/// Engines whose isolation and redaction were certified for credentials and sessions (M06).
fn sensitive_data_certified(engine: EngineName) -> bool {
    match engine {
        EngineName::Chromium => true,
        EngineName::Firefox | EngineName::Webkit | EngineName::Servo | EngineName::Test => false,
    }
}

/// Engines whose executor passed the fixtures of its commands.
fn commands_certified(engine: EngineName) -> bool {
    match engine {
        EngineName::Chromium | EngineName::Firefox | EngineName::Test => true,
        EngineName::Webkit | EngineName::Servo => false,
    }
}

/// M04: `capabilities.engines[].commands`.
pub fn engine_support(engine: EngineName, method: &str) -> Support {
    if engine == EngineName::Chromium {
        return Support::Verified;
    }
    match route(method) {
        Host => Support::Verified,
        No | Sensitive => Support::Unsupported,
        Executor(_) if commands_certified(engine) => Support::Verified,
        Executor(_) => Support::Unknown,
    }
}

/// One entry of `capabilities.engines[]`. `missing`: commands this build was compiled without.
pub fn engine_capability(
    identity: &EngineIdentity,
    execution: &str,
    modes: &[&str],
    missing: &[&str],
) -> Value {
    let commands: serde_json::Map<String, Value> = COMMANDS
        .iter()
        .map(|(name, _)| {
            let support = match missing.contains(name) {
                true => Support::Unsupported,
                false => engine_support(identity.name, name),
            };
            ((*name).to_owned(), json!(support))
        })
        .collect();
    json!({
        "name": identity.name,
        "version": identity.version,
        "build": identity.build,
        "execution": execution,
        "modes": modes,
        "sensitiveData": sensitive_data_certified(identity.name),
        "commands": commands,
    })
}

pub fn capability_unsupported(engine: EngineName, what: &str) -> CommandError {
    CommandError::new(
        ENGINE_CAPABILITY_UNSUPPORTED,
        format!("{what} does not work in a {} space", engine.as_str()),
    )
    .with_details(json!({"engine": engine, "capability": what}))
}

fn sensitive_refused(engine: EngineName, what: &str) -> CommandError {
    CommandError::new(
        ENGINE_CAPABILITY_UNSUPPORTED,
        format!(
            "{what} is not allowed in {}: its isolation of sessions and secrets is not certified",
            engine.as_str()
        ),
    )
    .with_details(json!({"engine": engine, "capability": what, "sensitiveData": true}))
}

/// A form of an otherwise supported command that executors do not have.
fn unsupported_form(command: &Command) -> Option<&'static str> {
    fn condition(wait: &WaitCondition) -> Option<&'static str> {
        match wait {
            WaitCondition::NetworkQuiet { .. } => Some("wait networkQuiet"),
            WaitCondition::Response { .. } => Some("wait response"),
            WaitCondition::All { conditions } => conditions.iter().find_map(condition),
            _ => None,
        }
    }
    let framed = |reference: &Option<String>| {
        reference
            .as_deref()
            .is_some_and(|reference| !matches!(parse_reference(reference), Ok((None, _))))
            .then_some("a ref inside a cross-origin frame")
    };
    match command {
        Command::Wait {
            condition: wait, ..
        } => condition(wait),
        Command::Screenshot {
            mode,
            hide_overlays,
            cursor,
            ..
        } => match mode {
            _ if *hide_overlays => Some("screenshot hideOverlays"),
            _ if *cursor => Some("screenshot cursor"),
            CaptureMode::Viewport | CaptureMode::Clip => None,
            CaptureMode::FullPage => Some("screenshot fullPage"),
            CaptureMode::Element => Some("screenshot element"),
        },
        Command::Find(query) if query.effective_mode() == SnapshotMode::Ax => Some("find mode ax"),
        Command::Expect(query) if query.cross_origin_frames => Some("expect crossOriginFrames"),
        Command::Expect(query) => match &query.assertion {
            Assertion::Screenshot {
                mode,
                reference,
                clip,
                mask,
                ..
            } => {
                let mode = screenshot_mode(*mode, reference.as_deref(), clip.as_ref());
                if mode == CaptureMode::Element {
                    Some("expect screenshot element")
                } else if mask.iter().any(|mask| mask.reference.is_some()) {
                    Some("expect screenshot mask by ref")
                } else {
                    None
                }
            }
            _ => framed(&query.locator().and_then(|l| l.reference.clone())),
        },
        Command::Click { reference, .. }
        | Command::Type { reference, .. }
        | Command::Fill { reference, .. }
        | Command::Clear { reference, .. } => framed(reference),
        Command::Text(query) => framed(&query.reference),
        // Nobody can take over a page the window does not show; `allowHeadless` is for what
        // the person does somewhere else.
        Command::Handoff(query)
            if query.action == HandoffAction::Request && !query.allow_headless =>
        {
            Some("handoff to the window")
        }
        _ => None,
    }
}

fn supported_form(engine: EngineName, command: &Command) -> Result<(), CommandError> {
    match unsupported_form(command) {
        Some(form) => Err(capability_unsupported(engine, form)),
        None => Ok(()),
    }
}

fn method_of(command: &Command) -> String {
    serde_json::to_value(command)
        .ok()
        .and_then(|value| value["method"].as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// Whether the executor has a part in `command`; the others only read or change host state.
pub fn needs_executor(command: &Command) -> bool {
    matches!(route(&method_of(command)), Executor(_))
}

/// M04/M06: whether `command` may run in a space of `engine`, decided before anything acts,
/// and the operations its executor must offer. Chromium accepts everything: its own answers do
/// not change.
pub fn check_engine_command(
    engine: EngineName,
    command: &Command,
) -> Result<&'static [ExecutorOp], CommandError> {
    if engine == EngineName::Chromium {
        return Ok(&[]);
    }
    if !sensitive_data_certified(engine) {
        match command {
            Command::Create {
                profile: Some(_), ..
            } => return Err(sensitive_refused(engine, "a QA profile")),
            Command::Fill {
                credential: Some(_),
                ..
            } => return Err(sensitive_refused(engine, "fill with a stored credential")),
            _ => {}
        }
    }
    let method = method_of(command);
    match route(&method) {
        Sensitive => Err(sensitive_refused(engine, &method)),
        No => Err(capability_unsupported(engine, &method)),
        Host => supported_form(engine, command).map(|()| &[][..]),
        Executor(operations) => supported_form(engine, command).map(|()| operations),
    }
}

#[cfg(test)]
#[path = "engine_routing_tests.rs"]
mod tests;
