//! Which installed build runs. Pure: the store describes the builds, this decides.
//!
//! Never picks another engine than the one asked for, and never falls back to "no engine"
//! when one is installed but cannot run: that is an error with its reason.

use crate::descriptor::{Descriptor, Execution};
use crate::{CONTRACT_VERSION, EngineError, Host, Mode, Result};
use nautaz_protocol::EngineName;

/// What the store found in the folder of a registered build.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BuildState {
    Ready,
    /// Another Nautaz or engine version than the exact one this base runs.
    VersionMismatch {
        installed: String,
        required: String,
        /// The installed runtime is of the required CEF: updating is only the adapter.
        adapter_only: bool,
    },
    /// Files missing or changed.
    Incomplete {
        reason: String,
    },
    /// Another platform or contract.
    Unsupported {
        reason: String,
    },
}

impl BuildState {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Ready => "ready",
            Self::VersionMismatch { .. } => "versionMismatch",
            Self::Incomplete { .. } => "incomplete",
            Self::Unsupported { .. } => "unsupported",
        }
    }

    /// Why a build that is not [`BuildState::Ready`] cannot run.
    pub fn error(&self, engine: &str, build: &str) -> EngineError {
        match self {
            Self::Ready => EngineError::new("ENGINE_BUSY", format!("{engine} {build} is ready")),
            Self::VersionMismatch {
                installed,
                required,
                adapter_only,
            } => EngineError::new(
                "ENGINE_VERSION_MISMATCH",
                format!(
                    "the {engine} engine is for {installed}; this is {required}. Install the one of this version: nautaz engines install {engine}{}",
                    if *adapter_only {
                        " (it downloads only the small adapter: the installed runtime already has that CEF)"
                    } else {
                        ""
                    }
                ),
            ),
            Self::Incomplete { reason } => EngineError::new(
                "ENGINE_INCOMPLETE",
                format!("{engine} {build} is damaged: {reason}. Install its package again"),
            ),
            Self::Unsupported { reason } => EngineError::new(
                "ENGINE_PLATFORM_UNSUPPORTED",
                format!("{engine} {build} cannot run here: {reason}"),
            ),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub engine: EngineName,
    pub build_id: String,
    pub active: bool,
    pub modes: Vec<Mode>,
    pub state: BuildState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// The user's default for the mode.
    Preference,
    /// No default: Chromium, because it is installed.
    Recommended,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub engine: EngineName,
    pub build_id: String,
    pub source: Source,
}

/// Exact-version check of a package against this base (spec 055, E05).
pub fn compatibility(descriptor: &Descriptor, host: &Host) -> BuildState {
    let unsupported = |reason: String| BuildState::Unsupported { reason };
    if descriptor.platform != host.platform {
        return unsupported(format!(
            "it is for {}, this system is {}",
            descriptor.platform, host.platform
        ));
    }
    let contract = match descriptor.execution {
        Execution::Embedded => CONTRACT_VERSION,
        Execution::Executor => nautaz_protocol::EXECUTOR_CONTRACT,
    };
    if descriptor.contract_version != contract {
        return unsupported(format!(
            "its contract is version {}, this Nautaz uses {contract}",
            descriptor.contract_version
        ));
    }
    // An executor has no Nautaz core inside, but it is built and tested with one Nautaz.
    if descriptor.execution == Execution::Executor {
        if descriptor.nautaz_version == host.nautaz_version {
            return BuildState::Ready;
        }
        return BuildState::VersionMismatch {
            installed: format!(
                "Nautaz {} with {} {}",
                descriptor.nautaz_version, descriptor.engine, descriptor.version
            ),
            required: format!("Nautaz {}", host.nautaz_version),
            adapter_only: false,
        };
    }
    // The entrypoint carries the Nautaz core: another version would answer the user's
    // commands with other code than the base they installed.
    if descriptor.version != host.chromium_version
        || descriptor.nautaz_version != host.nautaz_version
    {
        let pair = |nautaz: &str, chromium: &str| format!("Nautaz {nautaz} with CEF {chromium}");
        return BuildState::VersionMismatch {
            installed: pair(&descriptor.nautaz_version, &descriptor.version),
            required: pair(&host.nautaz_version, &host.chromium_version),
            // Only the store knows whether a runtime is there.
            adapter_only: false,
        };
    }
    BuildState::Ready
}

/// The build for `mode`, or `None` when no engine was chosen and Chromium is not installed.
pub fn choose(
    preferred: Option<EngineName>,
    candidates: &[Candidate],
    mode: Mode,
) -> Result<Option<Choice>> {
    let engine = preferred.unwrap_or(EngineName::Chromium);
    let name = engine.as_str();
    let builds = || candidates.iter().filter(|c| c.engine == engine);
    let ready = |c: &&Candidate| c.state == BuildState::Ready;
    let Some(build) = builds()
        .filter(ready)
        .find(|c| c.active)
        .or_else(|| builds().find(ready))
    else {
        let Some(best) = builds().find(|c| c.active).or_else(|| builds().next()) else {
            return match preferred {
                None => Ok(None),
                Some(_) => Err(EngineError::new(
                    nautaz_protocol::ENGINE_NOT_INSTALLED,
                    format!(
                        "{name} is the default engine for {} but it is not installed; {}, or clear the choice with `nautaz engines default --unset`",
                        mode.as_str(),
                        nautaz_protocol::how_to_install(engine)
                    ),
                )),
            };
        };
        return Err(best.state.error(name, &best.build_id));
    };
    if !build.modes.contains(&mode) {
        return Err(EngineError::new(
            "ENGINE_MODE_UNSUPPORTED",
            format!(
                "the installed {name} does not work in {} mode",
                mode.as_str()
            ),
        ));
    }
    Ok(Some(Choice {
        engine,
        build_id: build.build_id.clone(),
        source: match preferred {
            Some(_) => Source::Preference,
            None => Source::Recommended,
        },
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use EngineName::{Chromium, Firefox};

    fn candidate(build: &str, active: bool, state: BuildState) -> Candidate {
        Candidate {
            engine: Chromium,
            build_id: build.into(),
            active,
            modes: Mode::ALL.to_vec(),
            state,
        }
    }

    fn mismatch() -> BuildState {
        BuildState::VersionMismatch {
            installed: "Nautaz 0.9.0".into(),
            required: "Nautaz 0.10.0".into(),
            adapter_only: false,
        }
    }

    fn incomplete() -> BuildState {
        BuildState::Incomplete {
            reason: "libcef.so is missing".into(),
        }
    }

    fn pick(preferred: Option<EngineName>, candidates: &[Candidate]) -> Option<(String, Source)> {
        choose(preferred, candidates, Mode::Headless)
            .unwrap()
            .map(|choice| (choice.build_id, choice.source))
    }

    fn code(preferred: Option<EngineName>, candidates: &[Candidate]) -> (&'static str, String) {
        let error = choose(preferred, candidates, Mode::Headless).unwrap_err();
        (error.code, error.message)
    }

    #[test]
    fn e02_no_engine_and_no_preference_means_no_engine() {
        assert_eq!(pick(None, &[]), None);
    }

    #[test]
    fn m18_without_a_preference_an_installed_chromium_is_used() {
        let one = [candidate("a", true, BuildState::Ready)];
        assert_eq!(pick(None, &one), Some(("a".into(), Source::Recommended)));
        assert_eq!(
            pick(Some(Chromium), &one),
            Some(("a".into(), Source::Preference))
        );
    }

    #[test]
    fn m03_a_preferred_engine_that_is_missing_is_an_error_not_a_switch() {
        let (error, message) = code(Some(Chromium), &[]);
        assert_eq!(error, "ENGINE_NOT_INSTALLED");
        assert!(
            message.contains("chromium") && message.contains("default"),
            "{message}"
        );
        let one = [candidate("a", true, BuildState::Ready)];
        let (error, message) = code(Some(Firefox), &one);
        assert_eq!(error, "ENGINE_NOT_INSTALLED");
        assert!(message.contains("firefox"), "{message}");
    }

    #[test]
    fn e05_only_incompatible_builds_name_both_versions() {
        for preferred in [None, Some(Chromium)] {
            let (error, message) = code(preferred, &[candidate("a", true, mismatch())]);
            assert_eq!(error, "ENGINE_VERSION_MISMATCH");
            assert!(
                message.contains("0.9.0") && message.contains("0.10.0"),
                "{message}"
            );
            assert!(
                message.ends_with(": nautaz engines install chromium"),
                "{message}"
            );
        }
    }

    #[test]
    fn e08_a_mismatch_says_when_only_the_adapter_is_needed() {
        let mut state = mismatch();
        let text = |state: &BuildState| state.error("chromium", "a").message;
        assert!(!text(&state).contains("adapter"), "{}", text(&state));
        if let BuildState::VersionMismatch { adapter_only, .. } = &mut state {
            *adapter_only = true;
        }
        assert!(
            text(&state).contains("adapter") && text(&state).contains("runtime"),
            "{}",
            text(&state)
        );
    }

    #[test]
    fn e08_a_kept_previous_build_that_matches_is_used_after_a_rollback() {
        let both = [
            candidate("new", true, mismatch()),
            candidate("old", false, BuildState::Ready),
        ];
        assert_eq!(pick(None, &both).unwrap().0, "old");
        let ready = [
            candidate("a", false, BuildState::Ready),
            candidate("b", true, BuildState::Ready),
        ];
        assert_eq!(pick(None, &ready).unwrap().0, "b", "the active one first");
    }

    #[test]
    fn e02_an_incomplete_folder_is_never_run_nor_ignored() {
        let (error, message) = code(None, &[candidate("a", true, incomplete())]);
        assert_eq!(error, "ENGINE_INCOMPLETE");
        assert!(message.contains("libcef.so"), "{message}");
    }

    #[test]
    fn m01_a_build_without_the_mode_is_refused_for_it() {
        let mut headless_only = candidate("a", true, BuildState::Ready);
        headless_only.modes = vec![Mode::Headless];
        let candidates = [headless_only];
        assert!(choose(None, &candidates, Mode::Headless).unwrap().is_some());
        assert_eq!(
            choose(None, &candidates, Mode::Desktop).unwrap_err().code,
            "ENGINE_MODE_UNSUPPORTED"
        );
    }

    #[test]
    fn e05_compatibility_is_exact_in_every_part() {
        let host = Host {
            nautaz_version: "0.10.0".into(),
            chromium_version: "154.0.34+g14c5a08+chromium-154.0.8037.98".into(),
            platform: "linux-x86_64".into(),
        };
        let base = crate::descriptor::tests::sample();
        let state = |pointer: &str, value: serde_json::Value| {
            let mut changed = base.clone();
            *changed.pointer_mut(pointer).unwrap() = value;
            compatibility(
                &Descriptor::parse(changed.to_string().as_bytes()).unwrap(),
                &host,
            )
        };
        assert_eq!(state("/contractVersion", 1.into()), BuildState::Ready);
        for (pointer, other) in [("/version", "153.0.1+x"), ("/nautazVersion", "0.10.1")] {
            let BuildState::VersionMismatch {
                installed,
                required,
                adapter_only: false,
            } = state(pointer, other.into())
            else {
                panic!("{pointer}");
            };
            assert!(installed.contains(other), "{installed}");
            assert!(
                required.contains("0.10.0") && required.contains("154.0.34"),
                "{required}"
            );
        }
        assert!(matches!(
            state("/platform", "linux-aarch64".into()),
            BuildState::Unsupported { .. }
        ));
        assert!(matches!(
            state("/contractVersion", 2.into()),
            BuildState::Unsupported { .. }
        ));
    }

    #[test]
    fn m16_an_executor_runs_only_with_its_own_nautaz_and_contract() {
        let host = Host {
            nautaz_version: "0.10.0".into(),
            // Not a Chromium: its version says nothing.
            chromium_version: "0".into(),
            platform: "linux-x86_64".into(),
        };
        let sample = crate::descriptor::tests::firefox();
        let state = |pointer: &str, value: serde_json::Value| {
            let mut changed = sample.clone();
            *changed.pointer_mut(pointer).unwrap() = value;
            let descriptor = Descriptor::parse(changed.to_string().as_bytes()).unwrap();
            compatibility(&descriptor, &host)
        };
        let contract = nautaz_protocol::EXECUTOR_CONTRACT;
        assert_eq!(
            state("/contractVersion", contract.into()),
            BuildState::Ready
        );
        for (pointer, other) in [
            ("/contractVersion", (contract + 1).into()),
            ("/platform", "linux-aarch64".into()),
        ] {
            assert!(
                matches!(state(pointer, other), BuildState::Unsupported { .. }),
                "{pointer}"
            );
        }
        let old = state("/nautazVersion", "0.9.0".into());
        let message = old.error("firefox", "a").message;
        assert_eq!(old.as_str(), "versionMismatch");
        for part in ["0.9.0", "0.10.0", "162.0.2"] {
            assert!(message.contains(part), "{message}");
        }
        assert!(!message.contains("CEF"), "{message}");
    }
}
