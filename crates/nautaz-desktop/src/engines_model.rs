//! Specs 055–057: pure model of Settings › «Motores web» (TDD): what the engine manager
//! answered, which actions are possible and why not, when a restart is offered, the phase
//! being shown and what a failure means in words.

use crate::engines_i18n::{EngKey as K, tr_eng, tr_eng_n};
use crate::i18n::Locale;
use crate::memory_ui::format_bytes;
use serde_json::{Value, json};

pub const CHROMIUM: &str = "chromium";
pub const FIREFOX: &str = "firefox";
/// The engines with packages, the recommended one first.
pub const ENGINES: [&str; 2] = [CHROMIUM, FIREFOX];
/// Engines a later version may offer (spec 047).
pub const UPCOMING: [(&str, &str); 2] = [("webkit", "WebKit"), ("servo", "Servo")];

/// `name` as one of [`ENGINES`].
pub fn known(name: &str) -> Option<&'static str> {
    ENGINES.into_iter().find(|engine| *engine == name)
}

pub fn title(engine: &str) -> &str {
    match engine {
        CHROMIUM => "Chromium",
        FIREFOX => "Firefox",
        other => other,
    }
}

/// [`tr_eng`] with `{engine}` replaced by the name of `engine`.
pub fn tr_of(locale: Locale, key: K, engine: &str) -> String {
    tr_eng(locale, key).replace("{engine}", title(engine))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Manage {
    /// Engines are separate packages in the user's folder.
    #[default]
    Managed,
    /// The full package.
    Included,
    Unsupported,
}

impl Manage {
    pub fn id(self) -> &'static str {
        match self {
            Manage::Managed => "managed",
            Manage::Included => "included",
            Manage::Unsupported => "unsupported",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Build {
    pub engine: String,
    pub id: String,
    pub version: String,
    pub modes: Vec<String>,
    pub active: bool,
    pub previous: bool,
    /// `ready`, `versionMismatch`, `incomplete` or `unsupported`.
    pub state: String,
    pub reason: Option<String>,
    pub in_use: bool,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Running {
    pub engine: String,
    pub build: Option<String>,
    pub version: String,
}

/// One answer of `EngineRequest::List`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Engines {
    pub manage: Manage,
    pub dir: Option<String>,
    pub builds: Vec<Build>,
    pub default_headless: Option<String>,
    pub default_desktop: Option<String>,
    /// Build the window would run on if it started now.
    pub next: Option<String>,
    pub running: Option<Running>,
    /// `false`: the system does not let the engines isolate their pages (spec 055, E18).
    pub isolates: bool,
    /// This Debian package replaced the one that had Chromium inside (E17).
    pub from_full: bool,
}

fn text(value: &Value) -> Option<String> {
    value.as_str().map(str::to_owned)
}

impl Engines {
    pub fn parse(list: &Value) -> Self {
        let builds = list["engines"].as_array().into_iter().flatten();
        Self {
            manage: match list["manage"].as_str() {
                Some("included") => Manage::Included,
                Some("unsupported") => Manage::Unsupported,
                _ => Manage::Managed,
            },
            dir: text(&list["dir"]),
            builds: builds
                .map(|build| Build {
                    engine: text(&build["engine"]).unwrap_or_default(),
                    id: text(&build["buildId"]).unwrap_or_default(),
                    version: text(&build["version"]).unwrap_or_default(),
                    modes: build["modes"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(text)
                        .collect(),
                    active: build["active"] == true,
                    previous: build["previous"] == true,
                    state: text(&build["state"]).unwrap_or_default(),
                    reason: text(&build["reason"]),
                    in_use: build["inUse"] == true,
                    size_bytes: build["sizeBytes"].as_u64().unwrap_or(0),
                })
                .collect(),
            default_headless: text(&list["defaults"]["headless"]),
            default_desktop: text(&list["defaults"]["desktop"]),
            next: text(&list["selected"]["desktop"]["buildId"]),
            running: list["running"].is_object().then(|| Running {
                engine: text(&list["running"]["engine"]).unwrap_or_default(),
                build: text(&list["running"]["buildId"]),
                version: text(&list["running"]["version"]).unwrap_or_default(),
            }),
            isolates: list["userNamespaces"] != false,
            from_full: list["replacedFullPackage"] == true,
        }
    }

    pub fn active(&self, engine: &str) -> Option<&Build> {
        let mut builds = self.builds.iter();
        builds.find(|build| build.engine == engine && build.active)
    }

    pub fn previous(&self, engine: &str) -> Option<&Build> {
        let mut builds = self.builds.iter();
        builds.find(|build| build.engine == engine && build.previous)
    }

    /// Whether this very window runs on `build`.
    pub fn runs(&self, build: &Build) -> bool {
        self.running.as_ref().is_some_and(|running| {
            running.engine == build.engine && running.build.as_deref() == Some(build.id.as_str())
        })
    }

    /// Who uses `build`, as the reason why it cannot be removed.
    pub fn usage(&self, build: &Build) -> Option<K> {
        if self.runs(build) {
            Some(K::WhyUsedHere)
        } else if build.engine != CHROMIUM {
            // Its process belongs to a space, of this window or of another Nautaz.
            build.in_use.then_some(K::WhyUsedSpace)
        } else {
            build.in_use.then_some(K::WhyUsedElsewhere)
        }
    }

    pub fn restart(&self) -> Option<Restart> {
        let next = self.next.as_deref()?;
        if self.manage != Manage::Managed {
            return None;
        }
        match &self.running {
            // It would end where this start did.
            None if !self.isolates => None,
            None => Some(Restart::First),
            Some(running) if running.build.as_deref() != Some(next) => Some(Restart::Switch),
            Some(_) => None,
        }
    }

    /// Why nothing that needs a browser works in a window without an engine.
    pub fn missing(&self) -> K {
        if self.restart().is_some() {
            K::NeedsRestart
        } else if self.active(CHROMIUM).is_some() {
            K::NeedsRepair
        } else if self.active(FIREFOX).is_some() {
            K::NeedsChromium
        } else {
            K::NeedsEngine
        }
    }

    /// Whether to explain where Chromium went.
    pub fn lost_chromium(&self) -> bool {
        self.from_full && self.running.is_none() && self.active(CHROMIUM).is_none()
    }

    /// What the person has to know before installing the first engine.
    pub fn before_installing(&self) -> K {
        match (self.isolates, self.lost_chromium()) {
            (false, _) => K::FailSandbox,
            (_, true) => K::FromFull,
            _ => K::EmptyBody,
        }
    }

    /// The engines that can be the default of `mode`, and the one chosen, if it is known.
    pub fn choices(&self, mode: &str) -> Vec<&'static str> {
        let chosen = self.default(mode);
        let ready = |engine: &&str| {
            self.active(engine).is_some_and(|build| {
                build.state == "ready" && build.modes.iter().any(|known| known == mode)
            })
        };
        ENGINES
            .into_iter()
            .filter(|engine| ready(engine) || chosen == Some(*engine))
            .collect()
    }

    pub fn default(&self, mode: &str) -> Option<&str> {
        match mode {
            "headless" => self.default_headless.as_deref(),
            _ => self.default_desktop.as_deref(),
        }
    }

    pub fn actions(&self, engine: &str, busy: bool) -> Actions {
        let gate = |why: Option<K>| match (busy, why) {
            (true, _) => Availability::Disabled(K::WhyBusy),
            (false, Some(why)) => Availability::Disabled(why),
            (false, None) => Availability::Enabled,
        };
        if self.manage != Manage::Managed {
            return Actions::hidden();
        }
        let Some(active) = self.active(engine) else {
            return Actions {
                install: gate(None),
                set_default: Availability::Disabled(K::WhyNotInstalled),
                ..Actions::hidden()
            };
        };
        let any_used = self
            .builds
            .iter()
            .filter(|build| build.engine == engine)
            .filter_map(|build| self.usage(build));
        // «This window» explains more than «another Nautaz».
        let used = any_used.max_by_key(|why| *why == K::WhyUsedHere);
        Actions {
            install: gate(None),
            verify: gate(None),
            rollback: match self.previous(engine) {
                Some(_) => gate(None),
                None => Availability::Hidden,
            },
            remove: gate(used),
            remove_previous: match self.previous(engine) {
                Some(previous) => gate(self.usage(previous)),
                None => Availability::Hidden,
            },
            set_default: gate((active.state != "ready").then_some(K::WhyNotReady)),
        }
    }
}

/// Why a restart is offered. Never done without the user's order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Restart {
    /// The window has no engine and the next start would.
    First,
    /// The next start uses another build.
    Switch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Availability {
    Hidden,
    Enabled,
    Disabled(K),
}

impl Availability {
    pub fn enabled(self) -> bool {
        self == Availability::Enabled
    }

    pub fn to_json(self) -> Value {
        match self {
            Availability::Hidden => Value::Null,
            Availability::Enabled => json!("enabled"),
            Availability::Disabled(why) => json!({"disabled": format!("{why:?}")}),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Actions {
    pub install: Availability,
    pub verify: Availability,
    pub rollback: Availability,
    pub remove: Availability,
    pub remove_previous: Availability,
    pub set_default: Availability,
}

impl Actions {
    fn hidden() -> Self {
        let hidden = Availability::Hidden;
        Self {
            install: hidden,
            verify: hidden,
            rollback: hidden,
            remove: hidden,
            remove_previous: hidden,
            set_default: hidden,
        }
    }

    pub fn to_json(self) -> Value {
        json!({
            "install": self.install.to_json(),
            "verify": self.verify.to_json(),
            "rollback": self.rollback.to_json(),
            "remove": self.remove.to_json(),
            "removePrevious": self.remove_previous.to_json(),
            "default": self.set_default.to_json(),
        })
    }
}

/// `154.0.34+g14c5a08+chromium-154.0.8037.98` as people know it: `154.0.8037.98`.
pub fn short_version(version: &str) -> &str {
    version
        .rsplit_once("chromium-")
        .map_or(version, |(_, chromium)| chromium)
}

pub fn modes_text(locale: Locale, modes: &[String]) -> String {
    let names: Vec<&str> = modes
        .iter()
        .map(|mode| match mode.as_str() {
            "headless" => tr_eng(locale, K::ModeHeadless),
            "desktop" => tr_eng(locale, K::ModeDesktop),
            other => other,
        })
        .collect();
    names.join(", ")
}

pub fn state_key(state: &str) -> K {
    match state {
        "ready" => K::StatusReady,
        "versionMismatch" => K::StatusMismatch,
        "unsupported" => K::StatusUnsupported,
        _ => K::StatusIncomplete,
    }
}

/// The package of the last review, ready to be shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preview {
    /// Names this review to the engine manager.
    pub id: u64,
    /// One of [`ENGINES`].
    pub engine: &'static str,
    pub version: String,
    /// `None`: a published package, whose descriptor is downloaded with it (spec 059).
    pub build: Option<String>,
    /// Bytes to download, if it was published.
    pub download: Option<u64>,
    pub key_id: String,
    pub modes: Vec<String>,
    /// `(part, bytes on disk, already installed)`.
    pub parts: Vec<(K, u64, bool)>,
    /// `(server, bytes)`, if it was published.
    pub origins: Vec<(String, u64)>,
    pub license: Option<String>,
    pub needed: u64,
    pub free: Option<u64>,
    pub active: Option<String>,
}

impl Preview {
    pub fn parse(result: &Value) -> Option<Self> {
        let parts = result["components"].as_array()?;
        Some(Self {
            id: result["preview"].as_u64()?,
            engine: known(result["engine"].as_str()?)?,
            version: text(&result["version"])?,
            build: text(&result["buildId"]),
            download: result["downloadBytes"].as_u64(),
            key_id: text(&result["keyId"])?,
            modes: result["modes"]
                .as_array()?
                .iter()
                .filter_map(text)
                .collect(),
            parts: parts
                .iter()
                .map(|part| {
                    let name = match part["role"].as_str() {
                        Some("adapter") => K::PartAdapter,
                        _ => K::PartRuntime,
                    };
                    let size = part["sizeBytes"].as_u64().unwrap_or(0);
                    (name, size, part["reused"] == true)
                })
                .collect(),
            origins: result["origins"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|origin| Some((text(&origin["host"])?, origin["bytes"].as_u64()?)))
                .collect(),
            license: text(&result["licenseUrl"]),
            needed: result["neededBytes"].as_u64()?,
            free: result["freeBytes"].as_u64(),
            active: text(&result["active"]),
        })
    }

    pub fn fits(&self) -> bool {
        self.free.is_none_or(|free| free >= self.needed)
    }

    /// `(label, value)` lines, in reading order.
    pub fn lines(&self, locale: Locale) -> Vec<(String, String)> {
        let label = |key| tr_eng(locale, key).to_owned();
        let version = short_version(&self.version).to_owned();
        let mut lines = vec![(label(K::Version), version)];
        lines.extend(self.build.clone().map(|build| (label(K::Build), build)));
        lines.push((label(K::Modes), modes_text(locale, &self.modes)));
        if let Some(bytes) = self.download {
            lines.push((label(K::Download), format_bytes(locale, bytes)));
        }
        if !self.origins.is_empty() {
            let origin = |(host, bytes): &(String, u64)| {
                format!("{host} ({})", format_bytes(locale, *bytes))
            };
            let origins: Vec<String> = self.origins.iter().map(origin).collect();
            lines.push((label(K::Origin), origins.join(", ")));
        }
        for (part, bytes, reused) in &self.parts {
            let value = if *reused {
                label(K::PartReused)
            } else {
                tr_eng_n(locale, K::PartNew, format_bytes(locale, *bytes))
            };
            lines.push((tr_of(locale, *part, self.engine), value));
        }
        lines.push((label(K::Needed), format_bytes(locale, self.needed)));
        lines.push((
            label(K::Free),
            self.free
                .map_or_else(|| label(K::FreeUnknown), |free| format_bytes(locale, free)),
        ));
        lines.push((label(K::SignedBy), self.key_id.clone()));
        if let Some(license) = &self.license {
            lines.push((label(K::License), license.clone()));
        }
        lines
    }
}

/// The work running on a worker thread (one at a time).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Work {
    Review,
    /// Spec 059: asks for the published package; downloads only its description.
    Find,
    Install,
    Verify,
    Rollback,
    Remove,
    RemovePrevious,
    Default,
}

impl Work {
    pub fn id(self) -> &'static str {
        match self {
            Work::Review => "review",
            Work::Find => "find",
            Work::Install => "install",
            Work::Verify => "verify",
            Work::Rollback => "rollback",
            Work::Remove => "remove",
            Work::RemovePrevious => "removePrevious",
            Work::Default => "default",
        }
    }

    /// Before the first phase arrives.
    pub fn first_phase(self) -> K {
        match self {
            Work::Review => K::PhaseReviewing,
            Work::Find => K::PhaseFinding,
            Work::Install | Work::Verify | Work::Rollback => K::PhaseVerifying,
            Work::Remove | Work::RemovePrevious => K::PhaseRemoving,
            Work::Default => K::PhaseSaving,
        }
    }

    /// What to show for a phase of the engine manager; `None`: nothing new to say.
    pub fn phase(self, name: &str) -> Option<K> {
        if name.starts_with("downloading") {
            return Some(K::PhaseDownloading);
        }
        Some(match name {
            // Announces the command itself when nobody is waited for.
            "waiting" => K::PhaseWaiting,
            "verifying" => K::PhaseVerifying,
            "extracting" => K::PhaseExtracting,
            "testing" => K::PhaseTesting,
            "activating" => K::PhaseActivating,
            "registering" | "cleaning" => K::PhaseCleaning,
            _ => return None,
        })
    }

    /// The sentence for a finished work with `engine`.
    pub fn done(self, locale: Locale, engine: &str, result: &Value) -> Option<String> {
        let freed = || format_bytes(locale, result["freedBytes"].as_u64().unwrap_or(0));
        Some(match self {
            Work::Review | Work::Find => return None,
            Work::Install if result["outcome"] == "alreadyInstalled" => {
                tr_of(locale, K::DoneAlready, engine)
            }
            Work::Install if engine != CHROMIUM => {
                let installed = tr_of(locale, K::DoneInstalled, engine);
                format!("{installed} {}", tr_eng(locale, K::DoneChooseIt))
            }
            Work::Install => tr_of(locale, K::DoneInstalled, engine),
            Work::Verify => tr_eng(locale, K::DoneVerified).into(),
            Work::Rollback => tr_eng(locale, K::DoneRolledBack).into(),
            Work::Remove => tr_of(locale, K::DoneRemoved, engine).replace("{n}", &freed()),
            Work::RemovePrevious => tr_eng_n(locale, K::DoneRemovedPrevious, freed()),
            Work::Default => tr_eng(locale, K::DoneDefault).into(),
        })
    }
}

/// A failure in words, with its technical detail (`CODE: message`) apart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub code: String,
    pub message: String,
    /// The engine the operation was about.
    pub engine: &'static str,
    /// The engine the operation was about is the one this window runs on.
    pub used_here: bool,
}

impl Failure {
    pub fn parse(error: &Value, engine: &'static str, used_here: bool) -> Self {
        Self {
            engine,
            code: text(&error["code"]).unwrap_or_else(|| "ENGINE_IO".into()),
            message: text(&error["message"]).unwrap_or_default(),
            used_here,
        }
    }

    /// `CODE: message`, as the process that could not start the engine printed it.
    pub fn from_line(line: &str) -> Self {
        let (code, message) = line.split_once(": ").unwrap_or(("ENGINE_IO", line));
        Self {
            code: code.into(),
            message: message.into(),
            engine: CHROMIUM,
            used_here: false,
        }
    }

    pub fn key(&self) -> K {
        match self.code.as_str() {
            "ENGINE_IN_USE" if self.engine != CHROMIUM => K::WhyUsedSpace,
            "ENGINE_IN_USE" if self.used_here => K::FailInUseHere,
            "ENGINE_IN_USE" => K::FailInUse,
            "ENGINE_SIGNATURE_INVALID" | "BAD_SIGNATURE" | "UNKNOWN_KEY" => K::FailSignature,
            // Spec 059: the download.
            "UPDATE_OFFLINE" | "UPDATE_SERVER" => K::FailOffline,
            "UPDATE_NOT_PUBLISHED" | "UPDATE_FILE_MISSING" => K::FailNotPublished,
            "CANCELLED" => K::FailCancelled,
            "ARTIFACT_HASH_MISMATCH" | "ARTIFACT_SIZE_MISMATCH" => K::FailHash,
            "UPDATE_DISK_FULL" => K::FailDisk,
            "ENGINE_KEY_INVALID" => K::FailKey,
            "ENGINE_HASH_MISMATCH" => K::FailHash,
            "ENGINE_PACKAGE_INVALID" | "ENGINE_PACKAGE_UNREADABLE" | "ENGINE_RUNTIME_MISSING" => {
                K::FailPackage
            }
            "ENGINE_DISK_FULL" => K::FailDisk,
            "ENGINE_HEALTHCHECK_FAILED" => K::FailHealth,
            "ENGINE_DEPENDENCY_MISSING" => K::FailDependency,
            "ENGINE_SANDBOX_UNAVAILABLE" => K::FailSandbox,
            "ENGINE_VERSION_MISMATCH" => K::FailVersion,
            "ENGINE_PLATFORM_UNSUPPORTED" => K::FailPlatform,
            "ENGINE_PREFERENCES_INVALID" => K::FailPreferences,
            "ENGINE_INCOMPLETE" => K::FailIncomplete,
            "ENGINE_PREVIEW_EXPIRED" => K::FailExpired,
            "NAUTAZ_RESTART_FAILED" => K::FailRestart,
            _ => K::FailOther,
        }
    }

    pub fn text(&self, locale: Locale) -> String {
        tr_of(locale, self.key(), self.engine)
    }

    pub fn detail(&self) -> String {
        format!("{}: {}", self.code, self.message)
    }
}

#[cfg(test)]
#[path = "engines_model_tests.rs"]
mod tests;
