//! Daemon transport: one shared abstraction over Unix domain sockets
//! (`cfg(unix)`) and Windows named pipes (`cfg(windows)`).
//!
//! The protocol is the same everywhere: one newline-terminated JSON request
//! and one newline-terminated JSON response per connection.

pub mod endpoint;
#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

pub use endpoint::{EndpointError, TransportPlatform, current_user_hint, resolve_endpoint};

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

/// Send one request line and read one response line (client side).
pub fn exchange(
    endpoint: &Path,
    request: &str,
    timeout: Duration,
) -> Result<String, TransportError> {
    #[cfg(any(unix, windows))]
    {
        use std::io::{BufRead, BufReader};
        let mut stream =
            connect(endpoint, timeout).map_err(|error| connect_error(endpoint, &error))?;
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
        let _ = (endpoint, request, timeout);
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
    }
}
