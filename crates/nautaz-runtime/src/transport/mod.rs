//! Daemon transport: one shared abstraction over Unix domain sockets
//! (`cfg(unix)`) and Windows named pipes (`cfg(windows)`).
//!
//! The protocol is the same everywhere: one newline-terminated JSON request
//! and one newline-terminated JSON response per connection.

pub mod endpoint;
pub mod retry;
#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

pub use endpoint::{EndpointError, TransportPlatform, current_user_hint, resolve_endpoint};

/// Inputs of the default endpoint as one process sees them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EndpointEnv {
    pub xdg_runtime: Option<std::path::PathBuf>,
    pub user: Option<String>,
    pub temp_dir: std::path::PathBuf,
}

impl EndpointEnv {
    /// This process: its environment plus the account facts (`getuid`, `/run/user/<uid>`).
    pub fn current() -> Self {
        Self::from_env(
            std::env::var_os("XDG_RUNTIME_DIR").map(std::path::PathBuf::from),
            current_user_hint(),
            std::env::temp_dir(),
        )
    }

    /// What `nautaz mcp` sees when a host starts it with a scrubbed environment
    /// (no `XDG_RUNTIME_DIR`, `USER` nor `TMPDIR`), as Codex does.
    pub fn scrubbed() -> Self {
        let temp = if cfg!(windows) {
            std::env::temp_dir()
        } else {
            std::path::PathBuf::from("/tmp")
        };
        Self::from_env(None, None, temp)
    }

    fn from_env(
        xdg_runtime: Option<std::path::PathBuf>,
        env_user: Option<String>,
        temp_dir: std::path::PathBuf,
    ) -> Self {
        let platform = TransportPlatform::current();
        let uid = system::uid();
        let account = uid.and_then(system::account_name);
        Self {
            xdg_runtime: endpoint::runtime_dir_for(
                platform,
                xdg_runtime.as_deref(),
                uid,
                &system::probe_dir,
            ),
            user: endpoint::endpoint_user(platform, account.as_deref(), env_user.as_deref(), uid),
            temp_dir,
        }
    }

    /// The default endpoint for these inputs.
    pub fn resolve(&self) -> Result<std::path::PathBuf, EndpointError> {
        resolve_endpoint(
            TransportPlatform::current(),
            None,
            self.xdg_runtime.as_deref(),
            &self.temp_dir,
            self.user.as_deref(),
        )
    }
}

/// Account facts behind [`EndpointEnv`]; the decisions live in `endpoint.rs`.
mod system {
    use super::endpoint::DirFacts;
    use std::path::Path;

    #[cfg(unix)]
    pub fn uid() -> Option<u32> {
        // SAFETY: getuid has no preconditions and cannot fail.
        Some(unsafe { libc::getuid() })
    }

    #[cfg(not(unix))]
    pub fn uid() -> Option<u32> {
        None
    }

    #[cfg(unix)]
    pub fn account_name(uid: u32) -> Option<String> {
        let mut buffer = vec![0 as libc::c_char; 4096];
        // SAFETY: zeroed passwd is a valid out-parameter for getpwuid_r.
        let mut entry: libc::passwd = unsafe { std::mem::zeroed() };
        let mut result: *mut libc::passwd = std::ptr::null_mut();
        // SAFETY: every pointer is valid for the call and the buffer outlives `entry`.
        let status = unsafe {
            libc::getpwuid_r(
                uid,
                &mut entry,
                buffer.as_mut_ptr(),
                buffer.len(),
                &mut result,
            )
        };
        if status != 0 || result.is_null() || entry.pw_name.is_null() {
            return None;
        }
        // SAFETY: pw_name points into `buffer`, NUL-terminated by getpwuid_r.
        let name = unsafe { std::ffi::CStr::from_ptr(entry.pw_name) };
        name.to_str().ok().map(str::to_owned)
    }

    #[cfg(not(unix))]
    pub fn account_name(_uid: u32) -> Option<String> {
        None
    }

    #[cfg(unix)]
    pub fn probe_dir(path: &Path) -> Option<DirFacts> {
        use std::os::unix::fs::MetadataExt;
        let meta = std::fs::symlink_metadata(path).ok()?;
        Some(DirFacts {
            is_dir: meta.file_type().is_dir(),
            mode: meta.mode(),
            owner: meta.uid(),
        })
    }

    #[cfg(not(unix))]
    pub fn probe_dir(_path: &Path) -> Option<DirFacts> {
        None
    }
}

use std::io::{self, Read, Write};
use std::path::Path;
use std::time::Duration;

/// One accepted or dialed byte-stream connection.
pub trait Connection: Read + Write + Send + 'static {
    /// `None` means block without a deadline.
    fn set_timeouts(&mut self, read: Option<Duration>, write: Option<Duration>) -> io::Result<()>;
}

/// A bound daemon endpoint that is polled from the listener thread.
pub trait Listener: Send + 'static {
    type Conn: Connection;
    /// Non-blocking accept: `Ok(None)` when no client is waiting.
    fn poll_accept(&mut self) -> io::Result<Option<Self::Conn>>;
    /// Human-readable endpoint for logs.
    fn endpoint(&self) -> String;
}

#[cfg(unix)]
pub use unix::{SocketFile, UnixSocketListener as PlatformListener, connect};
#[cfg(windows)]
pub use windows::{PipeListener as PlatformListener, SocketFile, connect};

/// Bind the platform endpoint. Errors are `CODE: message` strings
/// (`SOCKET_BUSY`, `SOCKET_STALE` on Unix, `SOCKET_BIND`, `SOCKET_ERROR`).
#[cfg(any(unix, windows))]
pub fn bind_socket(path: &Path) -> Result<(PlatformListener, SocketFile), String> {
    #[cfg(unix)]
    {
        unix::bind(path)
    }
    #[cfg(windows)]
    {
        windows::bind(path)
    }
}

/// [`bind_socket`] that recovers a stale Unix socket file (spec 009, desktop window).
/// Returns whether a stale endpoint was removed. Named pipes leave no residue.
#[cfg(any(unix, windows))]
pub fn bind_socket_recovering_stale(
    path: &Path,
) -> Result<(PlatformListener, SocketFile, bool), String> {
    #[cfg(unix)]
    {
        unix::bind_recovering_stale(path)
    }
    #[cfg(windows)]
    {
        windows::bind(path).map(|(listener, file)| (listener, file, false))
    }
}

/// Client transport failure with a stable protocol code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransportError {
    pub code: &'static str,
    pub message: String,
}

impl std::fmt::Display for TransportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

/// Map a dial failure to `SOCKET_CONNECT` with an actionable hint.
pub fn connect_error(endpoint: &Path, error: &io::Error) -> TransportError {
    TransportError {
        code: "SOCKET_CONNECT",
        message: format!(
            "{}: {error} ({})",
            endpoint.display(),
            endpoint::connect_hint(error.kind())
        ),
    }
}

/// Map an I/O failure on an established connection.
pub fn io_error(error: &io::Error) -> TransportError {
    let message = match error.kind() {
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => {
            format!("timed out waiting for the daemon: {error}")
        }
        _ => error.to_string(),
    };
    TransportError {
        code: "SOCKET_IO",
        message,
    }
}

/// Send one request line and read one response line (client side), without retrying
/// the connect.
pub fn exchange(
    endpoint: &Path,
    request: &str,
    timeout: Duration,
) -> Result<String, TransportError> {
    exchange_with_retry(endpoint, request, timeout, Duration::ZERO)
}

/// Dial, retrying only daemon-startup errors (missing or refusing endpoint) for up to
/// `connect_budget` ([`retry::decide`]). The last dial error is reported as
/// `SOCKET_CONNECT`, with the time waited when a retry happened.
#[cfg(any(unix, windows))]
fn dial(
    endpoint: &Path,
    timeout: Duration,
    connect_budget: Duration,
) -> Result<impl Connection, TransportError> {
    let started = std::time::Instant::now();
    let mut attempt = 0u32;
    loop {
        let error = match connect(endpoint, timeout) {
            Ok(stream) => return Ok(stream),
            Err(error) => error,
        };
        match retry::decide(error.kind(), attempt, started.elapsed(), connect_budget) {
            retry::ConnectDecision::Retry(delay) => {
                std::thread::sleep(delay);
                attempt = attempt.saturating_add(1);
            }
            retry::ConnectDecision::GiveUp => {
                let mut failure = connect_error(endpoint, &error);
                if attempt > 0 {
                    failure.message.push_str(&format!(
                        "; waited {:.1}s (--connect-timeout / {})",
                        started.elapsed().as_secs_f64(),
                        retry::ENV_CONNECT_TIMEOUT
                    ));
                }
                return Err(failure);
            }
        }
    }
}

/// [`exchange`] with a bounded connect retry while the daemon starts.
pub fn exchange_with_retry(
    endpoint: &Path,
    request: &str,
    timeout: Duration,
    connect_budget: Duration,
) -> Result<String, TransportError> {
    #[cfg(any(unix, windows))]
    {
        use std::io::{BufRead, BufReader};
        let mut stream = dial(endpoint, timeout, connect_budget)?;
        stream
            .set_timeouts(Some(timeout), Some(timeout))
            .map_err(|error| io_error(&error))?;
        let mut line = request.to_string();
        if !line.ends_with('\n') {
            line.push('\n');
        }
        stream
            .write_all(line.as_bytes())
            .and_then(|_| stream.flush())
            .map_err(|error| io_error(&error))?;
        let mut response = String::new();
        BufReader::new(stream)
            .read_line(&mut response)
            .map_err(|error| io_error(&error))?;
        Ok(response)
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (endpoint, request, timeout, connect_budget);
        Err(TransportError {
            code: "UNSUPPORTED_ACTION",
            message: "daemon transport is not available on this target".into(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn client_errors_map_to_stable_codes() {
        let endpoint = Path::new("/run/user/1000/nautaz/nautaz.sock");
        let missing = connect_error(endpoint, &io::Error::from(io::ErrorKind::NotFound));
        assert_eq!(missing.code, "SOCKET_CONNECT");
        assert!(missing.message.contains("nautaz.sock"));
        assert!(missing.message.contains("nautaz serve"));
        let denied = connect_error(endpoint, &io::Error::from(io::ErrorKind::PermissionDenied));
        assert!(denied.message.contains("another user"));
        let timeout = io_error(&io::Error::from(io::ErrorKind::TimedOut));
        assert_eq!(timeout.code, "SOCKET_IO");
        assert!(timeout.message.contains("timed out"));
        assert_eq!(io_error(&io::Error::other("boom")).code, "SOCKET_IO");
    }

    #[cfg(unix)]
    #[test]
    fn exchange_reports_missing_daemon_as_socket_connect() {
        // Short suffix keeps the path under the macOS sun_path limit.
        let id = &uuid::Uuid::new_v4().simple().to_string()[..12];
        let path = std::env::temp_dir().join(format!("nautaz-missing-{id}.sock"));
        let error = exchange(&path, "{}", Duration::from_secs(1)).unwrap_err();
        assert_eq!(error.code, "SOCKET_CONNECT");
        assert!(!error.message.contains("waited"));
    }

    #[cfg(unix)]
    #[test]
    fn exchange_gives_up_after_the_connect_budget_with_a_clear_error() {
        let id = &uuid::Uuid::new_v4().simple().to_string()[..12];
        let path = std::env::temp_dir().join(format!("nautaz-late-{id}.sock"));
        let started = std::time::Instant::now();
        let error = exchange_with_retry(
            &path,
            "{}",
            Duration::from_secs(1),
            Duration::from_millis(300),
        )
        .unwrap_err();
        let elapsed = started.elapsed();
        assert_eq!(error.code, "SOCKET_CONNECT");
        assert!(error.message.contains("nautaz serve"), "{}", error.message);
        assert!(error.message.contains("waited"), "{}", error.message);
        assert!(elapsed >= Duration::from_millis(300), "{elapsed:?}");
        assert!(elapsed < Duration::from_secs(2), "{elapsed:?}");
    }

    #[cfg(unix)]
    #[test]
    fn exchange_waits_for_a_daemon_that_binds_late() {
        use std::io::{BufRead, BufReader};
        let id = &uuid::Uuid::new_v4().simple().to_string()[..12];
        let path = std::env::temp_dir().join(format!("nautaz-late-{id}.sock"));
        let server_path = path.clone();
        let server = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            let listener = std::os::unix::net::UnixListener::bind(&server_path).unwrap();
            let (stream, _) = listener.accept().unwrap();
            let mut line = String::new();
            BufReader::new(&stream).read_line(&mut line).unwrap();
            (&stream).write_all(b"{\"ok\":true}\n").unwrap();
            std::fs::remove_file(&server_path).unwrap();
            line
        });
        let reply = exchange_with_retry(
            &path,
            "{\"id\":\"1\"}",
            Duration::from_secs(2),
            Duration::from_secs(5),
        )
        .unwrap();
        assert_eq!(reply.trim(), "{\"ok\":true}");
        assert_eq!(server.join().unwrap().trim(), "{\"id\":\"1\"}");
    }
}
