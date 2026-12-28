//! One engine process (spec 056, M16): starts it, talks to it over a private stream and makes
//! sure nothing of it is left. The messages are `nautaz_protocol::executor`; what the engine
//! says is checked there and here, and a process that breaks the contract is killed.
//!
//! The stream is a socket pair whose other end only the executor inherits: no port, no path
//! another local process could open. The executor leads its own process group and dies with
//! Nautaz (closed stream and, on Linux, `PR_SET_PDEATHSIG`); an executor that starts processes
//! of its own must give them the same signal.

use nautaz_protocol::{
    CommandError, EngineIdentity, EngineName, ExecutorEvent, ExecutorRequest, Greeting,
};
#[cfg(unix)]
use nautaz_protocol::{ENGINE_WORKER_EXITED, ENGINE_WORKER_TIMEOUT};
use serde_json::Value;
use std::any::Any;
use std::ffi::OsString;
use std::path::PathBuf;
use std::time::Duration;

/// From the start of the process to its greeting.
pub const START_TIMEOUT: Duration = Duration::from_secs(30);
/// How long an executor has to answer after it was told to stop.
pub const GRACE: Duration = Duration::from_secs(2);
/// A process that repeats answers this often does not follow the contract.
#[cfg(unix)]
const MAX_DISCARDED: u64 = 64;

/// How to start the executor of one space.
pub struct Launch {
    pub engine: EngineName,
    pub program: PathBuf,
    pub args: Vec<OsString>,
    /// Private libraries of the package.
    pub library_dir: Option<PathBuf>,
    /// The only variables it gets besides the fixed ones.
    pub env: Vec<(String, String)>,
    /// What the package says it is; the greeting must agree.
    pub identity: Option<EngineIdentity>,
    /// Kept while the process runs: the lock that marks the installed package as in use.
    pub keep: Option<Box<dyn Any + Send>>,
}

/// Where executors come from. Asked on every new space, so one installed while Nautaz runs
/// can be used at once.
pub trait ExecutorSource: Send + Sync {
    fn list(&self) -> Vec<EngineIdentity>;
    /// `build`: that one exactly.
    fn launch(&self, engine: EngineName, build: Option<&str>) -> Result<Launch, CommandError>;
}

/// What the stream reports besides replies. Called on the reader thread, in order.
pub trait ExecutorObserver: Send {
    fn event(&mut self, event: ExecutorEvent);
    /// The number of documents seen, to date a reply.
    fn document(&self) -> u64;
    /// The process is gone or was killed; nothing else will be reported.
    fn gone(&mut self, reason: &str);
}

/// An answer and the document that was current when it arrived.
#[derive(Debug)]
pub struct Reply {
    pub result: Value,
    pub blob: Vec<u8>,
    pub document: u64,
}

/// Why a request has to be abandoned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stop {
    Cancelled,
    Closing,
}

#[cfg(unix)]
fn exited(reason: &str) -> CommandError {
    CommandError::new(
        ENGINE_WORKER_EXITED,
        format!(
            "the engine process of this space ended: {reason}; close the space and open another one"
        ),
    )
}

/// Text of the executor inside an error: short and printable.
#[cfg(unix)]
fn quoted(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(300)
        .collect()
}

#[cfg(unix)]
pub use process::Executor;

#[cfg(not(unix))]
pub use unsupported::Executor;

/// Engines with a process of their own need a private stream this system does not have yet.
#[cfg(not(unix))]
mod unsupported {
    use super::*;

    pub enum Executor {}

    impl Executor {
        pub fn start(
            launch: Launch,
            _size: (u32, u32),
            _observer: Box<dyn ExecutorObserver>,
            _stop: &dyn Fn() -> Option<Stop>,
        ) -> Result<Self, CommandError> {
            Err(CommandError::new(
                "ENGINE_PLATFORM_UNSUPPORTED",
                format!("{} does not run on this system", launch.engine.as_str()),
            ))
        }

        pub fn greeting(&self) -> &Greeting {
            match *self {}
        }

        pub fn is_gone(&self) -> bool {
            match *self {}
        }

        pub fn call(
            &mut self,
            _op: ExecutorRequest,
            _timeout: Duration,
            _stop: &dyn Fn() -> Option<Stop>,
        ) -> Result<Reply, CommandError> {
            match *self {}
        }

        pub fn shutdown(self) {
            match self {}
        }
    }
}

#[cfg(unix)]
mod process {
    use super::*;
    use nautaz_protocol::{
        ENV_EXECUTOR_FD, EXECUTOR_CONTRACT, ExecutorMessage, HostMessage, ReplyFate, RequestLedger,
        check_greeting, read_frame, write_frame,
    };
    use std::io::BufReader;
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::{DirBuilderExt, MetadataExt};
    use std::os::unix::net::UnixStream;
    use std::os::unix::process::CommandExt;
    use std::path::Path;
    use std::process::{Child, Command, Stdio};
    use std::sync::mpsc::{self, RecvTimeoutError};
    use std::sync::{Arc, Mutex};
    use std::time::Instant;

    const WORK_PREFIX: &str = "nautaz-executor-";

    /// Home and temporary folder of one executor, removed with it.
    struct WorkDir(PathBuf);

    impl WorkDir {
        fn new() -> std::io::Result<Self> {
            let base = std::env::temp_dir();
            remove_leftovers(&base);
            let dir = base.join(format!(
                "{WORK_PREFIX}{}-{}",
                std::process::id(),
                uuid::Uuid::new_v4()
            ));
            std::fs::DirBuilder::new().mode(0o700).create(&dir)?;
            Ok(Self(dir))
        }
    }

    impl Drop for WorkDir {
        fn drop(&mut self) {
            if let Err(error) = std::fs::remove_dir_all(&self.0) {
                tracing::warn!(dir = %self.0.display(), %error, "engine work folder not removed");
            }
        }
    }

    /// Folders of a Nautaz that was killed: exact name, this user, no such process.
    fn remove_leftovers(base: &Path) {
        let Ok(entries) = std::fs::read_dir(base) else {
            return;
        };
        // SAFETY: getuid has no preconditions and cannot fail.
        let uid = unsafe { libc::getuid() };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(owner) = name
                .to_str()
                .and_then(|name| name.strip_prefix(WORK_PREFIX))
                .and_then(|rest| rest.split_once('-'))
                .filter(|(_, id)| uuid::Uuid::parse_str(id).is_ok())
                .and_then(|(pid, _)| pid.parse::<i32>().ok())
                .filter(|pid| *pid > 0)
            else {
                continue;
            };
            let ours = std::fs::symlink_metadata(entry.path())
                .is_ok_and(|meta| meta.is_dir() && meta.uid() == uid);
            // SAFETY: signal 0 only checks that the process exists.
            let alive = unsafe { libc::kill(owner, 0) } == 0
                || std::io::Error::last_os_error().raw_os_error() != Some(libc::ESRCH);
            if ours && !alive {
                let _ = std::fs::remove_dir_all(entry.path());
            }
        }
    }

    /// The process group, killable by either thread until the leader is reaped.
    struct Group(Mutex<Option<i32>>);

    impl Group {
        fn kill(&self) {
            if let Some(pid) = *self.0.lock().unwrap() {
                // SAFETY: the leader was not reaped yet, so the group id is still ours.
                unsafe { libc::kill(-pid, libc::SIGKILL) };
            }
        }

        /// Kills whatever is left of the group, then reaps the leader.
        fn end(&self, child: &mut Child) {
            self.kill();
            let mut pid = self.0.lock().unwrap();
            let _ = child.wait();
            *pid = None;
        }
    }

    /// Whether the leader exited, without reaping it (its group id stays reserved).
    fn has_exited(pid: i32) -> bool {
        // SAFETY: `info` is a plain C struct the call fills; WNOWAIT leaves the child waitable.
        unsafe {
            let mut info: libc::siginfo_t = std::mem::zeroed();
            let flags = libc::WEXITED | libc::WNOHANG | libc::WNOWAIT;
            libc::waitid(libc::P_PID, pid as libc::id_t, &mut info, flags) == 0
                && info.si_signo == libc::SIGCHLD
        }
    }

    enum Incoming {
        Hello(ExecutorMessage),
        Reply { reply: Reply, error: Option<String> },
    }

    pub struct Executor {
        stream: UnixStream,
        child: Child,
        group: Arc<Group>,
        ledger: Arc<Mutex<RequestLedger>>,
        incoming: mpsc::Receiver<Incoming>,
        reader: Option<std::thread::JoinHandle<()>>,
        reason: Arc<Mutex<Option<String>>>,
        greeting: Greeting,
        /// Dropped after the process ended.
        _work: WorkDir,
        _keep: Option<Box<dyn Any + Send>>,
    }

    impl Executor {
        /// Starts the process and checks its greeting. Call it on the thread that outlives it:
        /// on Linux the executor dies when that thread does.
        pub fn start(
            launch: Launch,
            size: (u32, u32),
            observer: Box<dyn ExecutorObserver>,
            stop: &dyn Fn() -> Option<Stop>,
        ) -> Result<Self, CommandError> {
            let failed = |error: std::io::Error| {
                CommandError::new(
                    "ENGINE_START_FAILED",
                    format!(
                        "the {} engine did not start: {error}",
                        launch.engine.as_str()
                    ),
                )
            };
            let work = WorkDir::new().map_err(failed)?;
            let (stream, theirs) = UnixStream::pair().map_err(failed)?;
            stream
                .set_write_timeout(Some(Duration::from_secs(5)))
                .map_err(failed)?;
            let mut command = Command::new(&launch.program);
            command
                .args(&launch.args)
                .env_clear()
                .env(ENV_EXECUTOR_FD, theirs.as_raw_fd().to_string())
                .env("HOME", &work.0)
                .env("TMPDIR", &work.0)
                .current_dir(&work.0)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .process_group(0);
            for name in ["PATH", "LANG", "LC_ALL"] {
                if let Some(value) = std::env::var_os(name) {
                    command.env(name, value);
                }
            }
            if let Some(dir) = &launch.library_dir {
                command.env("LD_LIBRARY_PATH", dir);
            }
            command.envs(launch.env.iter().map(|(name, value)| (name, value)));
            let (fd, parent) = (theirs.as_raw_fd(), std::process::id() as i32);
            // SAFETY: only async-signal-safe calls (prctl, getppid, close_range, fcntl) on
            // values copied before the fork.
            unsafe { command.pre_exec(move || prepare_child(fd, parent)) };
            let mut child = command.spawn().map_err(failed)?;
            drop(theirs);
            let group = Arc::new(Group(Mutex::new(Some(child.id() as i32))));
            let ledger = Arc::new(Mutex::new(RequestLedger::default()));
            let reason = Arc::new(Mutex::new(None));
            let (sender, incoming) = mpsc::channel();
            let input = match stream.try_clone() {
                Ok(input) => input,
                Err(error) => {
                    group.end(&mut child);
                    return Err(failed(error));
                }
            };
            let reader = std::thread::Builder::new()
                .name("nautaz-executor".into())
                .spawn({
                    let (group, ledger, reason) = (group.clone(), ledger.clone(), reason.clone());
                    move || read_loop(input, observer, sender, &group, &ledger, &reason)
                });
            let reader = match reader {
                Ok(reader) => reader,
                Err(error) => {
                    group.end(&mut child);
                    return Err(failed(error));
                }
            };
            let mut executor = Self {
                stream,
                child,
                group,
                ledger,
                incoming,
                reader: Some(reader),
                reason,
                greeting: Greeting {
                    identity: EngineIdentity {
                        name: launch.engine,
                        version: String::new(),
                        build: String::new(),
                    },
                    operations: Vec::new(),
                },
                _work: work,
                _keep: launch.keep,
            };
            // An error from here on drops `executor`, which ends the process.
            let hello = HostMessage::Hello {
                contract: EXECUTOR_CONTRACT,
                engine: launch.engine.as_str().to_owned(),
                width: size.0,
                height: size.1,
            };
            executor.send(&hello)?;
            let started = Instant::now();
            let mut quiet = 0;
            let message = loop {
                match executor.incoming.recv_timeout(Duration::from_millis(20)) {
                    Ok(Incoming::Hello(message)) => break message,
                    Ok(Incoming::Reply { .. }) => return Err(executor.lost()),
                    Err(RecvTimeoutError::Disconnected) => return Err(executor.lost()),
                    Err(RecvTimeoutError::Timeout) if executor.left(&mut quiet) => {
                        return Err(executor.lost());
                    }
                    Err(RecvTimeoutError::Timeout) => {}
                }
                if stop().is_some() {
                    return Err(CommandError::new(
                        "CANCELLED",
                        "cancelled while the engine started",
                    ));
                }
                if started.elapsed() > START_TIMEOUT {
                    return Err(CommandError::new(
                        ENGINE_WORKER_TIMEOUT,
                        format!(
                            "the {} engine did not answer within {} s of starting",
                            launch.engine.as_str(),
                            START_TIMEOUT.as_secs()
                        ),
                    ));
                }
            };
            executor.greeting = check_greeting(message, launch.engine)?;
            if let Some(identity) = &launch.identity
                && *identity != executor.greeting.identity
            {
                return Err(CommandError::new(
                    nautaz_protocol::ENGINE_IPC_INCOMPATIBLE,
                    format!(
                        "the installed {} engine is not the one its package describes",
                        launch.engine.as_str()
                    ),
                ));
            }
            Ok(executor)
        }

        pub fn greeting(&self) -> &Greeting {
            &self.greeting
        }

        /// The process is gone (or was killed for breaking the contract).
        pub fn is_gone(&self) -> bool {
            self.reason.lock().unwrap().is_some()
                || self
                    .reader
                    .as_ref()
                    .is_none_or(|reader| reader.is_finished())
                || has_exited(self.child.id() as i32)
        }

        /// The leader exited and said nothing more: a child it left behind may still hold the
        /// stream open, so its end does not tell.
        fn left(&self, quiet: &mut u32) -> bool {
            *quiet = if has_exited(self.child.id() as i32) {
                *quiet + 1
            } else {
                0
            };
            *quiet > 2
        }

        fn lost(&mut self) -> CommandError {
            self.end();
            let reason = self.reason.lock().unwrap().clone();
            exited(reason.as_deref().unwrap_or("it exited"))
        }

        fn send(&mut self, message: &HostMessage) -> Result<(), CommandError> {
            match write_frame(&mut self.stream, message, &[]) {
                Ok(()) => Ok(()),
                // Half a message may be on its way: the stream is useless.
                Err(_) => Err(self.lost()),
            }
        }

        /// One request. It ends at `timeout` or when `stop` says so: the executor is told and
        /// has [`GRACE`] to answer, else it is killed. Never sent twice.
        pub fn call(
            &mut self,
            op: ExecutorRequest,
            timeout: Duration,
            stop: &dyn Fn() -> Option<Stop>,
        ) -> Result<Reply, CommandError> {
            let acts = op.acts();
            let details =
                |lost: bool| serde_json::json!({"effectsMayHaveApplied": acts, "spaceLost": lost});
            let id = self.ledger.lock().unwrap().issue();
            self.send(&HostMessage::Request { id, op })
                .map_err(|error| error.with_details(details(true)))?;
            let started = Instant::now();
            let mut stopping: Option<(Instant, Option<Stop>)> = None;
            let mut quiet = 0;
            loop {
                match self.incoming.recv_timeout(Duration::from_millis(20)) {
                    Ok(Incoming::Reply { reply, error }) => {
                        return match (stopping, error) {
                            (Some((_, why)), _) => {
                                Err(stop_error(why, timeout).with_details(details(false)))
                            }
                            (None, None) => Ok(reply),
                            (None, Some(error)) => Err(CommandError::new(
                                "ENGINE_WORKER_ERROR",
                                format!("the engine could not do it: {}", quoted(&error)),
                            )
                            .with_details(details(false))),
                        };
                    }
                    Ok(Incoming::Hello(_)) | Err(RecvTimeoutError::Disconnected) => {
                        return Err(self.lost().with_details(details(true)));
                    }
                    Err(RecvTimeoutError::Timeout) if self.left(&mut quiet) => {
                        return Err(self.lost().with_details(details(true)));
                    }
                    Err(RecvTimeoutError::Timeout) => {}
                }
                match stopping {
                    Some((since, why)) if since.elapsed() > GRACE => {
                        self.set_reason("it stopped answering");
                        self.end();
                        return Err(stop_error(why, timeout).with_details(details(true)));
                    }
                    Some(_) => {}
                    None => {
                        let why = stop();
                        if why.is_some() || started.elapsed() > timeout {
                            stopping = Some((Instant::now(), why));
                            self.send(&HostMessage::Cancel { id })
                                .map_err(|error| error.with_details(details(true)))?;
                        }
                    }
                }
            }
        }

        fn set_reason(&self, reason: &str) {
            self.reason
                .lock()
                .unwrap()
                .get_or_insert_with(|| reason.to_owned());
        }

        /// Asks the executor to close and waits a little before ending it.
        pub fn shutdown(mut self) {
            if self.send(&HostMessage::Shutdown).is_ok() {
                let started = Instant::now();
                while started.elapsed() < GRACE && !has_exited(self.child.id() as i32) {
                    std::thread::sleep(Duration::from_millis(10));
                }
            }
        }

        fn end(&mut self) {
            self.group.end(&mut self.child);
            let _ = self.stream.shutdown(std::net::Shutdown::Both);
            if let Some(reader) = self.reader.take() {
                let _ = reader.join();
            }
        }
    }

    impl Drop for Executor {
        fn drop(&mut self) {
            self.end();
        }
    }

    fn stop_error(why: Option<Stop>, timeout: Duration) -> CommandError {
        match why {
            Some(_) => CommandError::new("CANCELLED", "operation cancelled"),
            None => CommandError::new(
                ENGINE_WORKER_TIMEOUT,
                format!(
                    "the engine did not answer within {} ms",
                    timeout.as_millis()
                ),
            ),
        }
    }

    /// In the child, before `exec`: die with the thread that started it, keep only our end.
    fn prepare_child(fd: i32, parent: i32) -> std::io::Result<()> {
        // SAFETY: async-signal-safe calls on plain integers.
        unsafe {
            #[cfg(target_os = "linux")]
            {
                if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                // The parent may have died before the call above.
                if libc::getppid() != parent {
                    return Err(std::io::ErrorKind::BrokenPipe.into());
                }
            }
            #[cfg(not(target_os = "linux"))]
            let _ = parent;
            // Everything else closes on exec, whatever its owner forgot.
            #[cfg(target_os = "linux")]
            let marked = libc::syscall(libc::SYS_close_range, 3u32, u32::MAX, 4u32) == 0;
            #[cfg(not(target_os = "linux"))]
            let marked = false;
            if !marked {
                for other in 3..4096 {
                    libc::fcntl(other, libc::F_SETFD, libc::FD_CLOEXEC);
                }
            }
            if libc::fcntl(fd, libc::F_SETFD, 0) != 0 {
                return Err(std::io::Error::last_os_error());
            }
        }
        Ok(())
    }

    fn read_loop(
        input: UnixStream,
        mut observer: Box<dyn ExecutorObserver>,
        sender: mpsc::Sender<Incoming>,
        group: &Group,
        ledger: &Mutex<RequestLedger>,
        reason: &Mutex<Option<String>>,
    ) {
        let mut input = BufReader::new(input);
        let mut greeted = false;
        let why = loop {
            let (message, blob) = match read_frame::<ExecutorMessage>(&mut input) {
                Ok(Some(frame)) => frame,
                Ok(None) => break "it exited".to_owned(),
                Err(error) if error.kind() == std::io::ErrorKind::InvalidData => {
                    break format!("it broke the contract ({})", quoted(&error.to_string()));
                }
                Err(_) => break "it exited".to_owned(),
            };
            let delivered = match message {
                hello @ ExecutorMessage::Hello { .. } if !greeted => {
                    greeted = true;
                    sender.send(Incoming::Hello(hello))
                }
                ExecutorMessage::Event { event } if greeted => {
                    observer.event(event.bounded());
                    Ok(())
                }
                ExecutorMessage::Reply { id, result, error } if greeted => {
                    let (fate, discarded) = {
                        let mut ledger = ledger.lock().unwrap();
                        (ledger.accept(id), ledger.discarded)
                    };
                    match fate {
                        ReplyFate::Deliver => sender.send(Incoming::Reply {
                            reply: Reply {
                                result,
                                blob,
                                document: observer.document(),
                            },
                            error,
                        }),
                        ReplyFate::Discard if discarded <= MAX_DISCARDED => Ok(()),
                        ReplyFate::Discard | ReplyFate::Violation => {
                            break "it answered what was not asked".to_owned();
                        }
                    }
                }
                _ => break "it broke the contract (unexpected message)".to_owned(),
            };
            if delivered.is_err() {
                break "Nautaz closed it".to_owned();
            }
        };
        let why = reason.lock().unwrap().get_or_insert(why).clone();
        group.kill();
        observer.gone(&why);
    }
}
