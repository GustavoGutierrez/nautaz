//! Side-by-side install with symlink swap and rollback (Unix).
//!
//! On other platforms `apply`/`rollback`/`status` return `UNSUPPORTED_PLATFORM`, so the
//! layout helpers below are only used on Unix.
#![cfg_attr(not(unix), allow(dead_code))]
//!
//! Layout under `--root`:
//!
//! ```text
//! <root>/versions/<version>/        extracted bundle (VERSION, bin/, lib/, share/)
//! <root>/versions/<version>/.nautaz-update.json   verified manifest of that install
//! <root>/current  -> versions/<v>   what `bin/nautaz` users run
//! <root>/previous -> versions/<old> kept for rollback
//! <root>/.update.lock               one apply/rollback at a time
//! <root>/.update-journal.json       present only while an apply is between swap and decision
//! ```
//!
//! `apply` verifies signature, artifact and policy before touching the install, extracts to a
//! staging directory, swaps `current` atomically (symlink + rename), runs the health check and
//! either commits (prunes versions other than current/previous) or restores both links and
//! deletes the new version.

use crate::manifest::Manifest;
use crate::policy::HealthOutcome;
use crate::version::Version;
use crate::{Result, UpdateError};
use ed25519_dalek::VerifyingKey;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const VERSION_FILE: &str = "VERSION";
pub const INSTALLED_MANIFEST: &str = ".nautaz-update.json";
pub const BUNDLED_HEALTH_CHECK: &str = "bin/nautaz-healthcheck";
const JOURNAL_SCHEMA: &str = "nautaz.update.journal/v1";

#[derive(Debug, Clone)]
pub struct Layout {
    pub root: PathBuf,
}

impl Layout {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }
    pub fn versions(&self) -> PathBuf {
        self.root.join("versions")
    }
    pub fn current(&self) -> PathBuf {
        self.root.join("current")
    }
    pub fn previous(&self) -> PathBuf {
        self.root.join("previous")
    }
    fn lock(&self) -> PathBuf {
        self.root.join(".update.lock")
    }
    fn journal(&self) -> PathBuf {
        self.root.join(".update-journal.json")
    }
}

/// How the new install is checked after the swap.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HealthCheck {
    /// `<root>/current/bin/nautaz-healthcheck` from the new bundle (default).
    Bundled,
    /// `sh -c <command>`; `NAUTAZ_UPDATE_CURRENT`, `NAUTAZ_UPDATE_ROOT` and
    /// `NAUTAZ_UPDATE_VERSION` are set.
    Command(String),
    /// Explicit `--no-health-check`.
    Skip,
}

#[derive(Debug, Clone)]
pub struct ApplyOptions {
    pub root: PathBuf,
    pub envelope: PathBuf,
    pub artifact: PathBuf,
    pub keys: Vec<VerifyingKey>,
    pub platform: String,
    pub health: HealthCheck,
    pub health_timeout: Duration,
}

/// Spec 059: an install whose manifest was verified by the caller (`latest.json`).
pub struct InstallRequest<'a> {
    pub root: &'a Path,
    pub manifest: &'a Manifest,
    pub artifact: &'a Path,
    pub platform: &'a str,
    pub health: HealthCheck,
    pub health_timeout: Duration,
    /// Runs with the new version in `versions/<v>` and the old one still current: what fails
    /// here changes nothing.
    pub prepare: &'a mut dyn FnMut(&Path) -> Result<()>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ApplyOutcome {
    Installed,
    UpToDate,
    RolledBack,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplyReport {
    pub outcome: ApplyOutcome,
    pub version: String,
    pub previous: Option<String>,
    pub health: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    pub removed: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RollbackReport {
    /// `rolledBack` (manual, current -> previous) or `recovered` (interrupted apply undone).
    pub outcome: String,
    pub from: Option<String>,
    pub to: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SlotView {
    pub version: String,
    pub dir: String,
    pub min_compatible_version: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StatusReport {
    pub root: String,
    pub current: Option<SlotView>,
    pub previous: Option<SlotView>,
    pub versions: Vec<String>,
    pub interrupted: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
struct Journal {
    schema: String,
    from_current: Option<PathBuf>,
    from_previous: Option<PathBuf>,
    to: String,
}

#[derive(Debug, Clone)]
pub struct Installed {
    pub version: Version,
    pub dir: PathBuf,
    pub manifest: Option<Manifest>,
}

/// Set by `bin/nautaz` to the library directory it prepended to `LD_LIBRARY_PATH`.
pub const LAUNCHER_LIB_ENV: &str = "NAUTAZ_LAUNCHER_LIB";

/// `LD_LIBRARY_PATH` for the health check: without the running bundle's own library
/// directory, so the candidate never loads the old `libcef.so`. `None` means unset it.
pub fn child_library_path(current: Option<&str>, launcher_lib: Option<&str>) -> Option<String> {
    let kept: Vec<&str> = current?
        .split(':')
        .filter(|entry| !entry.is_empty() && Some(*entry) != launcher_lib)
        .collect();
    (!kept.is_empty()).then(|| kept.join(":"))
}

fn health_label(outcome: &HealthOutcome) -> String {
    match outcome {
        HealthOutcome::Passed => "passed".into(),
        HealthOutcome::Skipped => "skipped".into(),
        HealthOutcome::Failed {
            exit_code: Some(code),
        } => format!("failed (exit {code})"),
        HealthOutcome::Failed { exit_code: None } => "failed (signal)".into(),
        HealthOutcome::TimedOut { seconds } => format!("timed out ({seconds} s)"),
        HealthOutcome::NotRun { reason } => format!("not run ({reason})"),
    }
}

#[cfg(not(unix))]
fn unsupported() -> UpdateError {
    UpdateError::new(
        "UNSUPPORTED_PLATFORM",
        "the symlink install layout is implemented for Unix only",
    )
}

#[cfg(not(unix))]
pub fn apply(_options: &ApplyOptions) -> Result<ApplyReport> {
    Err(unsupported())
}

#[cfg(not(unix))]
pub fn install(_request: InstallRequest<'_>) -> Result<ApplyReport> {
    Err(unsupported())
}

#[cfg(not(unix))]
pub fn setup(_root: &Path, _bundle: &Path) -> Result<Version> {
    Err(unsupported())
}

#[cfg(not(unix))]
pub fn rollback(_root: &Path) -> Result<RollbackReport> {
    Err(unsupported())
}

#[cfg(not(unix))]
pub fn status(_root: &Path) -> Result<StatusReport> {
    Err(unsupported())
}

#[cfg(unix)]
pub use unix::{apply, install, read_slot, rollback, setup, status};

#[cfg(unix)]
mod unix {
    use super::*;
    use crate::artifact::open_verified;
    use crate::io_error;
    use crate::manifest::verify;
    use crate::policy::{AfterHealth, UpdateDecision, after_health, check_rollback, check_update};
    use std::fs;
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};
    use std::time::Instant;

    fn fs_error(context: &str, path: &Path, error: std::io::Error) -> UpdateError {
        io_error(
            "INSTALL_IO",
            &format!("{context} {}", path.display()),
            error,
        )
    }

    /// Exclusive `.update.lock` holding our pid; a lock whose pid is gone is taken over.
    struct Lock(PathBuf);

    impl Lock {
        fn acquire(layout: &Layout) -> Result<Self> {
            let path = layout.lock();
            for _ in 0..2 {
                match fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&path)
                {
                    Ok(mut file) => {
                        use std::io::Write;
                        let _ = write!(file, "{}", std::process::id());
                        return Ok(Self(path));
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                        let owner = fs::read_to_string(&path)
                            .ok()
                            .and_then(|t| t.trim().parse::<i32>().ok());
                        if owner.is_some_and(process_alive) {
                            return Err(UpdateError::new(
                                "UPDATE_BUSY",
                                format!("{} is held by pid {}", path.display(), owner.unwrap_or(0)),
                            ));
                        }
                        let _ = fs::remove_file(&path);
                    }
                    Err(error) => return Err(fs_error("create", &path, error)),
                }
            }
            Err(UpdateError::new(
                "UPDATE_BUSY",
                format!("could not take {}", path.display()),
            ))
        }
    }

    impl Drop for Lock {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.0);
        }
    }

    fn process_alive(pid: i32) -> bool {
        if pid <= 0 {
            return false;
        }
        // SAFETY: signal 0 only checks for existence and permission.
        let result = unsafe { libc::kill(pid, 0) };
        result == 0 || std::io::Error::last_os_error().raw_os_error() != Some(libc::ESRCH)
    }

    /// Atomically point `link` at `target` (relative to the root): new symlink + rename.
    fn set_link(link: &Path, target: &Path) -> Result<()> {
        let tmp = link.with_file_name(format!(
            ".{}.tmp-{}",
            link.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            std::process::id()
        ));
        let _ = fs::remove_file(&tmp);
        std::os::unix::fs::symlink(target, &tmp).map_err(|e| fs_error("symlink", &tmp, e))?;
        fs::rename(&tmp, link).map_err(|e| fs_error("rename", link, e))
    }

    fn restore_link(link: &Path, target: Option<&Path>) -> Result<()> {
        match target {
            Some(target) => set_link(link, target),
            None => match fs::remove_file(link) {
                Ok(()) => Ok(()),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(error) => Err(fs_error("remove", link, error)),
            },
        }
    }

    pub fn read_slot(layout: &Layout, link: &Path) -> Result<Option<Installed>> {
        let Ok(target) = fs::read_link(link) else {
            return Ok(None);
        };
        let dir = layout.root.join(&target);
        let version_path = dir.join(VERSION_FILE);
        let text =
            fs::read_to_string(&version_path).map_err(|e| fs_error("read", &version_path, e))?;
        let version = Version::parse(&text)?;
        let manifest = fs::read(dir.join(INSTALLED_MANIFEST))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Manifest>(&bytes).ok());
        Ok(Some(Installed {
            version,
            dir,
            manifest,
        }))
    }

    /// `archive` is the handle whose hash was checked: a file put at its path since then is
    /// not read.
    fn extract(archive: fs::File, versions: &Path, name: &str) -> Result<PathBuf> {
        let layout_invalid = |why: String| UpdateError::new("ARTIFACT_LAYOUT_INVALID", why);
        let staging = versions.join(format!(".staging-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&staging);
        fs::create_dir_all(&staging).map_err(|e| fs_error("create", &staging, e))?;
        let result = (|| {
            let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(archive));
            // Permission bits are kept (exec), setuid/setgid/sticky are not.
            tar.set_preserve_permissions(false);
            tar.set_unpack_xattrs(false);
            tar.set_overwrite(false);
            let entries = tar
                .entries()
                .map_err(|e| layout_invalid(format!("archive: {e}")))?;
            for entry in entries {
                let mut entry = entry.map_err(|e| layout_invalid(format!("archive entry: {e}")))?;
                let kind = entry.header().entry_type();
                if !(kind.is_file() || kind.is_dir()) {
                    let path = entry
                        .path()
                        .map(|p| p.display().to_string())
                        .unwrap_or_default();
                    return Err(layout_invalid(format!(
                        "only regular files and directories are allowed ({path:?} is {kind:?})"
                    )));
                }
                let unpacked = entry
                    .unpack_in(&staging)
                    .map_err(|e| layout_invalid(format!("unpack: {e}")))?;
                if !unpacked {
                    return Err(layout_invalid(
                        "an entry escapes the bundle directory".into(),
                    ));
                }
            }
            let tops: Vec<PathBuf> = fs::read_dir(&staging)
                .map_err(|e| fs_error("read", &staging, e))?
                .filter_map(|e| e.ok().map(|e| e.path()))
                .collect();
            let [top] = tops.as_slice() else {
                return Err(layout_invalid(format!(
                    "expected one top-level directory, found {}",
                    tops.len()
                )));
            };
            if !top.is_dir() {
                return Err(layout_invalid(
                    "the top-level entry is not a directory".into(),
                ));
            }
            let version_path = top.join(VERSION_FILE);
            let claimed = fs::read_to_string(&version_path)
                .map_err(|_| layout_invalid(format!("missing {VERSION_FILE}")))?;
            if claimed.trim() != name {
                return Err(UpdateError::new(
                    "ARTIFACT_VERSION_MISMATCH",
                    format!(
                        "bundle VERSION is {:?}, signed manifest says {name}",
                        claimed.trim()
                    ),
                ));
            }
            let target = versions.join(name);
            fs::rename(top, &target).map_err(|e| fs_error("rename", top, e))?;
            Ok(target)
        })();
        let _ = fs::remove_dir_all(&staging);
        result
    }

    /// How long a program that was just written may stay busy (`ETXTBSY`) before giving up.
    const BUSY_RETRY: std::time::Duration = std::time::Duration::from_secs(2);

    /// Starts a program that may have just been written: it stays "busy" while any process
    /// forked in that window still has a copy of its write handle, which clears quickly.
    fn spawn_written(command: &mut std::process::Command) -> std::io::Result<std::process::Child> {
        let started = std::time::Instant::now();
        loop {
            match command.spawn() {
                Err(error)
                    if error.kind() == std::io::ErrorKind::ExecutableFileBusy
                        && started.elapsed() < BUSY_RETRY =>
                {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                spawned => return spawned,
            }
        }
    }

    fn run_health(
        layout: &Layout,
        check: &HealthCheck,
        version: &str,
        timeout: Duration,
    ) -> HealthOutcome {
        let current = layout.current();
        let mut command = match check {
            HealthCheck::Skip => return HealthOutcome::Skipped,
            HealthCheck::Bundled => {
                let script = current.join(BUNDLED_HEALTH_CHECK);
                if !script.is_file() {
                    return HealthOutcome::NotRun {
                        reason: format!("{BUNDLED_HEALTH_CHECK} is missing"),
                    };
                }
                Command::new(script)
            }
            HealthCheck::Command(text) => {
                let mut command = Command::new("/bin/sh");
                command.arg("-c").arg(text);
                command
            }
        };
        // The candidate must load its own runtime, never the running bundle's libcef.so.
        let library_path = child_library_path(
            std::env::var("LD_LIBRARY_PATH").ok().as_deref(),
            std::env::var(LAUNCHER_LIB_ENV).ok().as_deref(),
        );
        command.env_remove(LAUNCHER_LIB_ENV);
        match library_path {
            Some(value) => command.env("LD_LIBRARY_PATH", value),
            None => command.env_remove("LD_LIBRARY_PATH"),
        };
        command
            .env("NAUTAZ_UPDATE_ROOT", &layout.root)
            .env("NAUTAZ_UPDATE_CURRENT", &current)
            .env("NAUTAZ_UPDATE_VERSION", version)
            .stdin(Stdio::null())
            // Stdout of `nautaz update` is reserved for its JSON line.
            .stdout(stderr_stdio())
            .process_group(0);
        let mut child = match spawn_written(&mut command) {
            Ok(child) => child,
            Err(error) => {
                return HealthOutcome::NotRun {
                    reason: error.to_string(),
                };
            }
        };
        let deadline = Instant::now() + timeout;
        loop {
            match child.try_wait() {
                Ok(Some(status)) => {
                    return if status.success() {
                        HealthOutcome::Passed
                    } else {
                        HealthOutcome::Failed {
                            exit_code: status.code(),
                        }
                    };
                }
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(50))
                }
                Ok(None) => {
                    // Kill the whole group: the check may have started a daemon.
                    // SAFETY: the child leads its own process group (process_group(0)).
                    unsafe {
                        libc::kill(-(child.id() as i32), libc::SIGKILL);
                    }
                    let _ = child.wait();
                    return HealthOutcome::TimedOut {
                        seconds: timeout.as_secs(),
                    };
                }
                Err(error) => {
                    return HealthOutcome::NotRun {
                        reason: error.to_string(),
                    };
                }
            }
        }
    }

    fn stderr_stdio() -> Stdio {
        use std::os::fd::AsFd;
        std::io::stderr()
            .as_fd()
            .try_clone_to_owned()
            .map(Stdio::from)
            .unwrap_or_else(|_| Stdio::null())
    }

    fn link_name(target: &Path) -> Option<String> {
        target.file_name().map(|n| n.to_string_lossy().into_owned())
    }

    /// Remove version directories that neither `current` nor `previous` points at.
    fn prune(layout: &Layout) -> Result<Vec<String>> {
        let keep: Vec<String> = [layout.current(), layout.previous()]
            .iter()
            .filter_map(|link| fs::read_link(link).ok())
            .filter_map(|target| link_name(&target))
            .collect();
        let mut removed = Vec::new();
        let versions = layout.versions();
        for entry in fs::read_dir(&versions).map_err(|e| fs_error("read", &versions, e))? {
            let entry = entry.map_err(|e| fs_error("read", &versions, e))?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') || keep.contains(&name) || running_from(&entry.path()) {
                continue;
            }
            fs::remove_dir_all(entry.path()).map_err(|e| fs_error("remove", &entry.path(), e))?;
            removed.push(name);
        }
        removed.sort();
        Ok(removed)
    }

    /// A Nautaz that was not restarted since: its files stay until a later update.
    fn running_from(dir: &Path) -> bool {
        let dir = fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
        fs::read_dir("/proc")
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|process| fs::read_link(process.path().join("exe")).ok())
            .any(|exe| exe.starts_with(&dir))
    }

    /// The new files are on the disk before anything points at them.
    fn sync(dir: &Path) -> Result<()> {
        #[cfg(target_os = "linux")]
        {
            use std::os::fd::AsRawFd;
            let file = fs::File::open(dir).map_err(|e| fs_error("open", dir, e))?;
            // SAFETY: plain syscall on a descriptor that `file` keeps open.
            if unsafe { libc::syncfs(file.as_raw_fd()) } != 0 {
                return Err(fs_error("sync", dir, std::io::Error::last_os_error()));
            }
        }
        #[cfg(not(target_os = "linux"))]
        let _ = dir;
        Ok(())
    }

    /// Spec 059: makes a managed folder out of a package the user unpacked: copies it to
    /// `versions/<v>` and points `current` at it. Never changes a folder already in use.
    pub fn setup(root: &Path, bundle: &Path) -> Result<Version> {
        let version_path = bundle.join(VERSION_FILE);
        let text =
            fs::read_to_string(&version_path).map_err(|e| fs_error("read", &version_path, e))?;
        let version = Version::parse(&text)?;
        let layout = Layout::new(root);
        let versions = layout.versions();
        fs::create_dir_all(&versions).map_err(|e| fs_error("create", &versions, e))?;
        let _lock = Lock::acquire(&layout)?;
        if fs::symlink_metadata(layout.current()).is_ok() {
            return Err(UpdateError::new(
                "SETUP_EXISTS",
                format!("{} already has a Nautaz", root.display()),
            ));
        }
        let staging = versions.join(format!(".staging-{version}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&staging);
        let target = versions.join(version.to_string());
        let placed = copy_tree(bundle, &staging).and_then(|()| {
            if target.exists() {
                fs::remove_dir_all(&target).map_err(|e| fs_error("remove", &target, e))?;
            }
            fs::rename(&staging, &target).map_err(|e| fs_error("rename", &staging, e))
        });
        let _ = fs::remove_dir_all(&staging);
        placed?;
        sync(&versions)?;
        set_link(
            &layout.current(),
            &Path::new("versions").join(version.to_string()),
        )?;
        Ok(version)
    }

    /// Regular files and folders only, as in the packages.
    fn copy_tree(from: &Path, to: &Path) -> Result<()> {
        fs::create_dir_all(to).map_err(|e| fs_error("create", to, e))?;
        for entry in fs::read_dir(from).map_err(|e| fs_error("read", from, e))? {
            let entry = entry.map_err(|e| fs_error("read", from, e))?;
            let kind = entry
                .file_type()
                .map_err(|e| fs_error("read", &entry.path(), e))?;
            let target = to.join(entry.file_name());
            if kind.is_dir() {
                copy_tree(&entry.path(), &target)?;
            } else if kind.is_file() {
                fs::copy(entry.path(), &target).map_err(|e| fs_error("copy", &target, e))?;
            } else {
                return Err(UpdateError::new(
                    "ARTIFACT_LAYOUT_INVALID",
                    format!("{} is not a file of the package", entry.path().display()),
                ));
            }
        }
        Ok(())
    }

    fn write_journal(layout: &Layout, journal: &Journal) -> Result<()> {
        let path = layout.journal();
        let tmp = path.with_extension("json.tmp");
        let bytes = serde_json::to_vec_pretty(journal).expect("journal serializes");
        fs::write(&tmp, bytes).map_err(|e| fs_error("write", &tmp, e))?;
        fs::rename(&tmp, &path).map_err(|e| fs_error("rename", &path, e))
    }

    pub fn apply(options: &ApplyOptions) -> Result<ApplyReport> {
        let envelope = fs::read(&options.envelope).map_err(|e| {
            io_error(
                "ENVELOPE_INVALID",
                &format!("read {}", options.envelope.display()),
                e,
            )
        })?;
        let manifest = verify(&envelope, &options.keys)?;
        install(InstallRequest {
            root: &options.root,
            manifest: &manifest,
            artifact: &options.artifact,
            platform: &options.platform,
            health: options.health.clone(),
            health_timeout: options.health_timeout,
            prepare: &mut |_| Ok(()),
        })
    }

    pub fn install(request: InstallRequest<'_>) -> Result<ApplyReport> {
        let manifest = request.manifest;
        let artifact = open_verified(request.artifact, &manifest.artifact)?;

        let layout = Layout::new(request.root);
        let versions = layout.versions();
        fs::create_dir_all(&versions).map_err(|e| fs_error("create", &versions, e))?;
        let _lock = Lock::acquire(&layout)?;
        if layout.journal().exists() {
            return Err(UpdateError::new(
                "UPDATE_INTERRUPTED",
                "a previous apply did not finish; run `nautaz update rollback` to recover",
            ));
        }
        let installed = read_slot(&layout, &layout.current())?;
        let installed_version = installed.as_ref().map(|i| i.version.clone());
        let version = manifest.version()?;
        let name = version.to_string();
        let previous_name = installed_version.as_ref().map(ToString::to_string);
        if check_update(manifest, installed_version.as_ref(), request.platform)?
            == UpdateDecision::UpToDate
        {
            return Ok(ApplyReport {
                outcome: ApplyOutcome::UpToDate,
                version: name,
                previous: previous_name,
                health: health_label(&HealthOutcome::Skipped),
                reason: None,
                removed: Vec::new(),
            });
        }

        let target = versions.join(&name);
        if target.exists() {
            // A stale copy (rolled back from earlier); never current, since name != installed.
            fs::remove_dir_all(&target).map_err(|e| fs_error("remove", &target, e))?;
        }
        let target = extract(artifact, &versions, &name)?;
        let manifest_path = target.join(INSTALLED_MANIFEST);
        let manifest_bytes = serde_json::to_vec_pretty(manifest).expect("manifest serializes");
        fs::write(&manifest_path, manifest_bytes)
            .map_err(|e| fs_error("write", &manifest_path, e))?;
        sync(&versions)?;
        if let Err(error) = (request.prepare)(&target) {
            let _ = fs::remove_dir_all(&target);
            return Err(error);
        }

        let from_current = fs::read_link(layout.current()).ok();
        let from_previous = fs::read_link(layout.previous()).ok();
        write_journal(
            &layout,
            &Journal {
                schema: JOURNAL_SCHEMA.into(),
                from_current: from_current.clone(),
                from_previous: from_previous.clone(),
                to: name.clone(),
            },
        )?;
        if let Some(old) = &from_current {
            set_link(&layout.previous(), old)?;
        }
        set_link(&layout.current(), &Path::new("versions").join(&name))?;

        let outcome = run_health(&layout, &request.health, &name, request.health_timeout);
        let health = health_label(&outcome);
        let report = match after_health(&outcome) {
            AfterHealth::Commit => ApplyReport {
                outcome: ApplyOutcome::Installed,
                version: name,
                previous: previous_name,
                health,
                reason: None,
                removed: prune(&layout)?,
            },
            AfterHealth::Rollback { reason } => {
                restore_link(&layout.current(), from_current.as_deref())?;
                restore_link(&layout.previous(), from_previous.as_deref())?;
                fs::remove_dir_all(&target).map_err(|e| fs_error("remove", &target, e))?;
                ApplyReport {
                    outcome: ApplyOutcome::RolledBack,
                    version: name,
                    previous: previous_name,
                    health,
                    reason: Some(reason),
                    removed: Vec::new(),
                }
            }
        };
        let _ = fs::remove_file(layout.journal());
        Ok(report)
    }

    pub fn rollback(root: &Path) -> Result<RollbackReport> {
        let layout = Layout::new(root);
        fs::create_dir_all(&layout.root).map_err(|e| fs_error("create", &layout.root, e))?;
        let _lock = Lock::acquire(&layout)?;
        let journal_path = layout.journal();
        if let Ok(bytes) = fs::read(&journal_path) {
            let journal: Journal = serde_json::from_slice(&bytes).map_err(|e| {
                UpdateError::new(
                    "JOURNAL_INVALID",
                    format!("{}: {e}", journal_path.display()),
                )
            })?;
            if journal.schema != JOURNAL_SCHEMA {
                return Err(UpdateError::new(
                    "JOURNAL_INVALID",
                    "unknown journal schema",
                ));
            }
            restore_link(&layout.current(), journal.from_current.as_deref())?;
            restore_link(&layout.previous(), journal.from_previous.as_deref())?;
            let keep: Vec<Option<String>> = [&journal.from_current, &journal.from_previous]
                .iter()
                .map(|t| t.as_deref().and_then(link_name))
                .collect();
            if !keep.contains(&Some(journal.to.clone())) && !journal.to.contains('/') {
                let _ = fs::remove_dir_all(layout.versions().join(&journal.to));
            }
            fs::remove_file(&journal_path).map_err(|e| fs_error("remove", &journal_path, e))?;
            return Ok(RollbackReport {
                outcome: "recovered".into(),
                from: Some(journal.to),
                to: journal.from_current.as_deref().and_then(link_name),
            });
        }
        let current = read_slot(&layout, &layout.current())?
            .ok_or_else(|| UpdateError::new("ROLLBACK_UNAVAILABLE", "nothing is installed"))?;
        let previous = read_slot(&layout, &layout.previous())?;
        check_rollback(
            &current.version,
            current.manifest.as_ref(),
            previous.as_ref().map(|p| &p.version),
        )?;
        let target = fs::read_link(layout.previous())
            .map_err(|e| fs_error("read", &layout.previous(), e))?;
        set_link(&layout.current(), &target)?;
        restore_link(&layout.previous(), None)?;
        Ok(RollbackReport {
            outcome: "rolledBack".into(),
            from: Some(current.version.to_string()),
            to: previous.map(|p| p.version.to_string()),
        })
    }

    fn view(slot: Option<Installed>) -> Option<SlotView> {
        slot.map(|s| SlotView {
            version: s.version.to_string(),
            dir: s.dir.display().to_string(),
            min_compatible_version: s.manifest.map(|m| m.min_compatible_version),
        })
    }

    pub fn status(root: &Path) -> Result<StatusReport> {
        let layout = Layout::new(root);
        let mut versions: Vec<String> = match fs::read_dir(layout.versions()) {
            Ok(entries) => entries
                .filter_map(|e| e.ok())
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .filter(|n| !n.starts_with('.'))
                .collect(),
            Err(_) => Vec::new(),
        };
        versions.sort();
        Ok(StatusReport {
            root: layout.root.display().to_string(),
            current: view(read_slot(&layout, &layout.current())?),
            previous: view(read_slot(&layout, &layout.previous())?),
            versions,
            interrupted: layout.journal().exists(),
        })
    }
}

#[cfg(test)]
mod library_path_tests {
    use super::child_library_path;

    #[test]
    fn f46_health_check_does_not_inherit_the_old_bundle_library_path() {
        // Regression (E2E): `apply` run through the old bundle's launcher passed the old
        // lib dir to the candidate's health check, so a release without libcef.so passed.
        assert_eq!(
            child_library_path(
                Some("/old/lib/nautaz:/usr/local/lib"),
                Some("/old/lib/nautaz")
            ),
            Some("/usr/local/lib".into())
        );
        assert_eq!(
            child_library_path(Some("/old/lib/nautaz"), Some("/old/lib/nautaz")),
            None
        );
        assert_eq!(
            child_library_path(Some("/a:/old/lib/nautaz:/b:"), Some("/old/lib/nautaz")),
            Some("/a:/b".into()),
            "empty entries (cwd) are dropped too"
        );
        assert_eq!(
            child_library_path(Some("/usr/x"), None),
            Some("/usr/x".into())
        );
        assert_eq!(child_library_path(None, Some("/old/lib/nautaz")), None);
        assert_eq!(child_library_path(Some(""), None), None);
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::artifact::sha256_file;
    use crate::keys::generate;
    use crate::manifest::{ArtifactRef, MANIFEST_SCHEMA, PRODUCT, sign};
    use crate::testutil::TempDir;
    use ed25519_dalek::SigningKey;
    use flate2::Compression;
    use flate2::write::GzEncoder;

    struct Fixture {
        dir: TempDir,
        key: SigningKey,
    }

    enum Entry<'a> {
        File(&'a str, &'a [u8], u32),
        Symlink(&'a str, &'a str),
    }

    impl Fixture {
        fn new() -> Self {
            Self {
                dir: TempDir::new("install"),
                key: generate().unwrap(),
            }
        }

        fn root(&self) -> PathBuf {
            self.dir.path().join("root")
        }

        fn layout(&self) -> Layout {
            Layout::new(self.root())
        }

        /// A bundle whose bundled health check exits with `health_exit`.
        fn bundle(&self, version: &str, bundle_version: &str, health_exit: i32) -> PathBuf {
            let script = format!("#!/bin/sh\nexit {health_exit}\n");
            let top = format!("nautaz-{version}-linux-x86_64");
            self.archive(
                version,
                &[
                    Entry::File(
                        &format!("{top}/VERSION"),
                        format!("{bundle_version}\n").as_bytes(),
                        0o644,
                    ),
                    Entry::File(
                        &format!("{top}/bin/nautaz-healthcheck"),
                        script.as_bytes(),
                        0o755,
                    ),
                    Entry::File(&format!("{top}/lib/nautaz/nautaz"), b"\x7fELF fake", 0o4755),
                ],
            )
        }

        fn archive(&self, version: &str, entries: &[Entry]) -> PathBuf {
            let path = self
                .dir
                .path()
                .join(format!("nautaz-{version}-{}.tar.gz", entries.len()));
            let file = std::fs::File::create(&path).unwrap();
            let mut builder = tar::Builder::new(GzEncoder::new(file, Compression::fast()));
            for entry in entries {
                let mut header = tar::Header::new_gnu();
                match entry {
                    Entry::File(name, data, mode) => {
                        header.set_size(data.len() as u64);
                        header.set_mode(*mode);
                        header.set_entry_type(tar::EntryType::Regular);
                        header.set_cksum();
                        builder.append_data(&mut header, name, *data).unwrap();
                    }
                    Entry::Symlink(name, target) => {
                        header.set_size(0);
                        header.set_entry_type(tar::EntryType::Symlink);
                        builder.append_link(&mut header, name, target).unwrap();
                    }
                }
            }
            builder.into_inner().unwrap().finish().unwrap();
            path
        }

        fn envelope(&self, version: &str, min: &str, artifact: &Path) -> PathBuf {
            let (sha256, size) = sha256_file(artifact).unwrap();
            let manifest = Manifest {
                schema: MANIFEST_SCHEMA.into(),
                product: PRODUCT.into(),
                version: version.into(),
                platform: "linux-x86_64".into(),
                artifact: ArtifactRef {
                    url: artifact.file_name().unwrap().to_string_lossy().into_owned(),
                    sha256,
                    size,
                },
                min_compatible_version: min.into(),
                released_at: None,
                notes: None,
            };
            let signed = sign(&serde_json::to_vec(&manifest).unwrap(), &self.key).unwrap();
            let path = self
                .dir
                .path()
                .join(format!("update-{version}-{}.json", size));
            std::fs::write(&path, serde_json::to_vec(&signed).unwrap()).unwrap();
            path
        }

        fn options(
            &self,
            envelope: PathBuf,
            artifact: PathBuf,
            health: HealthCheck,
        ) -> ApplyOptions {
            ApplyOptions {
                root: self.root(),
                envelope,
                artifact,
                keys: vec![self.key.verifying_key()],
                platform: "linux-x86_64".into(),
                health,
                health_timeout: Duration::from_secs(10),
            }
        }

        fn install(&self, version: &str, min: &str, health_exit: i32) -> Result<ApplyReport> {
            let artifact = self.bundle(version, version, health_exit);
            let envelope = self.envelope(version, min, &artifact);
            apply(&self.options(envelope, artifact, HealthCheck::Bundled))
        }

        fn link(&self, name: &str) -> Option<String> {
            std::fs::read_link(self.root().join(name))
                .ok()
                .map(|p| p.to_string_lossy().into_owned())
        }

        fn versions(&self) -> Vec<String> {
            let mut names: Vec<String> = std::fs::read_dir(self.layout().versions())
                .unwrap()
                .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            names
        }
    }

    #[test]
    fn f46_apply_installs_side_by_side_and_keeps_previous() {
        let fx = Fixture::new();
        let first = fx.install("0.1.0", "0.1.0", 0).unwrap();
        assert_eq!(first.outcome, ApplyOutcome::Installed);
        assert_eq!(first.previous, None);
        assert_eq!(first.health, "passed");
        assert_eq!(fx.link("current").as_deref(), Some("versions/0.1.0"));

        let second = fx.install("0.2.0", "0.1.0", 0).unwrap();
        assert_eq!(second.outcome, ApplyOutcome::Installed);
        assert_eq!(second.previous.as_deref(), Some("0.1.0"));
        assert_eq!(fx.link("current").as_deref(), Some("versions/0.2.0"));
        assert_eq!(fx.link("previous").as_deref(), Some("versions/0.1.0"));
        assert_eq!(fx.versions(), vec!["0.1.0", "0.2.0"]);

        let installed = read_slot(&fx.layout(), &fx.layout().current())
            .unwrap()
            .unwrap();
        assert_eq!(installed.version.to_string(), "0.2.0");
        assert_eq!(installed.manifest.unwrap().version, "0.2.0");

        // setuid/setgid bits from the archive are never restored.
        use std::os::unix::fs::PermissionsExt;
        let binary = fx.root().join("current/lib/nautaz/nautaz");
        assert_eq!(
            std::fs::metadata(binary).unwrap().permissions().mode() & 0o7000,
            0
        );
        assert!(!fx.root().join(".update.lock").exists());
        assert!(!fx.root().join(".update-journal.json").exists());
    }

    #[test]
    fn f46_failed_health_check_rolls_back_and_removes_the_new_version() {
        let fx = Fixture::new();
        fx.install("0.1.0", "0.1.0", 0).unwrap();
        let report = fx.install("0.2.0", "0.1.0", 3).unwrap();
        assert_eq!(report.outcome, ApplyOutcome::RolledBack);
        assert_eq!(report.health, "failed (exit 3)");
        assert!(report.reason.unwrap().contains("exited with 3"));
        assert_eq!(fx.link("current").as_deref(), Some("versions/0.1.0"));
        assert_eq!(fx.link("previous"), None);
        assert_eq!(fx.versions(), vec!["0.1.0"]);
        assert!(!fx.root().join(".update-journal.json").exists());
    }

    #[test]
    fn f46_failed_first_install_leaves_nothing_current() {
        let fx = Fixture::new();
        let report = fx.install("0.1.0", "0.1.0", 1).unwrap();
        assert_eq!(report.outcome, ApplyOutcome::RolledBack);
        assert_eq!(fx.link("current"), None);
        assert!(fx.versions().is_empty());
    }

    #[test]
    fn f46_health_check_timeout_and_custom_command_roll_back() {
        let fx = Fixture::new();
        fx.install("0.1.0", "0.1.0", 0).unwrap();
        let artifact = fx.bundle("0.2.0", "0.2.0", 0);
        let envelope = fx.envelope("0.2.0", "0.1.0", &artifact);
        let mut options = fx.options(envelope, artifact, HealthCheck::Command("sleep 30".into()));
        options.health_timeout = Duration::from_secs(1);
        let started = std::time::Instant::now();
        let report = apply(&options).unwrap();
        assert!(started.elapsed() < Duration::from_secs(10));
        assert_eq!(report.outcome, ApplyOutcome::RolledBack);
        assert_eq!(report.health, "timed out (1 s)");
        assert_eq!(fx.link("current").as_deref(), Some("versions/0.1.0"));

        // The custom command sees the candidate through the environment.
        let artifact = fx.bundle("0.2.0", "0.2.0", 0);
        let envelope = fx.envelope("0.2.0", "0.1.0", &artifact);
        let check =
            "test \"$NAUTAZ_UPDATE_VERSION\" = 0.2.0 && test -f \"$NAUTAZ_UPDATE_CURRENT/VERSION\"";
        let report =
            apply(&fx.options(envelope, artifact, HealthCheck::Command(check.into()))).unwrap();
        assert_eq!(report.outcome, ApplyOutcome::Installed, "{report:?}");
    }

    #[test]
    fn f46_missing_bundled_health_check_rolls_back_unless_skipped() {
        let fx = Fixture::new();
        let top = "nautaz-0.1.0-linux-x86_64";
        let artifact = fx.archive(
            "0.1.0",
            &[Entry::File(&format!("{top}/VERSION"), b"0.1.0\n", 0o644)],
        );
        let envelope = fx.envelope("0.1.0", "0.1.0", &artifact);
        let report =
            apply(&fx.options(envelope.clone(), artifact.clone(), HealthCheck::Bundled)).unwrap();
        assert_eq!(report.outcome, ApplyOutcome::RolledBack);
        assert!(report.health.starts_with("not run"), "{}", report.health);
        let report = apply(&fx.options(envelope, artifact, HealthCheck::Skip)).unwrap();
        assert_eq!(report.outcome, ApplyOutcome::Installed);
        assert_eq!(report.health, "skipped");
    }

    #[test]
    fn f46_rejected_updates_never_touch_the_install() {
        let fx = Fixture::new();
        fx.install("0.2.0", "0.1.0", 0).unwrap();
        let before = (fx.link("current"), fx.link("previous"), fx.versions());

        // Tampered artifact (one byte appended after signing).
        let artifact = fx.bundle("0.3.0", "0.3.0", 0);
        let envelope = fx.envelope("0.3.0", "0.2.0", &artifact);
        let mut bytes = std::fs::read(&artifact).unwrap();
        bytes.push(0);
        std::fs::write(&artifact, bytes).unwrap();
        let error = apply(&fx.options(envelope, artifact, HealthCheck::Bundled)).unwrap_err();
        assert_eq!(error.code, "ARTIFACT_SIZE_MISMATCH");

        // Signed by another key.
        let artifact = fx.bundle("0.3.0", "0.3.0", 0);
        let envelope = fx.envelope("0.3.0", "0.2.0", &artifact);
        let mut options = fx.options(envelope, artifact, HealthCheck::Bundled);
        options.keys = vec![generate().unwrap().verifying_key()];
        assert_eq!(apply(&options).unwrap_err().code, "UNKNOWN_KEY");

        // Correctly signed downgrade.
        let artifact = fx.bundle("0.1.0", "0.1.0", 0);
        let envelope = fx.envelope("0.1.0", "0.1.0", &artifact);
        let error = apply(&fx.options(envelope, artifact, HealthCheck::Bundled)).unwrap_err();
        assert_eq!(error.code, "UPDATE_DOWNGRADE");

        // Installed version below minCompatibleVersion.
        let artifact = fx.bundle("0.9.0", "0.9.0", 0);
        let envelope = fx.envelope("0.9.0", "0.5.0", &artifact);
        let error = apply(&fx.options(envelope, artifact, HealthCheck::Bundled)).unwrap_err();
        assert_eq!(error.code, "UPDATE_INCOMPATIBLE");

        // Bundle content claims another version than the signed manifest.
        let artifact = fx.bundle("0.3.0", "0.4.0", 0);
        let envelope = fx.envelope("0.3.0", "0.2.0", &artifact);
        let error = apply(&fx.options(envelope, artifact, HealthCheck::Bundled)).unwrap_err();
        assert_eq!(error.code, "ARTIFACT_VERSION_MISMATCH");

        assert_eq!(
            (fx.link("current"), fx.link("previous"), fx.versions()),
            before
        );

        // Same version again is a no-op.
        let report = fx.install("0.2.0", "0.1.0", 0).unwrap();
        assert_eq!(report.outcome, ApplyOutcome::UpToDate);
        assert_eq!(
            (fx.link("current"), fx.link("previous"), fx.versions()),
            before
        );
    }

    #[test]
    fn f46_archives_with_links_or_escaping_paths_are_refused() {
        let fx = Fixture::new();
        let top = "nautaz-0.1.0-linux-x86_64";
        let artifact = fx.archive(
            "0.1.0",
            &[
                Entry::File(&format!("{top}/VERSION"), b"0.1.0\n", 0o644),
                Entry::Symlink(&format!("{top}/evil"), "/etc"),
            ],
        );
        let envelope = fx.envelope("0.1.0", "0.1.0", &artifact);
        let error = apply(&fx.options(envelope, artifact, HealthCheck::Skip)).unwrap_err();
        assert_eq!(error.code, "ARTIFACT_LAYOUT_INVALID");

        let artifact = fx.archive(
            "0.1.0",
            &[
                Entry::File(&format!("{top}/VERSION"), b"0.1.0\n", 0o644),
                Entry::File("second-top-level/VERSION", b"0.1.0\n", 0o644),
            ],
        );
        let envelope = fx.envelope("0.1.0", "0.1.0", &artifact);
        let error = apply(&fx.options(envelope, artifact, HealthCheck::Skip)).unwrap_err();
        assert_eq!(error.code, "ARTIFACT_LAYOUT_INVALID");
        assert_eq!(fx.link("current"), None);
        let leftovers: Vec<_> = std::fs::read_dir(fx.layout().versions()).unwrap().collect();
        assert!(leftovers.is_empty(), "staging must be cleaned");
    }

    #[test]
    fn f46_manual_rollback_and_pruning() {
        let fx = Fixture::new();
        fx.install("0.1.0", "0.1.0", 0).unwrap();
        fx.install("0.2.0", "0.1.0", 0).unwrap();
        let third = fx.install("0.3.0", "0.2.0", 0).unwrap();
        assert_eq!(third.removed, vec!["0.1.0"]);
        assert_eq!(fx.versions(), vec!["0.2.0", "0.3.0"]);

        let report = rollback(&fx.root()).unwrap();
        assert_eq!(report.outcome, "rolledBack");
        assert_eq!(report.from.as_deref(), Some("0.3.0"));
        assert_eq!(report.to.as_deref(), Some("0.2.0"));
        assert_eq!(fx.link("current").as_deref(), Some("versions/0.2.0"));
        assert_eq!(fx.link("previous"), None);
        assert_eq!(
            rollback(&fx.root()).unwrap_err().code,
            "ROLLBACK_UNAVAILABLE"
        );

        let status = status(&fx.root()).unwrap();
        assert_eq!(status.current.unwrap().version, "0.2.0");
        assert_eq!(status.previous, None);
        assert_eq!(status.versions, vec!["0.2.0", "0.3.0"]);
        assert!(!status.interrupted);

        // Re-applying 0.3.0 works and replaces the stale directory.
        let report = fx.install("0.3.0", "0.2.0", 0).unwrap();
        assert_eq!(report.outcome, ApplyOutcome::Installed);
        assert_eq!(fx.link("previous").as_deref(), Some("versions/0.2.0"));
    }

    #[test]
    fn f46_rollback_respects_min_compatible_version() {
        let fx = Fixture::new();
        fx.install("0.1.0", "0.1.0", 0).unwrap();
        fx.install("0.2.0", "0.1.0", 0).unwrap();
        // Force a previous below the current minCompatibleVersion: 0.3.0 accepts 0.2.0 as
        // installed, then previous is moved to 0.1.0 by hand.
        fx.install("0.3.0", "0.2.0", 0).unwrap();
        std::fs::remove_file(fx.layout().previous()).unwrap();
        std::fs::create_dir_all(fx.layout().versions().join("0.1.0")).unwrap();
        std::fs::write(fx.layout().versions().join("0.1.0/VERSION"), "0.1.0\n").unwrap();
        std::os::unix::fs::symlink("versions/0.1.0", fx.layout().previous()).unwrap();
        assert_eq!(
            rollback(&fx.root()).unwrap_err().code,
            "ROLLBACK_INCOMPATIBLE"
        );
        assert_eq!(fx.link("current").as_deref(), Some("versions/0.3.0"));
    }

    #[test]
    fn f46_interrupted_apply_blocks_updates_until_recovered() {
        let fx = Fixture::new();
        fx.install("0.1.0", "0.1.0", 0).unwrap();
        // Simulate a crash after the swap: current points at 0.2.0 and a journal remains.
        std::fs::create_dir_all(fx.layout().versions().join("0.2.0")).unwrap();
        std::fs::write(fx.layout().versions().join("0.2.0/VERSION"), "0.2.0\n").unwrap();
        std::fs::remove_file(fx.layout().current()).unwrap();
        std::os::unix::fs::symlink("versions/0.2.0", fx.layout().current()).unwrap();
        let journal = serde_json::json!({
            "schema": JOURNAL_SCHEMA,
            "fromCurrent": "versions/0.1.0",
            "fromPrevious": null,
            "to": "0.2.0",
        });
        std::fs::write(fx.root().join(".update-journal.json"), journal.to_string()).unwrap();

        assert!(status(&fx.root()).unwrap().interrupted);
        let error = fx.install("0.3.0", "0.1.0", 0).unwrap_err();
        assert_eq!(error.code, "UPDATE_INTERRUPTED");

        let report = rollback(&fx.root()).unwrap();
        assert_eq!(report.outcome, "recovered");
        assert_eq!(fx.link("current").as_deref(), Some("versions/0.1.0"));
        assert_eq!(fx.versions(), vec!["0.1.0"]);
        assert!(!status(&fx.root()).unwrap().interrupted);
    }

    #[test]
    fn f46_concurrent_apply_is_refused_while_locked() {
        let fx = Fixture::new();
        std::fs::create_dir_all(fx.root()).unwrap();
        std::fs::write(
            fx.root().join(".update.lock"),
            std::process::id().to_string(),
        )
        .unwrap();
        let error = fx.install("0.1.0", "0.1.0", 0).unwrap_err();
        assert_eq!(error.code, "UPDATE_BUSY");
        // A lock left by a dead process is taken over.
        std::fs::write(fx.root().join(".update.lock"), "999999999").unwrap();
        assert_eq!(
            fx.install("0.1.0", "0.1.0", 0).unwrap().outcome,
            ApplyOutcome::Installed
        );
    }

    fn manifest(version: &str, artifact: &Path) -> Manifest {
        let (sha256, size) = sha256_file(artifact).unwrap();
        Manifest {
            schema: MANIFEST_SCHEMA.into(),
            product: PRODUCT.into(),
            version: version.into(),
            platform: "linux-x86_64".into(),
            artifact: ArtifactRef {
                url: "u".into(),
                sha256,
                size,
            },
            min_compatible_version: "1.0.0".into(),
            released_at: None,
            notes: None,
        }
    }

    #[test]
    fn a08_what_prepares_the_new_version_runs_before_anything_changes() {
        let fixture = Fixture::new();
        fixture.install("1.0.0", "1.0.0", 0).unwrap();
        let artifact = fixture.bundle("1.1.0", "1.1.0", 0);
        let manifest = manifest("1.1.0", &artifact);
        let root = fixture.root();
        let run = |prepare: &mut dyn FnMut(&Path) -> Result<()>| {
            super::install(InstallRequest {
                root: &root,
                manifest: &manifest,
                artifact: &artifact,
                platform: "linux-x86_64",
                health: HealthCheck::Bundled,
                health_timeout: Duration::from_secs(10),
                prepare,
            })
        };
        let failed = run(&mut |new| {
            assert!(new.join(BUNDLED_HEALTH_CHECK).is_file());
            assert_eq!(fixture.link("current").as_deref(), Some("versions/1.0.0"));
            Err(UpdateError::new("X", ""))
        });
        assert_eq!(failed.unwrap_err().code, "X");
        assert_eq!(fixture.link("current").as_deref(), Some("versions/1.0.0"));
        assert_eq!(fixture.versions(), ["1.0.0"]);
        assert!(!status(&root).unwrap().interrupted);
        run(&mut |_| Ok(())).unwrap();
        assert_eq!(fixture.link("current").as_deref(), Some("versions/1.1.0"));
    }

    #[test]
    fn a07_setup_makes_a_managed_folder_once() {
        let fixture = Fixture::new();
        let bundle = fixture.dir.path().join("unpacked");
        std::fs::create_dir_all(bundle.join("bin")).unwrap();
        std::fs::write(bundle.join("VERSION"), "1.0.0\n").unwrap();
        std::fs::write(bundle.join("bin/nautaz"), "x").unwrap();
        let root = fixture.root();
        assert_eq!(setup(&root, &bundle).unwrap().to_string(), "1.0.0");
        assert_eq!(fixture.link("current").as_deref(), Some("versions/1.0.0"));
        assert!(root.join("current/bin/nautaz").is_file());
        assert_eq!(setup(&root, &bundle).unwrap_err().code, "SETUP_EXISTS");
        // An update of it, and back.
        fixture.install("1.1.0", "1.0.0", 0).unwrap();
        rollback(&root).unwrap();
        assert_eq!(fixture.link("current").as_deref(), Some("versions/1.0.0"));
    }
}
