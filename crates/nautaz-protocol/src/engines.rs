//! Browser engines as optional components (specs 056 and 057): their names, what
//! `serve --require-engine` asks for, which commands need one, and the error when it is
//! missing. Pure; nothing here installs or loads an engine.

use super::*;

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

/// The full Nautaz package includes Chromium and no other engine.
const FULL_PACKAGE: &str = "install the full Nautaz package, which includes Chromium";

/// Spec 056: engine packages exist for this platform only, and are installed from a file
/// or, since spec 059, from the signed release of this version.
const FROM_FILE: Option<&str> = if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
    Some(
        "install Chromium with `nautaz engines install chromium`, or from its package with `nautaz engines install --from <file>`, and restart Nautaz",
    )
} else {
    None
};

/// Spec 057 (N04): the answer to a command that needs an engine when there is none.
pub fn engine_not_installed() -> CommandError {
    let how = match FROM_FILE {
        Some(from_file) => format!("{from_file}, or {FULL_PACKAGE}"),
        None => FULL_PACKAGE.into(),
    };
    CommandError::new(
        ENGINE_NOT_INSTALLED,
        format!("no browser engine is installed; {how}"),
    )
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
        Some(RequiredEngine::Any | RequiredEngine::Named(EngineName::Chromium)) => {
            Err(engine_not_installed())
        }
        Some(RequiredEngine::Named(engine)) => Err(CommandError::new(
            ENGINE_NOT_INSTALLED,
            format!(
                "the {} engine is not installed; the only engine Nautaz has packages for is Chromium",
                engine.as_str()
            ),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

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
        let error = engine_not_installed();
        assert_eq!(error.code, "ENGINE_NOT_INSTALLED");
        assert!(error.message.contains("full Nautaz package"), "{error}");
        // Specs 056 and 059: from the release or from a file, and only where engine
        // packages exist.
        let packaged = cfg!(all(target_os = "linux", target_arch = "x86_64"));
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
