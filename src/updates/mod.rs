//! Spec 059: looks for a new release and installs it when the person approves.
//!
//! This composition root joins what decides (`nautaz-update`), what downloads
//! (`nautaz-download`) and what installs the engine (`nautaz-engines`). Two callers can give
//! the order: `nautaz update install` in a terminal ([`cli`]) and the window's button
//! ([`window`]). No protocol command, socket request or MCP tool reaches this module; they
//! only read [`nautaz_runtime::update_notice`].

// Outside Linux and macOS this only looks for a release and opens the download page.
#![cfg_attr(not(unix), allow(dead_code, unused_imports))]

pub mod cli;
#[cfg(unix)]
mod deb;
#[cfg(unix)]
pub mod engine;
#[cfg(unix)]
mod files;
#[cfg(unix)]
mod install;
#[cfg(unix)]
mod setup;
#[cfg(all(test, unix))]
mod tests;
pub mod watch;
#[cfg(all(unix, feature = "window"))]
pub use {files::Downloads, install::clean};
#[cfg(feature = "window")]
pub mod window;

use nautaz_protocol::EngineName;
use nautaz_update::fetch::Fetch;
use nautaz_update::installed::{self, Copy, Facts, Variant};
use nautaz_update::release::{self, DOWNLOAD_PAGE, Offer, Release, RemoteFile, VerifiedRelease};
use nautaz_update::settings::{self, Settings};
use nautaz_update::trusted::{self, VerifyingKey};
use nautaz_update::version::Version;
use nautaz_update::{Result, UpdateError, current_platform};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// The base this process took over from (spec 055): the copy that gets updated.
static BASE: OnceLock<PathBuf> = OnceLock::new();

pub fn set_base(base: PathBuf) {
    let _ = BASE.set(base);
}

/// The `nautaz` the user runs.
fn executable() -> Option<PathBuf> {
    let path = match BASE.get() {
        Some(base) => base.clone(),
        None => std::env::current_exe().ok()?,
    };
    // An update may have deleted it since; its path still says which copy this is.
    let path = PathBuf::from(
        path.to_string_lossy()
            .trim_end_matches(" (deleted)")
            .to_owned(),
    );
    Some(std::fs::canonicalize(&path).unwrap_or(path))
}

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

#[cfg(unix)]
fn is_root() -> bool {
    // SAFETY: plain syscall without arguments.
    unsafe { libc::geteuid() == 0 }
}

/// This copy of Nautaz and where it keeps what it knows about updates.
pub struct Installation {
    pub version: Version,
    pub copy: Copy,
    pub keys: Vec<VerifyingKey>,
    pub settings: Option<PathBuf>,
    /// Folder for the downloads.
    pub cache: Option<PathBuf>,
    /// Folder of the engines, for the light variant.
    pub engines: Option<PathBuf>,
}

/// A signed release and what it is for this copy.
pub struct Found {
    pub release: VerifiedRelease,
    /// As downloaded, for the privileged step to verify again.
    #[cfg_attr(not(unix), allow(dead_code))]
    pub envelope: Vec<u8>,
    pub offer: Offer,
}

/// What an update downloads and writes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub file: RemoteFile,
    /// The engines of the new version, one for each that this copy has installed.
    pub engines: Vec<EnginePlan>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnginePlan {
    pub engine: EngineName,
    pub version: String,
    pub descriptor: RemoteFile,
    /// `(role, file)` of the parts not installed yet.
    pub missing: Vec<(String, RemoteFile)>,
    pub reused: Vec<String>,
}

impl EnginePlan {
    fn files(&self) -> impl Iterator<Item = &RemoteFile> {
        std::iter::once(&self.descriptor).chain(self.missing.iter().map(|(_, file)| file))
    }
    pub fn download_bytes(&self) -> u64 {
        self.files().map(|file| file.size).sum()
    }
    pub fn disk_bytes(&self) -> u64 {
        self.missing.iter().map(|(_, file)| file.on_disk()).sum()
    }

    /// `(host, bytes)` of each server the files come from, in order.
    pub fn origins(&self) -> Vec<(String, u64)> {
        let mut origins: Vec<(String, u64)> = Vec::new();
        for file in self.files() {
            let host = file.url.split('/').nth(2).unwrap_or_default();
            match origins.iter_mut().find(|(known, _)| known == host) {
                Some((_, bytes)) => *bytes += file.size,
                None => origins.push((host.into(), file.size)),
            }
        }
        origins
    }

    /// `Chromium (adapter)`: what of it is downloaded.
    #[cfg_attr(not(unix), allow(dead_code))]
    fn summary(&self) -> String {
        let parts: Vec<&str> = self.missing.iter().map(|(role, _)| role.as_str()).collect();
        let parts = match parts.as_slice() {
            [] => "already downloaded".into(),
            parts => parts.join(" and "),
        };
        format!("{} ({parts})", self.engine.title())
    }

    fn describe(&self) -> Value {
        json!({
            "name": self.engine,
            "version": self.version,
            "download": self.missing.iter().map(|(role, _)| role).collect::<Vec<_>>(),
            "reused": self.reused,
        })
    }
}

impl Plan {
    fn files(&self) -> impl Iterator<Item = &RemoteFile> {
        std::iter::once(&self.file).chain(self.engines.iter().flat_map(EnginePlan::files))
    }
    pub fn download_bytes(&self) -> u64 {
        self.files().map(|file| file.size).sum()
    }
}

/// Why this copy cannot be updated from here, and what the person can do instead.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Obstacle {
    pub code: &'static str,
    pub message: String,
    pub command: Option<String>,
}

impl Obstacle {
    fn error(&self) -> UpdateError {
        let mut message = self.message.clone();
        if let Some(command) = &self.command {
            message = format!("{message}: {command}");
        }
        UpdateError::new(self.code, message)
    }
}

impl Installation {
    pub fn current() -> Self {
        let var = |name: &str| std::env::var_os(name).map(PathBuf::from);
        let (appimage, appdir) = (var("APPIMAGE"), var("APPDIR"));
        let copy = installed::detect(&Facts {
            os: std::env::consts::OS,
            arch: std::env::consts::ARCH,
            executable: executable().as_deref(),
            appimage: appimage.as_deref(),
            appdir: appdir.as_deref(),
            is_file: &|path| path.is_file(),
            read_link: &|path| std::fs::read_link(path).ok(),
        });
        #[allow(unused_mut)]
        let mut this = Self {
            version: Version::parse(env!("CARGO_PKG_VERSION")).expect("the crate has a version"),
            copy,
            keys: trusted::release_keys(),
            settings: settings::path(&env),
            cache: cache_dir(&env),
            engines: None,
        };
        #[cfg(unix)]
        {
            this.engines = nautaz_engines::store::default_root(&env);
            // `sudo` may keep the user's HOME: root leaves nothing of its own there.
            if is_root() {
                // And the engines are of each user: root neither reads nor writes them.
                this.engines = None;
                this.settings = Some(deb::STATE_DIR.into())
                    .map(|dir: PathBuf| dir.join(settings::SETTINGS_FILE));
                this.cache = Some(Path::new(deb::STATE_DIR).join("downloads"));
            }
        }
        this
    }

    pub fn load_settings(&self) -> Result<Settings> {
        self.settings
            .as_deref()
            .map_or_else(|| Ok(Settings::default()), Settings::load)
    }

    pub fn change_settings(&self, change: impl FnOnce(&mut Settings)) -> Result<Settings> {
        let path = self.settings.as_deref().ok_or_else(|| {
            UpdateError::new(
                "UPDATE_IO",
                "no folder for the settings: set HOME, XDG_CONFIG_HOME or NAUTAZ_CONFIG_DIR",
            )
        })?;
        let mut settings = Settings::load(path)?;
        let before = settings.clone();
        change(&mut settings);
        if settings != before {
            settings.save(path)?;
        }
        Ok(settings)
    }

    /// Downloads, verifies and judges `latest.json`. Nothing else is downloaded.
    pub fn look(&self, fetch: &dyn Fetch) -> Result<Found> {
        let settings = self.load_settings()?;
        let envelope = fetch.release()?;
        let verified = release::verify(&envelope, &self.keys)?;
        // The installed version was published too.
        let seen = settings.seen().filter(|seen| *seen > self.version);
        release::accept(&verified.release, seen.as_ref())?;
        let version = verified.release.version()?;
        if settings.seen().is_none_or(|seen| version > seen)
            && let Err(error) = self.change_settings(|settings| {
                settings.remember(&version);
            })
        {
            tracing::warn!(%error, "the version seen was not saved");
        }
        Ok(Found {
            offer: release::offer(
                &verified.release,
                &self.version,
                settings.skipped.as_deref(),
            )?,
            release: verified,
            envelope,
        })
    }

    /// What `release` would download for this copy: always its own variant, and in the light
    /// one also the engines it has, all of them: an engine only runs with its own version, so
    /// a release that lacks one is not installed.
    pub fn plan(&self, release: &Release) -> Result<Plan> {
        let missing = |what: &str| {
            UpdateError::new(
                "UPDATE_FILE_MISSING",
                format!("the release {} has no {what}", release.version),
            )
        };
        let id = self
            .copy
            .file_id()
            .ok_or_else(|| missing("file for this copy"))?;
        let file = release.file(id).ok_or_else(|| missing(id))?.clone();
        let installed = match self.copy.variant() {
            Variant::Light => self.installed_engines()?,
            _ => Vec::new(),
        };
        let engines = installed
            .into_iter()
            .map(|engine| self.engine_plan(release, engine, false))
            .collect::<Result<_>>()?;
        Ok(Plan { file, engines })
    }

    #[cfg(unix)]
    fn installed_engines(&self) -> Result<Vec<EngineName>> {
        let Some(store) = self.store()? else {
            return Ok(Vec::new());
        };
        let registry = store.registry().map_err(engine_error)?;
        Ok(EngineName::ALL
            .into_iter()
            .filter(|engine| registry.engines.contains_key(engine.as_str()))
            .collect())
    }

    #[cfg(not(unix))]
    fn installed_engines(&self) -> Result<Vec<EngineName>> {
        Ok(Vec::new())
    }

    #[cfg(unix)]
    fn store(&self) -> Result<Option<nautaz_engines::store::Store>> {
        match self.engines.as_deref() {
            Some(root) => nautaz_engines::store::Store::open(root).map_err(engine_error),
            None => Ok(None),
        }
    }

    /// `verify`: hash what is installed too, so a damaged part is downloaded again.
    pub fn engine_plan(
        &self,
        release: &Release,
        name: EngineName,
        verify: bool,
    ) -> Result<EnginePlan> {
        let platform = current_platform();
        let engine = release.engine(name.as_str(), &platform).ok_or_else(|| {
            UpdateError::new(
                "UPDATE_FILE_MISSING",
                format!(
                    "the release {} has no {} for {platform}",
                    release.version,
                    name.title()
                ),
            )
        })?;
        #[cfg(unix)]
        let store = self.store()?;
        #[cfg(unix)]
        let installed = |id: &str| {
            store.as_ref().is_some_and(|store| {
                store.component_dir(id).is_dir() && (!verify || store.component_intact(id))
            })
        };
        #[cfg(not(unix))]
        let _ = verify;
        #[cfg(not(unix))]
        let installed = |_: &str| false;
        let (reused, missing): (Vec<_>, Vec<_>) = engine
            .components
            .iter()
            .partition(|component| installed(&component.id));
        Ok(EnginePlan {
            engine: name,
            version: engine.version.clone(),
            descriptor: engine.descriptor.clone(),
            missing: missing
                .into_iter()
                .map(|component| (component.role.clone(), component.file.clone()))
                .collect(),
            reused: reused
                .into_iter()
                .map(|component| component.role.clone())
                .collect(),
        })
    }

    /// What stops this process from updating this copy.
    pub fn obstacle(&self) -> Option<Obstacle> {
        let by_hand = |message: &str| Obstacle {
            code: "UPDATE_BY_HAND",
            message: message.into(),
            command: None,
        };
        #[cfg(unix)]
        let no_permission = |path: &Path| {
            (!files::writable(path)).then(|| Obstacle {
                code: "UPDATE_NO_PERMISSION",
                message: format!(
                    "this user cannot write in {}; ask its owner to run this",
                    path.display()
                ),
                command: Some("nautaz update install".into()),
            })
        };
        #[cfg(unix)]
        let not_as_root = || {
            is_root().then(|| Obstacle {
                code: "UPDATE_AS_ITS_USER",
                message: "the new version is tested before using it, and its browser does not run as root; repeat as the user who runs Nautaz, without sudo".into(),
                command: Some("nautaz update install".into()),
            })
        };
        match &self.copy {
            #[cfg(unix)]
            Copy::AppImage { path } => {
                not_as_root().or_else(|| no_permission(path.parent().unwrap_or(path)))
            }
            #[cfg(unix)]
            Copy::Managed { root, .. } => not_as_root().or_else(|| no_permission(root)),
            #[cfg(unix)]
            Copy::Deb { .. } => (!is_root() && !deb::can_ask()).then(|| Obstacle {
                code: "UPDATE_NEEDS_ROOT",
                message: "the Debian package belongs to the system and here nothing can ask for permission; run this as root".into(),
                command: Some("nautaz update install".into()),
            }),
            Copy::Unpacked { dir, .. } => Some(Obstacle {
                code: "UPDATE_BY_HAND",
                message: "this is an unpacked package that nothing manages; turn it into an installation that updates itself with this".into(),
                command: Some(format!(
                    "{} update setup",
                    dir.join("bin/nautaz").display()
                )),
            }),
            Copy::Development => Some(by_hand("this Nautaz was built from source; update the source and build it again")),
            _ => Some(by_hand("Nautaz does not know how this copy was installed; download the new version by hand")),
        }
    }

    /// The answer of `nautaz update check` and what the window shows.
    pub fn describe(&self, found: &Found) -> Value {
        let release = &found.release.release;
        let obstacle = self.obstacle();
        let plan = self.plan(release);
        let mut value = json!({
            "current": self.version.to_string(),
            "latest": release.version,
            "available": found.offer != Offer::UpToDate,
            "skipped": found.offer == Offer::Skipped,
            "publishedAt": release.published_at,
            "notes": release.notes,
            "keyId": found.release.key_id,
            "copy": {"kind": self.copy.kind(), "variant": self.copy.variant().as_str()},
            "page": DOWNLOAD_PAGE,
        });
        if found.offer == Offer::UpToDate {
            return value;
        }
        let blocked = if found.offer == Offer::TooOld {
            Some(too_old(release))
        } else {
            obstacle.or_else(|| {
                plan.as_ref().err().map(|error| Obstacle {
                    code: error.code,
                    message: error.message.clone(),
                    command: None,
                })
            })
        };
        value["install"] = match &blocked {
            None => json!({"ready": true, "command": "nautaz update install"}),
            Some(why) => json!({
                "ready": false,
                "code": why.code,
                "reason": why.message,
                "command": why.command,
            }),
        };
        if let Ok(plan) = &plan {
            value["downloadBytes"] = json!(plan.download_bytes());
            let engines: Vec<Value> = plan.engines.iter().map(EnginePlan::describe).collect();
            // `engine`: only Chromium, as 0.11.0 wrote it.
            value["engine"] = json!(engines.iter().find(|it| it["name"] == "chromium"));
            value["engines"] = json!(engines);
        }
        value
    }
}

fn too_old(release: &Release) -> Obstacle {
    Obstacle {
        code: "UPDATE_TOO_OLD",
        message: format!(
            "{} updates by itself only from {} on; download it by hand",
            release.version, release.min_compatible_version
        ),
        command: None,
    }
}

#[cfg(unix)]
fn engine_error(error: nautaz_engines::EngineError) -> UpdateError {
    UpdateError::new(error.code, error.message)
}

/// `$XDG_CACHE_HOME/nautaz/updates` or `~/.cache/nautaz/updates`.
fn cache_dir(get: &dyn Fn(&str) -> Option<String>) -> Option<PathBuf> {
    let non_empty = |name: &str| get(name).filter(|value| !value.trim().is_empty());
    let base = non_empty("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
        .or_else(|| non_empty("HOME").map(|home| PathBuf::from(home).join(".cache")))?;
    Some(base.join("nautaz").join("updates"))
}

/// Steps the person sees.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Downloading,
    Verifying,
    /// The new version, and its engine, run once before anything changes.
    Testing,
    Installing,
}

impl Step {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Downloading => "downloading",
            Self::Verifying => "verifying",
            Self::Testing => "testing",
            Self::Installing => "installing",
        }
    }
}

/// `(step, bytes done, bytes in total)`; the bytes only while downloading.
pub type Progress<'a> = &'a mut dyn FnMut(Step, u64, u64);

/// Debug builds only: ends the process as a kill would when `at` starts, for the tests of
/// what a cut leaves behind.
#[cfg(unix)]
fn cut(at: &str) {
    #[cfg(debug_assertions)]
    if env("NAUTAZ_TEST_UPDATE_CUT").as_deref() == Some(at) {
        // SAFETY: signals this process only.
        unsafe { libc::kill(libc::getpid(), libc::SIGKILL) };
    }
    let _ = at;
}

/// What runs after the update: the new version of this copy, or this same program.
#[cfg(feature = "window")]
pub fn restart_command() -> Option<PathBuf> {
    let copy = Installation::current().copy;
    copy.command()
        .filter(|command| command.exists())
        .or_else(executable)
}
