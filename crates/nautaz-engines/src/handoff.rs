//! The base process becomes the engine (Unix): `execve` of the adapter's executable with the
//! runtime's folder first in `LD_LIBRARY_PATH`. Same pid, arguments, stdio and signals; no parent
//! stays behind.
//!
//! One variable crosses over, `NAUTAZ_ENGINE_HANDOFF=<pid>:<lease fds>:<base executable>`.
//! `execve` keeps the pid, so only the process it was meant for believes it, and that process
//! drops it at once ([`adopt`]) so no child ever sees it.

use crate::select::{BuildState, Candidate, Choice, Source, choose};
use crate::store::{Lease, Store};
use crate::{EngineError, Host, Mode, Result};
use nautaz_protocol::{EngineIdentity, EngineName};
use std::ffi::{OsStr, OsString};
use std::io;
use std::os::fd::RawFd;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const ENV_HANDOFF: &str = "NAUTAZ_ENGINE_HANDOFF";

/// A build chosen, checked and leased, ready to run.
#[derive(Debug)]
pub struct Prepared {
    pub engine: EngineName,
    pub build_id: String,
    /// What the engine has to say of itself.
    pub identity: EngineIdentity,
    pub source: Source,
    pub entrypoint: PathBuf,
    pub runtime: PathBuf,
    lease: Lease,
}

/// What a process that was started by a hand-off learns from it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Adopted {
    /// The `nautaz` the user runs; agents must be configured with it, not with the engine.
    pub base: PathBuf,
    /// The build it runs. Several can share one adapter, so its executable does not say.
    pub build: Option<String>,
}

/// The engine's folder, then whatever the user had, as the full package's launcher does.
pub fn library_path(runtime: &Path, current: Option<&OsStr>) -> OsString {
    let mut path = runtime.as_os_str().to_os_string();
    if let Some(current) = current.filter(|current| !current.is_empty()) {
        path.push(":");
        path.push(current);
    }
    path
}

fn marker(pid: u32, fds: &[RawFd], base: &Path) -> OsString {
    let fds: Vec<String> = fds.iter().map(RawFd::to_string).collect();
    let mut marker = OsString::from(format!("{pid}:{}:", fds.join(",")));
    marker.push(base);
    marker
}

/// `(lease fds, base)` of a marker written for `pid`.
fn parse_marker(marker: &OsStr, pid: u32) -> Option<(Vec<RawFd>, PathBuf)> {
    let mut parts = marker.as_bytes().splitn(3, |byte| *byte == b':');
    let mut text = || std::str::from_utf8(parts.next()?).ok();
    let (owner, fds) = (text()?.parse::<u32>().ok()?, text()?);
    let fds: Vec<RawFd> = fds
        .split(',')
        .map(|fd| fd.parse().ok())
        .collect::<Option<_>>()?;
    let base = parts.next().filter(|base| !base.is_empty())?;
    (owner == pid && fds.iter().all(|fd| *fd > 2))
        .then(|| (fds, OsString::from_vec(base.to_vec()).into()))
}

/// Reads and removes the marker. Call it first thing in `main`, before any thread exists.
///
/// The lease stays open for the life of the process but stops being inherited, so a helper
/// it starts (`ffmpeg`, `xdg-open`) cannot keep the build "in use" after it ends.
pub fn adopt() -> Option<Adopted> {
    let marker = std::env::var_os(ENV_HANDOFF)?;
    // SAFETY: called from `main` while the process has a single thread.
    unsafe { std::env::remove_var(ENV_HANDOFF) };
    let (fds, base) = parse_marker(&marker, std::process::id())?;
    fds.iter()
        .try_for_each(|fd| set_inherited(*fd, false))
        .ok()?;
    let build = fds.iter().find_map(|fd| leased_build(*fd));
    Some(Adopted { base, build })
}

/// The build whose descriptor `fd` keeps leased; `None` for the lease of a component.
fn leased_build(fd: RawFd) -> Option<String> {
    let file = std::fs::read_link(format!("/proc/self/fd/{fd}")).ok()?;
    file.file_name()?
        .to_str()?
        .starts_with(crate::descriptor::DESCRIPTOR_FILE)
        .then(|| file.parent()?.file_name()?.to_str().map(str::to_owned))?
}

fn set_inherited(fd: RawFd, inherited: bool) -> io::Result<()> {
    let flags = if inherited { 0 } else { libc::FD_CLOEXEC };
    // SAFETY: changes a flag of a descriptor; a wrong number is only an error.
    if unsafe { libc::fcntl(fd, libc::F_SETFD, flags) } == -1 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Chooses the build for `mode` and takes its lease. `None`: no engine to run.
pub fn prepare(
    store: Option<&Store>,
    host: &Host,
    preferred: Option<EngineName>,
    mode: Mode,
) -> Result<Option<Prepared>> {
    let Some(store) = store else {
        // Nothing was ever installed; a preference still has to be honoured.
        choose(preferred, &[], mode)?;
        return Ok(None);
    };
    lease_choice(store, &|| choose(preferred, &store.candidates(host)?, mode))
}

/// The installed engines that run in a process of their own and can start now: the active
/// build of each first.
pub fn executors(store: &Store, host: &Host) -> Result<Vec<EngineIdentity>> {
    let mut ready: Vec<Candidate> = store
        .candidates(host)?
        .into_iter()
        .filter(|c| c.engine != EngineName::Chromium && c.state == BuildState::Ready)
        .collect();
    ready.sort_by_key(|candidate| (candidate.engine, !candidate.active));
    let registry = store.registry()?;
    let identity = |candidate: Candidate| {
        let name = candidate.engine.as_str();
        let record = registry
            .engines
            .get(name)?
            .builds
            .get(&candidate.build_id)?;
        let dir = store.build_dir(name, &record.platform, &candidate.build_id);
        Some(EngineIdentity {
            name: candidate.engine,
            version: store.descriptor(&dir, record).ok()?.version,
            build: candidate.build_id,
        })
    };
    Ok(ready.into_iter().filter_map(identity).collect())
}

/// Takes the lease of one build that [`executors`] listed.
pub fn prepare_executor(
    store: &Store,
    host: &Host,
    engine: EngineName,
    build: &str,
) -> Result<Prepared> {
    let chosen = || {
        let candidates = store.candidates(host)?;
        let found = candidates
            .iter()
            .find(|c| c.engine == engine && c.build_id == build);
        match found {
            Some(candidate) if candidate.state == BuildState::Ready => Ok(Some(Choice {
                engine,
                build_id: build.to_owned(),
                source: Source::Preference,
            })),
            Some(candidate) => Err(candidate.state.error(engine.as_str(), build)),
            None => Ok(None),
        }
    };
    lease_choice(store, &chosen)?.ok_or_else(|| {
        EngineError::new(
            nautaz_protocol::ENGINE_NOT_INSTALLED,
            format!("{} {build} is not installed", engine.as_str()),
        )
    })
}

fn lease_choice(
    store: &Store,
    choose: &dyn Fn() -> Result<Option<Choice>>,
) -> Result<Option<Prepared>> {
    // `engines list` and `remove` take the exclusive lease for a moment.
    for _ in 0..10 {
        let Some(choice) = choose()? else {
            return Ok(None);
        };
        let name = choice.engine.as_str();
        let registry = store.registry()?;
        let record = registry
            .engines
            .get(name)
            .and_then(|entry| entry.builds.get(&choice.build_id));
        if let Some(record) = record {
            let dir = store.build_dir(name, &record.platform, &choice.build_id);
            if let Ok(descriptor) = store.descriptor(&dir, record)
                && let Ok(Some(lease)) = store.lease(&dir, &descriptor)
                // Removed (or replaced) between choosing it and leasing it?
                && store.registry()? == registry
            {
                let (entrypoint, runtime) = store.launch_paths(&descriptor);
                return Ok(Some(Prepared {
                    engine: choice.engine,
                    build_id: choice.build_id,
                    identity: descriptor.identity(),
                    source: choice.source,
                    entrypoint,
                    runtime,
                    lease,
                }));
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Err(EngineError::new(
        "ENGINE_BUSY",
        "the engine is being installed or removed; try again when it finishes",
    ))
}

impl Prepared {
    /// What keeps the build installed while its executor runs.
    pub fn into_lease(self) -> Lease {
        self.lease
    }

    /// Replaces this process. Only returns if the system refused to run the engine.
    pub fn exec(self, args: impl IntoIterator<Item = OsString>, base: &Path) -> EngineError {
        let fds = self.lease.fds();
        if let Err(error) = fds.iter().try_for_each(|fd| set_inherited(*fd, true)) {
            return EngineError::new("ENGINE_IO", format!("keep the engine lease: {error}"));
        }
        let current = std::env::var_os("LD_LIBRARY_PATH");
        let error = std::process::Command::new(&self.entrypoint)
            .args(args)
            .env(
                "LD_LIBRARY_PATH",
                library_path(&self.runtime, current.as_deref()),
            )
            .env(ENV_HANDOFF, marker(std::process::id(), &fds, base))
            // Of a full package this process was started from, not of this engine.
            .env_remove("NAUTAZ_LAUNCHER_LIB")
            .exec();
        EngineError::new(
            "ENGINE_START_FAILED",
            format!("{}: {error}", self.entrypoint.display()),
        )
    }
}

/// `LD_LIBRARY_PATH` as it was before [`Prepared::exec`] put the runtime in front.
pub fn original_library_path(current: Option<&OsStr>) -> Option<OsString> {
    let current = current?.as_bytes();
    let colon = current.iter().position(|byte| *byte == b':')?;
    Some(OsString::from_vec(current[colon + 1..].to_vec()))
}

/// Ends and collects what the engine left behind. Chromium's helpers (`--type=...`) only stop
/// when `execve` closes their pipe, and the next program does not know them: they would stay
/// as zombies while it runs. Other children (a file manager the user opened) are left alone.
fn reap_engine_helpers(limit: Duration) {
    let deadline = std::time::Instant::now() + limit;
    let mut helpers: Vec<libc::pid_t> = children().into_iter().filter(|p| is_helper(*p)).collect();
    for pid in &helpers {
        // SAFETY: a child not collected yet, so the number cannot be another process.
        unsafe { libc::kill(*pid, libc::SIGKILL) };
    }
    loop {
        // SAFETY: only collects children of this process; the status is not asked for.
        let ended = |pid| unsafe { libc::waitpid(pid, std::ptr::null_mut(), libc::WNOHANG) };
        helpers.retain(|pid| ended(*pid) == 0);
        while ended(-1) > 0 {}
        if helpers.is_empty() || std::time::Instant::now() >= deadline {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn children() -> Vec<libc::pid_t> {
    let threads = std::fs::read_dir("/proc/self/task").into_iter().flatten();
    threads
        .flatten()
        .filter_map(|thread| std::fs::read_to_string(thread.path().join("children")).ok())
        .flat_map(|list| {
            list.split_whitespace()
                .filter_map(|pid| pid.parse().ok())
                .collect::<Vec<_>>()
        })
        .collect()
}

fn is_helper(pid: libc::pid_t) -> bool {
    std::fs::read(format!("/proc/{pid}/cmdline")).is_ok_and(|line| {
        line.split(|byte| *byte == 0)
            .any(|argument| argument.starts_with(b"--type="))
    })
}

/// Restarts Nautaz: this process becomes `base` with the arguments it was started with, and
/// the base chooses the engine again. `clean` takes out of the environment what this program
/// or its engine added to the user's. Call it with every window, socket and engine already closed; it
/// only returns if the system refused.
pub fn relaunch(
    base: &Path,
    args: impl IntoIterator<Item = OsString>,
    clean: &dyn Fn(&mut std::process::Command),
) -> EngineError {
    let mut command = std::process::Command::new(base);
    command.args(args).env_remove(ENV_HANDOFF);
    clean(&mut command);
    reap_engine_helpers(Duration::from_secs(2));
    let error = command.exec();
    EngineError::new(
        "NAUTAZ_RESTART_FAILED",
        format!("{}: {error}", base.display()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::install::{Environment, inspect, install};
    use crate::testkit::{Temp, host, package};
    use crate::{descriptor::DESCRIPTOR_FILE, install, store};

    #[test]
    fn e02_the_users_library_path_is_kept_after_the_engine() {
        let path = |current: Option<&str>| {
            library_path(Path::new("/e/lib"), current.map(OsStr::new))
                .into_string()
                .unwrap()
        };
        assert_eq!(path(None), "/e/lib");
        assert_eq!(
            path(Some("")),
            "/e/lib",
            "empty would mean the current folder"
        );
        assert_eq!(path(Some("/a:/b")), "/e/lib:/a:/b");
        assert_eq!(path(Some("/a::/b")), "/e/lib:/a::/b");
    }

    #[test]
    fn n02_a_restart_gives_the_user_back_their_library_path() {
        for user in [None, Some("/a"), Some("/a:/b"), Some("/a::/b")] {
            let engine = library_path(Path::new("/e/lib"), user.map(OsStr::new));
            assert_eq!(
                original_library_path(Some(&engine)),
                user.map(OsString::from),
                "{user:?}"
            );
        }
        assert_eq!(original_library_path(None), None);
    }

    // The helpers are found in `/proc`; separate engines are only packaged for Linux.
    #[cfg(target_os = "linux")]
    #[test]
    fn n02_a_restart_leaves_no_zombie_behind() {
        // In a process of its own: collecting every child would disturb other tests.
        if std::env::var_os("NAUTAZ_TEST_REAP").is_none() {
            let done = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "handoff::tests::n02_a_restart_leaves_no_zombie_behind",
                ])
                .env("NAUTAZ_TEST_REAP", "1")
                .status();
            assert!(done.unwrap().success());
            return;
        }
        let run = |script, name| {
            let mut command = std::process::Command::new("sh");
            command.args(["-c", script, name]);
            // `read` waits on a pipe nobody writes to.
            command.stdin(std::process::Stdio::piped()).spawn().unwrap()
        };
        let mut done = run("exit 0", "x");
        let mut helper = run("read line", "--type=zygote");
        let mut other = run("read line", "x");
        std::thread::sleep(Duration::from_millis(300));
        let started = std::time::Instant::now();
        reap_engine_helpers(Duration::from_secs(5));
        assert!(
            started.elapsed() < Duration::from_secs(4),
            "it waits only for helpers"
        );
        assert!(done.try_wait().is_err(), "already collected");
        assert!(helper.try_wait().is_err(), "ended and collected");
        assert_eq!(
            other.try_wait().unwrap(),
            None,
            "not of the engine: left alone"
        );
        other.kill().unwrap();
        other.wait().unwrap();
    }

    #[test]
    fn e02_a_marker_is_only_for_the_process_it_names() {
        let text = marker(42, &[7, 8, 9], Path::new("/opt/a:b/nautaz"));
        assert_eq!(
            parse_marker(&text, 42),
            Some((vec![7, 8, 9], "/opt/a:b/nautaz".into()))
        );
        assert_eq!(parse_marker(&text, 43), None);
        for bad in [
            "",
            "42",
            "42:7",
            "42:x:/n",
            "x:7:/n",
            "42:7:",
            "42::/n",
            "42:7,:/n",
            "42:7,1:/n",
        ] {
            assert_eq!(parse_marker(OsStr::new(bad), 42), None, "{bad:?}");
        }
    }

    #[test]
    fn m12_a_prepared_engine_holds_its_build() {
        let temp = Temp::new("handoff");
        let folder = Store::create(&temp.0.join("engines")).unwrap();
        let ready = |preferred| prepare(Some(&folder), &host(), preferred, Mode::Headless);
        assert!(ready(None).unwrap().is_none());
        assert_eq!(
            ready(Some(EngineName::Chromium)).unwrap_err().code,
            "ENGINE_NOT_INSTALLED"
        );
        let signed = package(&temp.0, "a");
        let keys = [signed.key.verifying_key()];
        let package = inspect(&signed.envelope, &keys, &host()).unwrap();
        let mut env = Environment {
            host: &host(),
            health: &|_| Ok(()),
            free_bytes: &|_| None,
            progress: &mut |_, _| {},
            now: 0,
        };
        install(&folder, &package, &mut env).unwrap();
        let prepared = ready(None).unwrap().unwrap();
        assert_eq!(prepared.source, Source::Recommended);
        assert!(prepared.entrypoint.is_file());
        assert!(prepared.runtime.join("libcef.so").is_file());
        let named: Vec<_> = prepared
            .lease
            .fds()
            .into_iter()
            .filter_map(leased_build)
            .collect();
        // Read from `/proc`: elsewhere the build is not named, only leased.
        let expected: &[&str] = if cfg!(target_os = "linux") {
            &["a"]
        } else {
            &[]
        };
        assert_eq!(named, expected, "the lease says which build runs");
        let remove = || install::remove(&folder, "chromium", None, &mut || {});
        assert_eq!(remove().unwrap_err().code, "ENGINE_IN_USE");
        // A build being removed is never started.
        drop(prepared);
        let dir = folder.build_dir("chromium", "linux-x86_64", "a");
        let removing = store::lock_exclusive(&dir.join(DESCRIPTOR_FILE))
            .unwrap()
            .unwrap();
        assert_eq!(ready(None).unwrap_err().code, "ENGINE_BUSY");
        drop(removing);
        remove().unwrap();
        assert!(ready(None).unwrap().is_none());
    }
}
