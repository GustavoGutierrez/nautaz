//! Browser engines as optional components (specs 056 and 057): their names, what
//! `serve --require-engine` asks for, which commands need one, and the error when it is
//! missing. Pure; nothing here installs or loads an engine.

use super::*;
use serde_json::json;

/// Error code of anything that needs a browser engine this process does not have.
pub const ENGINE_NOT_INSTALLED: &str = "ENGINE_NOT_INSTALLED";

/// The engines Nautaz knows by name. Knowing a name does not mean it is available.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum EngineName {
    Chromium,
    Firefox,
    Webkit,
    Servo,
    /// The executor of the contract's own tests. No name selects it in a release build.
    Test,
}

impl EngineName {
    pub const ALL: [Self; 4] = [Self::Chromium, Self::Firefox, Self::Webkit, Self::Servo];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Chromium => "chromium",
            Self::Firefox => "firefox",
            Self::Webkit => "webkit",
            Self::Servo => "servo",
            Self::Test => "test",
        }
    }

    /// As people write it.
    pub fn title(self) -> &'static str {
        match self {
            Self::Chromium => "Chromium",
            Self::Firefox => "Firefox",
            Self::Webkit => "WebKit",
            Self::Servo => "Servo",
            Self::Test => "test",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        if cfg!(debug_assertions) && name == "test" {
            return Some(Self::Test);
        }
        Self::ALL.into_iter().find(|engine| engine.as_str() == name)
    }
}

/// Spec 057 (N05): what `serve --require-engine [name]` demands before starting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequiredEngine {
    /// No name given: any engine will do.
    Any,
    Named(EngineName),
}

/// Spec 057 (N04): whether `command` needs a browser engine. The match is exhaustive on
/// purpose (no `_` arm): a new command does not compile until someone classifies it here.
pub fn needs_engine(command: &Command) -> bool {
    match command {
        // Answered by the host, or a no-op without a window. `group` keeps its presets and
        // its (empty) list; opening members fails at their own `space.create`.
        Command::Capabilities
        | Command::List
        | Command::Cancel { .. }
        | Command::Crux { .. }
        | Command::Layout { .. }
        | Command::Artifacts(_)
        | Command::Connections(_)
        | Command::Profiles(_)
        | Command::Group(_)
        | Command::Shutdown => false,

        // Open a space, or act on one: without an engine there is none.
        Command::Create { .. }
        | Command::Close { .. }
        | Command::Navigate { .. }
        | Command::Status { .. }
        | Command::Resize { .. }
        | Command::Click { .. }
        | Command::Type { .. }
        | Command::Press { .. }
        | Command::Fill { .. }
        | Command::Clear { .. }
        | Command::Hover { .. }
        | Command::MouseMove { .. }
        | Command::Wheel { .. }
        | Command::Touch { .. }
        | Command::Drag { .. }
        | Command::Select { .. }
        | Command::ScrollTo { .. }
        | Command::ScrollBy { .. }
        | Command::Claim { .. }
        | Command::Release { .. }
        | Command::Back { .. }
        | Command::Forward { .. }
        | Command::Reload { .. }
        | Command::Scroll { .. }
        | Command::Screenshot { .. }
        | Command::Activity { .. }
        | Command::Metrics { .. }
        | Command::Consent { .. }
        | Command::Dialog { .. }
        | Command::Policy { .. }
        | Command::Upload { .. }
        | Command::Record { .. }
        | Command::Emulation { .. }
        | Command::Resources { .. }
        | Command::Console { .. }
        | Command::Assets { .. }
        | Command::Snapshot { .. }
        | Command::Find(_)
        | Command::Text(_)
        | Command::Html(_)
        | Command::Meta(_)
        | Command::Pdf(_)
        | Command::Expect(_)
        | Command::Canopy(_)
        | Command::Audit(_)
        | Command::Handoff(_)
        | Command::Route(_)
        | Command::Har(_)
        | Command::Trace(_)
        | Command::Storage(_)
        | Command::Evaluate(_)
        | Command::Insights(_)
        | Command::Heap(_)
        | Command::Login(_)
        | Command::Frames { .. }
        | Command::Evidence { .. }
        | Command::Wait { .. }
        | Command::Plan { .. }
        | Command::Act { .. } => true,

        // Some of their actions name no space (`memory {}`, `cookies sources`,
        // `state keyStatus`, `credentials list`), but the engine adapter is what answers
        // them today, so they are unavailable without it.
        Command::Memory { .. }
        | Command::Cookies(_)
        | Command::State(_)
        | Command::Credentials(_) => true,
    }
}

/// Where there are no engine packages, Chromium comes inside.
const FULL_PACKAGE: &str = "install the full Nautaz package, which includes Chromium";

/// Spec 056: the engines with packages of their own, and the only platform that has them.
pub const PACKAGED_ENGINES: &[EngineName] =
    if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        &[EngineName::Chromium, EngineName::Firefox]
    } else {
        &[]
    };

/// The command that installs `engine`, if there is a package of it for this system.
pub fn install_command(engine: EngineName) -> Option<String> {
    PACKAGED_ENGINES
        .contains(&engine)
        .then(|| format!("nautaz engines install {}", engine.as_str()))
}

/// How to get an engine that a command or the user named.
pub fn how_to_install(engine: EngineName) -> String {
    let title = engine.title();
    match (install_command(engine), engine) {
        // Spec 056 (from a file) and spec 059 (from the signed release).
        (Some(command), EngineName::Chromium) => format!(
            "install {title} with `{command}`, or from its package with `nautaz engines install --from <file>`, and restart Nautaz"
        ),
        (Some(command), _) => format!(
            "install {title} with `{command}`, or from its package with `nautaz engines install --from <file>`, in a Nautaz without a browser inside (the Debian package or nautaz-base)"
        ),
        (None, EngineName::Chromium) => FULL_PACKAGE.into(),
        (None, _) => format!("Nautaz has no {title} for this system"),
    }
}

/// Spec 057 (N04): the answer to a command that needs an engine when there is none.
pub fn engine_not_installed() -> CommandError {
    none_installed(EngineName::Chromium)
}

/// The same for this command: it says how to install the engine that it asks for.
pub fn engine_not_installed_for(command: &Command) -> CommandError {
    let asked = match command {
        Command::Create { engine, .. } => engine.as_deref().and_then(EngineName::parse),
        _ => None,
    };
    none_installed(asked.unwrap_or(EngineName::Chromium))
}

fn none_installed(engine: EngineName) -> CommandError {
    CommandError::new(
        ENGINE_NOT_INSTALLED,
        format!("no browser engine is installed; {}", how_to_install(engine)),
    )
    .with_details(json!({"suggestedCommand": install_command(engine)}))
}

/// Spec 057 (N05): the startup check of `--require-engine` against the engines this
/// process can use.
pub fn check_required_engine(
    required: Option<RequiredEngine>,
    installed: &[EngineName],
) -> Result<(), CommandError> {
    match required {
        None => Ok(()),
        Some(RequiredEngine::Any) if !installed.is_empty() => Ok(()),
        Some(RequiredEngine::Named(engine)) if installed.contains(&engine) => Ok(()),
        Some(RequiredEngine::Named(engine))
            if engine != EngineName::Chromium || !installed.is_empty() =>
        {
            Err(CommandError::new(
                ENGINE_NOT_INSTALLED,
                format!(
                    "the {} engine is not installed; {}",
                    engine.as_str(),
                    how_to_install(engine)
                ),
            )
            .with_details(json!({
                "engine": engine,
                "installed": installed,
                "suggestedCommand": install_command(engine),
            })))
        }
        Some(_) => Err(engine_not_installed()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn command(method: &str, params: serde_json::Value) -> Command {
        serde_json::from_value(json!({"method": method, "params": params})).unwrap()
    }

    #[test]
    fn n04_host_commands_need_no_engine() {
        for command in [
            serde_json::from_value(json!({"method": "capabilities"})).unwrap(),
            serde_json::from_value(json!({"method": "space.list"})).unwrap(),
            serde_json::from_value(json!({"method": "shutdown"})).unwrap(),
            command("cancel", json!({})),
            command("layout", json!({"action": "status"})),
            command("crux", json!({"origin": "https://example.com"})),
            command("artifacts", json!({"action": "dirs"})),
            command("connections", json!({"action": "list"})),
            command("profiles", json!({"action": "list"})),
            command("group", json!({"action": "presets"})),
        ] {
            assert!(!needs_engine(&command), "{command:?}");
        }
    }

    #[test]
    fn n04_spaces_and_what_depends_on_them_need_an_engine() {
        for command in [
            command("space.create", json!({})),
            command("space.close", json!({"space": "s"})),
            command(
                "navigate",
                json!({"space": "s", "url": "https://example.com"}),
            ),
            command("status", json!({"space": "s"})),
            command("screenshot", json!({"space": "s"})),
            command("activity", json!({"space": "s"})),
            command("handoff", json!({"space": "s", "action": "status"})),
            command(
                "wait",
                json!({"space": "s", "condition": {"kind": "handoff"}}),
            ),
            command("cookies", json!({"action": "sources"})),
            command("memory", json!({})),
            command("plan", json!({"space": "s", "steps": [{"op": "pdf"}]})),
        ] {
            assert!(needs_engine(&command), "{command:?}");
        }
    }

    #[test]
    fn n04_the_error_is_typed_and_only_suggests_commands_that_exist() {
        for (engine, command) in [
            ("chromium", "nautaz engines install chromium"),
            ("firefox", "nautaz engines install firefox"),
        ] {
            let create = json!({"method": "space.create", "params": {"engine": engine}});
            let create: Command = serde_json::from_value(create).unwrap();
            let error = engine_not_installed_for(&create);
            // Null where there are no engine packages: that command would not exist.
            let expected = (!PACKAGED_ENGINES.is_empty()).then_some(command);
            assert_eq!(error.details.unwrap()["suggestedCommand"], json!(expected));
        }
        let error = engine_not_installed();
        assert_eq!(error.code, "ENGINE_NOT_INSTALLED");
        // Specs 056 and 059: from the release or from a file, and only where engine
        // packages exist.
        let packaged = cfg!(all(target_os = "linux", target_arch = "x86_64"));
        let full = error.message.contains("full Nautaz package");
        assert_eq!(full, !packaged, "{error}");
        for command in [
            "`nautaz engines install chromium`",
            "`nautaz engines install --from <file>`",
        ] {
            assert_eq!(error.message.contains(command), packaged, "{error}");
        }
    }

    #[test]
    fn n05_required_engine_none_any_match_and_other() {
        use EngineName::{Chromium, Firefox};
        use RequiredEngine::{Any, Named};
        let code = |required, installed: &[EngineName]| {
            check_required_engine(required, installed)
                .err()
                .map(|error| error.code)
        };
        let missing = Some("ENGINE_NOT_INSTALLED".to_string());
        assert_eq!(code(None, &[]), None);
        assert_eq!(code(Some(Any), &[]), missing);
        assert_eq!(code(Some(Named(Chromium)), &[]), missing);
        assert_eq!(code(Some(Any), &[Chromium]), None);
        assert_eq!(code(Some(Named(Chromium)), &[Chromium]), None);
        assert_eq!(code(Some(Named(Firefox)), &[Chromium]), missing);
        // Each one with its own way out, never another engine's.
        for (engine, installed) in [
            (Firefox, &[][..]),
            (Firefox, &[Chromium]),
            (Chromium, &[Firefox]),
        ] {
            let error = check_required_engine(Some(Named(engine)), installed).unwrap_err();
            assert!(error.message.contains(engine.title()), "{error}");
            let command = install_command(engine);
            let details = error.details.unwrap();
            assert_eq!(details["suggestedCommand"], json!(command));
            assert_eq!(command.is_some(), !PACKAGED_ENGINES.is_empty());
            if let Some(command) = command {
                assert!(command.ends_with(engine.as_str()));
                assert!(error.message.contains(&command), "{}", error.message);
            }
        }
        let error = check_required_engine(Some(Named(Firefox)), &[Chromium]).unwrap_err();
        assert!(error.message.contains("firefox"), "{error}");
        // The full package has no Firefox either: do not send anyone there for it.
        assert!(!error.message.contains("install the full"), "{error}");
    }

    #[test]
    fn n05_engine_names_round_trip() {
        for engine in EngineName::ALL {
            assert_eq!(EngineName::parse(engine.as_str()), Some(engine));
        }
        assert_eq!(EngineName::parse("Chromium"), None);
        assert_eq!(EngineName::parse("cef"), None);
    }
}
