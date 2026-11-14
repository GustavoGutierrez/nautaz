//! Unix domain socket transport (Linux and macOS).

use super::endpoint::{TransportPlatform, check_socket_dir, check_socket_path_len};
use super::{Connection, Listener};
use std::io;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Removes the socket file when the daemon stops.
pub struct SocketFile(PathBuf);

impl Drop for SocketFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

pub struct UnixSocketListener(UnixListener);

impl Connection for UnixStream {
    fn set_timeouts(&mut self, read: Option<Duration>, write: Option<Duration>) -> io::Result<()> {
        self.set_read_timeout(read)?;
        self.set_write_timeout(write)
    }
}

impl Listener for UnixSocketListener {
    type Conn = UnixStream;

    fn poll_accept(&mut self) -> io::Result<Option<UnixStream>> {
        match self.0.accept() {
            Ok((stream, _)) => {
                // macOS/BSD accept() inherits O_NONBLOCK from the listener (Linux
                // does not); connections must block with explicit timeouts.
                stream.set_nonblocking(false)?;
                Ok(Some(stream))
            }
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                ) =>
            {
                Ok(None)
            }
            Err(error) => Err(error),
        }
    }

    fn endpoint(&self) -> String {
        self.0
            .local_addr()
            .ok()
            .and_then(|address| address.as_pathname().map(|path| path.display().to_string()))
            .unwrap_or_else(|| "unix socket".into())
    }
}

fn effective_uid() -> u32 {
    // SAFETY: geteuid has no preconditions and cannot fail.
    unsafe { libc::geteuid() }
}

pub fn bind(path: &Path) -> Result<(UnixSocketListener, SocketFile), String> {
    check_socket_path_len(path, TransportPlatform::current()).map_err(|error| error.to_string())?;
    if let Some(parent) = path.parent() {
        let existed = parent.exists();
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("SOCKET_ERROR: {}: {error}", parent.display()))?;
        if !existed {
            std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700))
                .map_err(|error| format!("SOCKET_ERROR: {}: {error}", parent.display()))?;
        }
        let metadata = std::fs::metadata(parent)
            .map_err(|error| format!("SOCKET_ERROR: {}: {error}", parent.display()))?;
        check_socket_dir(metadata.mode(), metadata.uid(), effective_uid()).map_err(|reason| {
            format!(
                "SOCKET_INSECURE_DIR: {}: {reason}; use a private directory for --socket",
                parent.display()
            )
        })?;
    }
    if path.exists() {
        match UnixStream::connect(path) {
            Ok(_) => {
                return Err(format!(
                    "SOCKET_BUSY: {} already accepts connections",
                    path.display()
                ));
            }
            Err(error) if error.kind() == io::ErrorKind::ConnectionRefused => {
                return Err(format!(
                    "SOCKET_STALE: {} exists but no daemon is listening; remove it explicitly",
                    path.display()
                ));
            }
            Err(error) => {
                return Err(format!("SOCKET_ERROR: {}: {error}", path.display()));
            }
        }
    }
    let listener = UnixListener::bind(path)
        .map_err(|error| format!("SOCKET_BIND: {}: {error}", path.display()))?;
    let guard = SocketFile(path.to_path_buf());
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
        .map_err(|error| format!("SOCKET_ERROR: {}: {error}", path.display()))?;
    listener
        .set_nonblocking(true)
        .map_err(|error| format!("SOCKET_ERROR: {error}"))?;
    Ok((UnixSocketListener(listener), guard))
}

/// Dial the daemon socket. `UnixStream::connect` does not block on a live
/// listener, so the timeout only applies to the subsequent I/O.
pub fn connect(path: &Path, _timeout: Duration) -> io::Result<UnixStream> {
    UnixStream::connect(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn short_id() -> String {
        uuid::Uuid::new_v4().simple().to_string()[..12].to_string()
    }

    #[test]
    fn bind_rejects_world_writable_parent_and_cleans_up() {
        // Short unique suffix: macOS $TMPDIR (/var/folders/../T/) is ~50 bytes and
        // sun_path allows 103, so a full UUID overflows (SOCKET_PATH_TOO_LONG).
        let dir = std::env::temp_dir().join(format!("nautaz-insecure-{}", short_id()));
        std::fs::create_dir(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o777)).unwrap();
        let error = bind(&dir.join("nautaz.sock")).err().unwrap();
        assert!(error.starts_with("SOCKET_INSECURE_DIR"), "{error}");
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        let socket = dir.join("nautaz.sock");
        let (_listener, guard) = bind(&socket).unwrap();
        let mode = std::fs::metadata(&socket).unwrap().mode();
        assert_eq!(mode & 0o777, 0o600);
        drop(guard);
        assert!(!socket.exists());
        std::fs::remove_dir(&dir).unwrap();
    }

    #[test]
    fn new_socket_dir_is_private_and_accepted_streams_block() {
        let dir = std::env::temp_dir().join(format!("nautaz-private-{}", short_id()));
        let socket = dir.join("nautaz.sock");
        let (mut listener, guard) = bind(&socket).unwrap();
        assert_eq!(std::fs::metadata(&dir).unwrap().mode() & 0o777, 0o700);
        assert!(listener.poll_accept().unwrap().is_none());
        let _client = UnixStream::connect(&socket).unwrap();
        let mut accepted = None;
        for _ in 0..100 {
            if let Some(stream) = listener.poll_accept().unwrap() {
                accepted = Some(stream);
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let mut stream = accepted.expect("connection accepted");
        stream
            .set_timeouts(Some(Duration::from_millis(50)), None)
            .unwrap();
        let mut buf = [0u8; 1];
        let started = std::time::Instant::now();
        let error = io::Read::read(&mut stream, &mut buf).unwrap_err();
        assert!(started.elapsed() >= Duration::from_millis(30));
        // A blocking socket with a read timeout reports WouldBlock/TimedOut only
        // after the timeout; a non-blocking one would fail immediately.
        assert!(matches!(
            error.kind(),
            io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
        ));
        drop(guard);
        std::fs::remove_dir(&dir).unwrap();
    }
}
