//! Spec 059 (A07, A08, A10): downloads and installs a release the person approved.
//!
//! Order in the light variant, whose engine only runs with its own version of Nautaz:
//!
//! 1. every file is downloaded and verified;
//! 2. the new base is unpacked next to the current one, which stays in use, and tested;
//! 3. the *new* base installs and tests its engine. The pair of the current base stays
//!    registered as the previous one, and a base always finds the pair of its own version;
//! 4. `current` changes with one rename.
//!
//! So a cut before 4 leaves the old base with its old engine, and after it the new base with
//! its new one.

use super::files::Downloads;
use super::{Found, Installation, Plan, Progress, Step, cut, engine_error, too_old};
use nautaz_update::fetch::Fetch;
use nautaz_update::install::{self as managed, HealthCheck, InstallRequest};
use nautaz_update::installed::Copy;
use nautaz_update::release::Offer;
use nautaz_update::{Result, UpdateError, current_platform, single};
use serde_json::{Value, json};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

const TEST_TIMEOUT: Duration = Duration::from_secs(120);
/// Extracting the runtime and opening a page with it.
const ENGINE_TIMEOUT: Duration = Duration::from_secs(600);

impl Installation {
    pub fn install(
        &self,
        fetch: &dyn Fetch,
        found: &Found,
        cancel: &AtomicBool,
        progress: Progress<'_>,
    ) -> Result<Value> {
        let release = &found.release.release;
        match found.offer {
            Offer::UpToDate => {
                return Ok(json!({"outcome": "upToDate", "version": self.version.to_string()}));
            }
            Offer::TooOld => return Err(too_old(release).error()),
            Offer::Available | Offer::Skipped => {}
        }
        if let Some(obstacle) = self.obstacle() {
            return Err(obstacle.error());
        }
        let plan = self.plan(release)?;
        let downloads = Downloads::open(self.cache.as_deref(), &release.version)?;
        self.download(fetch, &plan, &downloads, cancel, progress)?;
        match &self.copy {
            Copy::AppImage { path } => {
                let artifact = downloads.path(&plan.file);
                single::replace(path, &artifact, &plan.file.artifact(), &mut |new| {
                    progress(Step::Testing, 0, 0);
                    cut("testing");
                    let mut command = Command::new(new);
                    command.arg("healthcheck");
                    run(command, TEST_TIMEOUT, "the new version")?;
                    progress(Step::Installing, 0, 0);
                    cut("installing");
                    Ok(())
                })?;
            }
            Copy::Managed { root, .. } => {
                self.replace_managed(root, found, &plan, &downloads, progress)?;
            }
            Copy::Deb => {
                progress(Step::Installing, 0, 0);
                super::deb::install(&downloads.path(&plan.file), &plan.file)?;
            }
            _ => unreachable!("an obstacle"),
        }
        downloads.discard();
        Ok(json!({
            "outcome": "installed",
            "version": release.version,
            "previous": self.version.to_string(),
            "engine": plan.engine.map(|engine| engine.version),
            // What is running goes on with the version it started with.
            "restart": "Restart Nautaz to use it",
        }))
    }

    pub(super) fn download(
        &self,
        fetch: &dyn Fetch,
        plan: &Plan,
        downloads: &Downloads,
        cancel: &AtomicBool,
        progress: Progress<'_>,
    ) -> Result<()> {
        let mut installs = Vec::new();
        match &self.copy {
            Copy::AppImage { path } => {
                installs.push((path.parent().unwrap_or(path), plan.file.size));
            }
            Copy::Managed { root, .. } => installs.push((root.as_path(), plan.file.on_disk())),
            _ => installs.push((Path::new("/opt"), plan.file.on_disk())),
        }
        if let (Some(engine), Some(root)) = (&plan.engine, &self.engines) {
            installs.push((root, engine.disk_bytes()));
        }
        let files: Vec<_> = plan.files().collect();
        downloads.get(fetch, &files, &installs, cancel, progress)
    }

    fn replace_managed(
        &self,
        root: &Path,
        found: &Found,
        plan: &Plan,
        downloads: &Downloads,
        progress: Progress<'_>,
    ) -> Result<()> {
        if managed::status(root)?.interrupted {
            managed::rollback(root)?;
        }
        self.align_engine()?;
        let platform = current_platform();
        let artifact = downloads.path(&plan.file);
        managed::install(InstallRequest {
            root,
            manifest: &found.release.release.manifest(&plan.file, &platform),
            artifact: &artifact,
            platform: &platform,
            // Tested below, before the switch.
            health: HealthCheck::Skip,
            health_timeout: TEST_TIMEOUT,
            prepare: &mut |new| {
                progress(Step::Testing, 0, 0);
                cut("testing");
                let check = Command::new(new.join(managed::BUNDLED_HEALTH_CHECK));
                run(check, TEST_TIMEOUT, "the new version")?;
                if let Some(engine) = &plan.engine {
                    cut("engine");
                    let mut command = Command::new(new.join("bin/nautaz"));
                    command
                        .args(["engines", "install", "--yes", "--from"])
                        .arg(downloads.path(&engine.descriptor));
                    run(command, ENGINE_TIMEOUT, "the Chromium of the new version")?;
                }
                progress(Step::Installing, 0, 0);
                cut("installing");
                Ok(())
            },
        })
        .map(drop)
    }

    /// See [`nautaz_engines::install::align`].
    fn align_engine(&self) -> Result<()> {
        if let Some(store) = self.store()? {
            let host = nautaz_engines::Host::current(&self.version.to_string());
            nautaz_engines::install::align(&store, "chromium", &host).map_err(engine_error)?;
        }
        Ok(())
    }

    /// Goes back to the version before the last update, where the copy keeps it.
    pub fn rollback(&self) -> Result<Value> {
        let value = match &self.copy {
            Copy::AppImage { path } => {
                single::rollback(path)?;
                json!({"outcome": "rolledBack", "from": self.version.to_string()})
            }
            Copy::Managed { root, .. } => {
                let report = managed::rollback(root)?;
                self.align_engine()?;
                serde_json::to_value(report).expect("report serializes")
            }
            Copy::Deb => {
                return Err(UpdateError::new(
                    "ROLLBACK_UNAVAILABLE",
                    "the system does not keep the previous package; download it from https://github.com/GustavoGutierrez/nautaz/releases and install it with: sudo apt install --allow-downgrades ./<file>.deb",
                ));
            }
            _ => {
                return Err(UpdateError::new(
                    "ROLLBACK_UNAVAILABLE",
                    "this copy does not keep a previous version",
                ));
            }
        };
        // Nobody wants to be offered at once the version just left.
        if value["outcome"] == "rolledBack"
            && let Some(left) = value["from"].as_str()
            && let Err(error) = self.change_settings(|settings| {
                settings.skipped = Some(left.into());
            })
        {
            tracing::warn!(%error, "the version left was not saved");
        }
        Ok(value)
    }
}

/// The environment of the user, without what this process or its package added to it.
pub fn clean(command: &mut Command) {
    let current = std::env::var("LD_LIBRARY_PATH").ok();
    let path = if super::BASE.get().is_some() {
        nautaz_engines::handoff::original_library_path(current.as_deref().map(AsRef::as_ref))
    } else {
        let launcher = std::env::var(managed::LAUNCHER_LIB_ENV).ok();
        managed::child_library_path(current.as_deref(), launcher.as_deref()).map(Into::into)
    };
    match path {
        Some(path) => command.env("LD_LIBRARY_PATH", path),
        None => command.env_remove("LD_LIBRARY_PATH"),
    };
    for name in [
        managed::LAUNCHER_LIB_ENV,
        "APPIMAGE",
        "APPDIR",
        "ARGV0",
        "OWD",
    ] {
        command.env_remove(name);
    }
}

/// Runs a program of the new version. Its output goes to a file, whose end explains a failure.
fn run(mut command: Command, timeout: Duration, what: &str) -> Result<()> {
    let failed = |why: String| UpdateError::new("UPDATE_TEST_FAILED", format!("{what}: {why}"));
    clean(&mut command);
    let mut log = tempfile().map_err(|error| failed(error.to_string()))?;
    let output = |log: &std::fs::File| log.try_clone().map(Stdio::from);
    let outputs = output(&log).and_then(|out| Ok((out, output(&log)?)));
    let (stdout, stderr) = outputs.map_err(|error| failed(error.to_string()))?;
    command
        .env("NAUTAZ_NO_UPDATE_CHECK", "1")
        .stdin(Stdio::null())
        .stdout(stdout)
        .stderr(stderr)
        .process_group(0);
    let mut child = nautaz_runtime::file_lock::spawn_written(&mut command)
        .map_err(|error| failed(error.to_string()))?;
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(50)),
            _ => {
                // SAFETY: the child leads its own process group (process_group(0)).
                unsafe { libc::kill(-(child.id() as i32), libc::SIGKILL) };
                let _ = child.wait();
                break None;
            }
        }
    };
    if status.is_some_and(|status| status.success()) {
        return Ok(());
    }
    use std::io::{Read, Seek};
    let mut text = String::new();
    let _ = log.rewind();
    let _ = log.take(1 << 20).read_to_string(&mut text);
    let tail: Vec<&str> = text.lines().rev().take(3).collect();
    let tail = tail.into_iter().rev().collect::<Vec<_>>().join(" / ");
    Err(failed(match status {
        Some(status) => format!("{status}. {tail}"),
        None => format!("no answer in {} s. {tail}", timeout.as_secs()),
    }))
}

/// A file without a name.
pub(super) fn tempfile() -> std::io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    // The clock alone is not enough: two threads can read the same instant.
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let path = std::env::temp_dir().join(format!(
        "nautaz-update-{}-{}-{}.log",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos()),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let file = std::fs::OpenOptions::new()
        .read(true)
        .append(true)
        .create_new(true)
        .mode(0o600)
        .open(&path)?;
    std::fs::remove_file(&path)?;
    Ok(file)
}
