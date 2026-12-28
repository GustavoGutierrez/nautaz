//! Specs 055/056: health check of an engine package before it becomes active.
//!
//! Runs the package's own executable as `serve --headless` with everything disposable
//! (HOME, profile, outputs, socket) and does what a user would: open a local page, find a
//! button, click it, see the effect and take a screenshot. Then it must shut down cleanly
//! and leave no process behind.

use crate::client::daemon_call;
use nautaz_protocol::{CommandError, EngineDefaults, EngineIdentity, EngineName};
use nautaz_runtime::cancel::CancelRegistry;
use nautaz_runtime::engine::BrowserEngine;
use nautaz_runtime::executor::{ExecutorSource, Launch};
use nautaz_runtime::file_lock::FileLock;
use nautaz_runtime::no_engine::NoEngine;
use nautaz_runtime::router::EngineRouter;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const START_TIMEOUT: Duration = Duration::from_secs(30);
const STOP_TIMEOUT: Duration = Duration::from_secs(15);

/// The shared library a loader error names (`error while loading shared libraries: X: ...`).
pub fn missing_library(stderr: &str) -> Option<&str> {
    let (_, rest) = stderr.split_once("error while loading shared libraries: ")?;
    rest.split_once(':').map(|(library, _)| library)
}

/// Runs the check. `work` is a disposable folder that the caller deletes.
pub fn check(entrypoint: &Path, runtime: &Path, work: &Path) -> Result<(), CommandError> {
    let runtime_dir = RuntimeDir::new().map_err(|error| failed("prepare", error))?;
    let mut engine = Engine::start(entrypoint, runtime, work, &runtime_dir)?;
    let result = engine
        .wait_for_socket()
        .and_then(|()| exercise(&engine.socket))
        .and_then(|()| engine.stop());
    result.map_err(|error| engine.explain(error))
}

/// Runs one command of the check.
type Call<'a> = dyn Fn(&str, Value) -> Result<Value, CommandError> + 'a;

fn failed(phase: &str, why: impl std::fmt::Display) -> CommandError {
    CommandError::new("ENGINE_HEALTHCHECK_FAILED", format!("{phase}: {why}"))
}

/// Unix socket paths are limited to about 100 bytes, so Nautaz's socket and the one Chromium
/// creates in `TMPDIR` get a short folder instead of living under the engines folder.
///
/// The folder is locked while this process or the engine it started lives. A killed check
/// leaves it behind, and the next one deletes it.
struct RuntimeDir {
    path: PathBuf,
    lock: FileLock,
}

const RUNTIME_DIR_PREFIX: &str = "nautaz-eh-";

impl RuntimeDir {
    fn new() -> io::Result<Self> {
        Self::new_in(Path::new("/tmp"))
    }

    fn new_in(root: &Path) -> io::Result<Self> {
        delete_stale(root);
        for attempt in 0u32.. {
            let name = format!("{RUNTIME_DIR_PREFIX}{}-{attempt}", std::process::id());
            let path = root.join(name);
            // Not recursive: fails if somebody else already has that name.
            match std::fs::DirBuilder::new().mode(0o700).create(&path) {
                Ok(()) => {
                    let lock = lock_folder(&path)?
                        .ok_or_else(|| io::Error::other("the new folder is locked"))?;
                    return Ok(Self { path, lock });
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists && attempt < 100 => {}
                Err(error) => return Err(error),
            }
        }
        unreachable!("the loop returns")
    }
}

impl Drop for RuntimeDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// The exclusive lock of a folder; `None` if somebody has it. Never through a link.
fn lock_folder(path: &Path) -> io::Result<Option<FileLock>> {
    let file = File::options()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(path)?;
    FileLock::try_new(file)
}

/// Deletes the folders of checks that were killed: named and created as [`RuntimeDir`] does,
/// of this user, whose process is gone and that nothing keeps locked. Best effort.
fn delete_stale(root: &Path) {
    for entry in std::fs::read_dir(root).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let pid = name
            .to_str()
            .and_then(|name| name.strip_prefix(RUNTIME_DIR_PREFIX)?.split_once('-'))
            .filter(|(_, attempt)| attempt.parse::<u32>().is_ok())
            .and_then(|(pid, _)| pid.parse::<libc::pid_t>().ok())
            .filter(|pid| *pid > 0);
        let Some(pid) = pid else { continue };
        // SAFETY: signal 0 only checks that the process exists.
        let gone = unsafe { libc::kill(pid, 0) } == -1
            && io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH);
        if gone
            && let Ok(Some(mut lock)) = lock_folder(&entry.path())
            && let Ok(metadata) = lock.file().metadata()
            // SAFETY: always succeeds, touches no memory.
            && metadata.uid() == unsafe { libc::geteuid() }
            && metadata.mode() & 0o7777 == 0o700
        {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

struct Engine {
    child: Child,
    entrypoint: PathBuf,
    runtime: PathBuf,
    socket: PathBuf,
    stderr: PathBuf,
    exit: Option<ExitStatus>,
}

impl Engine {
    fn start(
        entrypoint: &Path,
        runtime: &Path,
        work: &Path,
        runtime_dir: &RuntimeDir,
    ) -> Result<Self, CommandError> {
        let lock = runtime_dir.lock.as_raw_fd();
        let runtime_dir = &runtime_dir.path;
        let socket = runtime_dir.join("n.sock");
        let stderr = work.join("engine.stderr");
        let log = File::create(&stderr).map_err(|error| failed("prepare", error))?;
        let mut command = Command::new(entrypoint);
        command
            .args(["serve", "--headless", "--socket"])
            .arg(&socket)
            .arg("--profile")
            .arg(work.join("profile"))
            .env_clear()
            // What the loader and the locale need; nothing that points to the user's data,
            // session bus or display.
            .envs(
                ["PATH", "LANG", "LC_ALL", "TZ"]
                    .iter()
                    .filter_map(|name| std::env::var_os(name).map(|value| (*name, value))),
            )
            .env(
                "LD_LIBRARY_PATH",
                match std::env::var_os("LD_LIBRARY_PATH").filter(|path| !path.is_empty()) {
                    Some(current) => {
                        let mut path = runtime.as_os_str().to_os_string();
                        path.push(":");
                        path.push(current);
                        path
                    }
                    None => runtime.as_os_str().to_os_string(),
                },
            )
            .env("HOME", work)
            .env("TMPDIR", runtime_dir)
            .env("XDG_RUNTIME_DIR", runtime_dir)
            .env("NAUTAZ_ARTIFACTS", work.join("artifacts"))
            // A test never looks for updates (spec 059).
            .env("NAUTAZ_NO_UPDATE_CHECK", "1")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(log)
            .process_group(0);
        // SAFETY: both calls are async-signal-safe and touch only the new process.
        unsafe {
            command.pre_exec(move || {
                // The folder stays locked while the engine lives, whatever happens to us.
                libc::fcntl(lock, libc::F_SETFD, 0);
                // An interrupted install must not leave an engine running.
                #[cfg(target_os = "linux")]
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
                Ok(())
            });
        }
        let child = nautaz_runtime::file_lock::spawn_written(&mut command)
            .map_err(|error| failed("start", error))?;
        Ok(Self {
            child,
            entrypoint: entrypoint.into(),
            runtime: runtime.into(),
            socket,
            stderr,
            exit: None,
        })
    }

    fn exited(&mut self) -> bool {
        if self.exit.is_none() {
            self.exit = self.child.try_wait().ok().flatten();
        }
        self.exit.is_some()
    }

    fn wait_for_socket(&mut self) -> Result<(), CommandError> {
        let started = Instant::now();
        while !self.socket.exists() {
            if self.exited() {
                return Err(failed("start", "the engine ended"));
            }
            if started.elapsed() > START_TIMEOUT {
                return Err(failed(
                    "start",
                    "the engine did not open its socket in time",
                ));
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        Ok(())
    }

    fn stop(&mut self) -> Result<(), CommandError> {
        daemon_call(&self.socket, "shutdown", &Value::Null, "health")
            .map_err(|error| failed("shutdown", error))?;
        let started = Instant::now();
        while !self.exited() {
            if started.elapsed() > STOP_TIMEOUT {
                return Err(failed("shutdown", "the engine did not end in time"));
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        if !self.exit.is_some_and(|status| status.success()) {
            return Err(failed("shutdown", "the engine ended with an error"));
        }
        while self.group_alive() {
            if started.elapsed() > STOP_TIMEOUT {
                return Err(failed("shutdown", "the engine left processes running"));
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        Ok(())
    }

    fn group(&self) -> libc::pid_t {
        self.child.id() as libc::pid_t
    }

    fn group_alive(&self) -> bool {
        // SAFETY: signal 0 only checks that the group exists.
        unsafe { libc::kill(-self.group(), 0) == 0 }
    }

    /// Adds how the engine ended and the end of its log.
    fn explain(&mut self, error: CommandError) -> CommandError {
        let log = tail(&self.stderr);
        if let Some(library) = missing_library(&log) {
            // The loader stops at the first one.
            let mut all = not_found_by(&self.entrypoint, &self.runtime);
            if all.is_empty() {
                all.push(library.to_owned());
            }
            return dependencies_missing(&all);
        }
        let mut message = error.message;
        if self.exited()
            && let Some(status) = self.exit
        {
            message.push_str(&match (status.code(), status.signal()) {
                (Some(code), _) => format!(" (exit code {code})"),
                (_, Some(signal)) => format!(" (signal {signal})"),
                _ => String::new(),
            });
        }
        if !log.trim().is_empty() {
            message.push_str("; engine log: ");
            message.push_str(log.trim());
        }
        CommandError::new("ENGINE_HEALTHCHECK_FAILED", message)
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        if self.group_alive() {
            // SAFETY: the group was created for this child and still has members.
            unsafe { libc::kill(-self.group(), libc::SIGKILL) };
        }
        let _ = self.child.wait();
    }
}

fn tail(path: &Path) -> String {
    let read = || -> io::Result<String> {
        let mut file = File::open(path)?;
        let length = file.metadata()?.len();
        file.seek(SeekFrom::Start(length.saturating_sub(2000)))?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    };
    read().unwrap_or_default()
}

/// [`check`] for an engine that runs as an executor (spec 056, M16): its process, driven by
/// this one through the same router as in use.
pub fn check_executor(launch: Launch, work: &Path) -> Result<(), CommandError> {
    let runtime = launch.library_dir.clone();
    open_page(launch, work).map_err(|error| {
        // The executor speaks for its browser, but not why the system could not load it.
        let missing = runtime
            .map(|dir| missing_libraries(&dir))
            .unwrap_or_default();
        if missing.is_empty() {
            return error;
        }
        dependencies_missing(&missing)
    })
}

fn dependencies_missing(libraries: &[String]) -> CommandError {
    CommandError::new(
        "ENGINE_DEPENDENCY_MISSING",
        format!(
            "this system lacks {}, which the engine needs; install the packages that provide them",
            libraries.join(", ")
        ),
    )
}

/// The loader of every glibc system of the only platform with executors.
const LOADER: &str = "/lib64/ld-linux-x86-64.so.2";

/// What the libraries of a runtime need and the system does not have. The loader only lists:
/// nothing of the engine runs.
fn missing_libraries(runtime: &Path) -> Vec<String> {
    let mut dirs = vec![runtime.to_owned()];
    let children = std::fs::read_dir(runtime).into_iter().flatten().flatten();
    dirs.extend(
        children
            .map(|entry| entry.path())
            .filter(|path| path.is_dir()),
    );
    let mut missing = std::collections::BTreeSet::new();
    for dir in &dirs {
        let files = std::fs::read_dir(dir).into_iter().flatten().flatten();
        for file in files.map(|entry| entry.path()) {
            if file.extension().is_some_and(|extension| extension == "so") {
                missing.extend(not_found_by(&file, dir));
            }
        }
    }
    missing.into_iter().collect()
}

/// What a program or library needs, all of it, and is neither in `libraries` nor in the system.
fn not_found_by(file: &Path, libraries: &Path) -> Vec<String> {
    let list = Command::new(LOADER)
        .arg(file)
        .env_clear()
        // As `ldd` does: with `--list` the loader stops at the first one missing.
        .env("LD_TRACE_LOADED_OBJECTS", "1")
        .env("LD_LIBRARY_PATH", libraries)
        .stdin(Stdio::null())
        .output();
    list.map_or_else(
        |_| Vec::new(),
        |list| not_found(&String::from_utf8_lossy(&list.stdout)),
    )
}

/// The names of `libx.so.1 => not found` in the list of the loader.
fn not_found(list: &str) -> Vec<String> {
    list.lines()
        .filter_map(|line| line.trim().strip_suffix("=> not found"))
        .map(|name| name.trim().to_owned())
        .collect()
}

fn open_page(launch: Launch, work: &Path) -> Result<(), CommandError> {
    struct One(EngineIdentity, Mutex<Option<Launch>>);
    impl ExecutorSource for One {
        fn list(&self) -> Vec<EngineIdentity> {
            vec![self.0.clone()]
        }
        fn launch(&self, _: EngineName, _: Option<&str>) -> Result<Launch, CommandError> {
            let launch = self.1.lock().unwrap().take();
            launch.ok_or_else(|| failed("start", "the engine was started twice"))
        }
    }
    let identity = launch
        .identity
        .clone()
        .ok_or_else(|| failed("start", "unknown engine"))?;
    let cancel = Arc::new(CancelRegistry::default());
    let defaults = EngineDefaults {
        serve: Some(identity.name),
        ..Default::default()
    };
    let engine = RefCell::new(EngineRouter::new(
        Box::new(NoEngine::new(cancel.clone())),
        None,
        defaults,
        vec![Arc::new(One(identity, Mutex::new(Some(launch))))],
        cancel,
    ));
    let result = use_page(&|method, params| {
        let command = json!({"method": method, "params": params});
        serde_json::from_value(command)
            .map_err(|error| failed(method, error))
            .and_then(|command| engine.borrow_mut().execute(command))
            .and_then(|mut answer| {
                // The outputs of this process are the user's; keep nothing there.
                if let Some(path) = answer["path"].as_str().map(PathBuf::from) {
                    let moved = work.join("check.png");
                    std::fs::copy(&path, &moved).map_err(|error| failed(method, error))?;
                    let _ = std::fs::remove_file(path);
                    answer["path"] = json!(moved);
                }
                Ok(answer)
            })
            .map_err(|error| failed(method, error))
    });
    engine.borrow_mut().close_all();
    let started = Instant::now();
    while !engine.borrow().closing_done() {
        if started.elapsed() > STOP_TIMEOUT {
            return Err(failed("shutdown", "the engine did not end in time"));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    result
}

fn exercise(socket: &Path) -> Result<(), CommandError> {
    let call = |method: &str, params: Value| {
        daemon_call(socket, method, &params, "health").map_err(|error| failed(method, error))
    };
    let capabilities = call("capabilities", Value::Null)?;
    if capabilities["engine"] != "cef" {
        return Err(failed(
            "capabilities",
            format!("engine {}", capabilities["engine"]),
        ));
    }
    use_page(&call)
}

/// What a user would do, on a local page.
fn use_page(call: &Call<'_>) -> Result<(), CommandError> {
    let url = crate::doctor::serve_page(
        "<!doctype html><title>Nautaz engine check</title><button onclick=\"document.querySelector('p').textContent='engine-'+'works'\">Check</button><p>waiting</p>"
            .into(),
    )
    .map_err(|error| failed("prepare", error))?;
    let created = call("space.create", json!({}))?;
    let space = created["space"]
        .as_str()
        .ok_or_else(|| failed("space.create", "no space id"))?;
    call("navigate", json!({"space": space, "url": url}))?;
    let wait = |condition: Value| {
        call(
            "wait",
            json!({"space": space, "condition": condition, "timeoutMs": 20000}),
        )
    };
    wait(json!({"kind": "load"}))?;
    let button = json!({"role": "button", "name": "Check"});
    call("click", json!({"space": space, "locator": button}))?;
    wait(json!({"kind": "text", "text": "engine-works"}))?;
    let shot = call("screenshot", json!({"space": space}))?;
    let image = shot["path"]
        .as_str()
        .and_then(|path| std::fs::read(path).ok())
        .unwrap_or_default();
    if !image.starts_with(b"\x89PNG") {
        return Err(failed("screenshot", "no PNG was written"));
    }
    call("space.close", json!({"space": space}))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn m09_the_missing_libraries_of_an_executor_are_named() {
        let list = "\tlinux-vdso.so.1 (0x00007ffd)\n\tlibgtk-3.so.0 => not found\n\tlibc.so.6 => /lib/libc.so.6 (0x7f)\n\tlibasound.so.2 => not found\n";
        assert_eq!(not_found(list), ["libgtk-3.so.0", "libasound.so.2"]);
        assert!(not_found("").is_empty());
        assert!(missing_libraries(Path::new("/nonexistent")).is_empty());
    }

    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;

    #[test]
    fn e10_a_missing_library_is_named() {
        let text = "/e/nautaz: error while loading shared libraries: libnss3.so: cannot open shared object file: No such file or directory\n";
        assert_eq!(missing_library(text), Some("libnss3.so"));
        assert_eq!(missing_library("panicked at x"), None);
    }

    fn check(script: &str) -> CommandError {
        let work = std::env::temp_dir().join(format!(
            "nautaz-health-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&work).unwrap();
        let engine: PathBuf = work.join("engine");
        std::fs::write(&engine, format!("#!/bin/sh\n{script}\n")).unwrap();
        std::fs::set_permissions(&engine, std::fs::Permissions::from_mode(0o755)).unwrap();
        let error = super::check(&engine, &work, &work).unwrap_err();
        std::fs::remove_dir_all(&work).unwrap();
        error
    }

    #[test]
    fn e10_an_engine_that_cannot_start_says_why() {
        let error = check(
            "echo 'x: error while loading shared libraries: libnss3.so: cannot open' >&2; exit 127",
        );
        assert_eq!(error.code, "ENGINE_DEPENDENCY_MISSING");
        assert!(error.message.contains("libnss3.so"), "{error}");
        let error = check("echo boom >&2; exit 3");
        assert_eq!(error.code, "ENGINE_HEALTHCHECK_FAILED");
        assert!(error.message.contains("boom"), "{error}");
    }

    #[test]
    fn m09_the_engine_runs_in_a_disposable_environment() {
        let error =
            check("echo \"home=$HOME tmp=$TMPDIR x=$NAUTAZ_ENGINES_DIR args=$*\" >&2; exit 3");
        let message = &error.message;
        assert!(
            message.contains("home=/") && message.contains("nautaz-health-"),
            "{message}"
        );
        // Chromium puts a socket in TMPDIR and aborts if its path is too long, which a
        // staging folder under a long home easily is.
        assert!(message.contains("tmp=/tmp/nautaz-eh-"), "{message}");
        assert!(
            message.contains("x= args=serve --headless --socket /"),
            "{message}"
        );
    }

    #[test]
    fn m09_folders_of_killed_checks_are_deleted_and_only_those() {
        let root = std::env::temp_dir().join(format!("nautaz-stale-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let mut ended = Command::new("true").spawn().unwrap();
        let dead = ended.id();
        ended.wait().unwrap();
        let make = |name: String, mode: u32| {
            let dir = root.join(name);
            std::fs::create_dir(&dir).unwrap();
            std::fs::write(dir.join("n.sock"), "").unwrap();
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(mode)).unwrap();
            dir
        };
        let stale = make(format!("nautaz-eh-{dead}-0"), 0o700);
        // Its installer was killed but something it started still runs there.
        let held = make(format!("nautaz-eh-{dead}-1"), 0o700);
        let mut holder = lock_folder(&held).unwrap().unwrap();
        // What a child between `fork` and `exec` has (spec 058, C1).
        let _copy = holder.file().try_clone().unwrap();
        let target = make("target".into(), 0o700);
        let link = root.join(format!("nautaz-eh-{dead}-2"));
        std::os::unix::fs::symlink(&target, &link).unwrap();
        let kept = [
            held.clone(),
            target,
            link,
            make(format!("nautaz-eh-{}-0", std::process::id()), 0o700),
            // Not as this program creates them.
            make(format!("nautaz-eh-{dead}-3"), 0o755),
            make(format!("nautaz-eh-{dead}-x"), 0o700),
            make(format!("nautaz-eh-{dead}"), 0o700),
            make(format!("nautaz-other-{dead}-0"), 0o700),
        ];
        let new = RuntimeDir::new_in(&root).unwrap();
        assert!(!stale.exists());
        for path in &kept {
            assert!(path.symlink_metadata().is_ok(), "{path:?}");
        }
        assert!(
            lock_folder(&new.path).unwrap().is_none(),
            "locked while used"
        );
        drop(holder);
        drop(new);
        drop(RuntimeDir::new_in(&root).unwrap());
        assert!(!held.exists());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn m09_the_engine_keeps_its_folder_locked_if_the_installer_dies() {
        // The lock is a descriptor of the folder that the engine inherits.
        let error = check("ls -l /proc/self/fd >&2; exit 3");
        assert!(error.message.contains("-> /tmp/nautaz-eh-"), "{error}");
    }
}
