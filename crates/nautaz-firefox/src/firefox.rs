//! The Firefox process and its WebDriver BiDi connection.

use crate::bidi::port_of_line;
use crate::profile::{ENVIRONMENT, INHERITED, user_js};
use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, TcpStream};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, ChildStderr, Command, Stdio};
use std::time::{Duration, Instant};
use tungstenite::protocol::WebSocketConfig;
use tungstenite::{Error, Message, WebSocket};

/// The largest message: the base64 of the largest picture that does not compress.
const MAX_MESSAGE: usize = 48 << 20;
/// The largest line of the standard error that may be the one with the port.
const MAX_LINE: usize = 4096;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

/// Waits until one of `fds` has something (or closed); `out`: also until the first can take
/// more. `false`: the deadline passed.
pub fn wait(fds: &[RawFd], out: bool, deadline: Option<Instant>) -> std::io::Result<bool> {
    let mut polled: Vec<libc::pollfd> = fds
        .iter()
        .map(|fd| libc::pollfd {
            fd: *fd,
            events: libc::POLLIN,
            revents: 0,
        })
        .collect();
    if out && let Some(first) = polled.first_mut() {
        first.events |= libc::POLLOUT;
    }
    loop {
        let left = match deadline {
            Some(deadline) => {
                let left = deadline.saturating_duration_since(Instant::now());
                // Rounded up, so a short rest is not a busy loop.
                i32::try_from(left.as_millis() + 1).unwrap_or(i32::MAX)
            }
            None => -1,
        };
        // SAFETY: `polled` is a live array of its own length.
        let ready = unsafe { libc::poll(polled.as_mut_ptr(), polled.len() as libc::nfds_t, left) };
        if ready >= 0 {
            return Ok(ready > 0);
        }
        let error = std::io::Error::last_os_error();
        if error.kind() != ErrorKind::Interrupted {
            return Err(error);
        }
    }
}

pub fn ready(fd: RawFd) -> bool {
    wait(&[fd], false, Some(Instant::now())).unwrap_or(true)
}

fn nonblocking(fd: RawFd) -> std::io::Result<()> {
    // SAFETY: plain flags of a descriptor we own.
    unsafe {
        let flags = libc::fcntl(fd, libc::F_GETFL);
        if flags < 0 || libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) < 0 {
            return Err(std::io::Error::last_os_error());
        }
    }
    Ok(())
}

pub struct Firefox {
    child: Child,
    stderr: Option<ChildStderr>,
    line: Vec<u8>,
}

impl Firefox {
    /// Starts `<runtime>/firefox/firefox` without a window, with a new profile in `work`.
    pub fn start(runtime: &Path, work: &Path) -> Result<Self, String> {
        let program = runtime.join("firefox").join("firefox");
        if !program.is_file() {
            return Err(format!("no Firefox at {}", program.display()));
        }
        let profile = work.join("profile");
        let written = std::fs::DirBuilder::new()
            .mode(0o700)
            .create(&profile)
            .and_then(|()| {
                std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .mode(0o600)
                    .open(profile.join("user.js"))
            })
            .and_then(|mut file| file.write_all(user_js().as_bytes()));
        written.map_err(|error| format!("profile folder: {error}"))?;
        let mut command = Command::new(&program);
        command
            .args(["--headless", "--no-remote", "--profile"])
            .arg(&profile)
            .args(["--remote-debugging-port", "0"])
            .env_clear()
            .envs(
                INHERITED
                    .iter()
                    .filter_map(|name| Some((*name, std::env::var_os(name)?))),
            )
            .envs(ENVIRONMENT)
            .env("HOME", work)
            .env("TMPDIR", work)
            .current_dir(work)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        let parent = std::process::id() as i32;
        // SAFETY: only async-signal-safe calls between fork and exec.
        unsafe {
            command.pre_exec(move || {
                if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                // We died before the call above.
                if libc::getppid() != parent {
                    return Err(std::io::Error::from_raw_os_error(libc::ESRCH));
                }
                Ok(())
            });
        }
        let mut child = command
            .spawn()
            .map_err(|error| format!("{}: {error}", program.display()))?;
        let stderr = child.stderr.take();
        if let Some(stderr) = &stderr {
            nonblocking(stderr.as_raw_fd()).map_err(|error| format!("standard error: {error}"))?;
        }
        Ok(Self {
            child,
            stderr,
            line: Vec::new(),
        })
    }

    /// Its standard error, until it closes it.
    pub fn stderr(&self) -> Option<RawFd> {
        self.stderr.as_ref().map(AsRawFd::as_raw_fd)
    }

    /// Reads what Firefox wrote, so it never waits for us; the port when its line came.
    pub fn read(&mut self) -> Option<u16> {
        let mut port = None;
        let mut bytes = [0; 4096];
        while let Some(stderr) = &mut self.stderr {
            match stderr.read(&mut bytes) {
                Ok(0) => self.stderr = None,
                Ok(count) => {
                    for byte in &bytes[..count] {
                        if *byte == b'\n' {
                            port = port.or(port_of_line(&String::from_utf8_lossy(&self.line)));
                            self.line.clear();
                        } else if self.line.len() < MAX_LINE {
                            self.line.push(*byte);
                        }
                    }
                }
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(error) if error.kind() == ErrorKind::WouldBlock => break,
                Err(_) => self.stderr = None,
            }
        }
        port
    }

    /// How it ended, if it did.
    pub fn ended(&mut self) -> Option<String> {
        let status = self.child.try_wait().ok()??;
        Some(format!("Firefox ended ({status})"))
    }

    /// Until `deadline` to leave by itself; then it is killed. Its own processes follow it, and
    /// Nautaz ends the whole group.
    pub fn end(&mut self, deadline: Instant) {
        while self.ended().is_none() {
            if Instant::now() >= deadline {
                let _ = self.child.kill();
                let _ = self.child.wait();
                return;
            }
            self.read();
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Drop for Firefox {
    fn drop(&mut self) {
        self.end(Instant::now());
    }
}

pub struct Link {
    socket: WebSocket<TcpStream>,
    /// Bytes the connection could not take yet.
    unsent: bool,
}

impl Link {
    pub fn open(port: u16) -> Result<Self, String> {
        let stream =
            TcpStream::connect_timeout(&(Ipv4Addr::LOCALHOST, port).into(), CONNECT_TIMEOUT)
                .map_err(|error| format!("BiDi connection: {error}"))?;
        let set = stream
            .set_nodelay(true)
            .and_then(|()| stream.set_read_timeout(Some(CONNECT_TIMEOUT)));
        set.map_err(|error| format!("BiDi connection: {error}"))?;
        let config = WebSocketConfig::default()
            .max_message_size(Some(MAX_MESSAGE))
            .max_frame_size(Some(MAX_MESSAGE));
        let address = format!("ws://127.0.0.1:{port}/session");
        let (socket, _) = tungstenite::client::client_with_config(address, stream, Some(config))
            .map_err(|error| format!("BiDi handshake: {error}"))?;
        nonblocking(socket.get_ref().as_raw_fd())
            .map_err(|error| format!("BiDi connection: {error}"))?;
        Ok(Self {
            socket,
            unsent: false,
        })
    }

    pub fn fd(&self) -> RawFd {
        self.socket.get_ref().as_raw_fd()
    }

    pub fn unsent(&self) -> bool {
        self.unsent
    }

    pub fn send(&mut self, text: String) -> Result<(), String> {
        let written = self.socket.write(Message::text(text));
        self.settle(written)?;
        self.flush()
    }

    pub fn flush(&mut self) -> Result<(), String> {
        self.unsent = false;
        let flushed = self.socket.flush();
        self.settle(flushed)
    }

    fn settle(&mut self, result: Result<(), Error>) -> Result<(), String> {
        match result {
            Err(Error::Io(error)) if error.kind() == ErrorKind::WouldBlock => {
                self.unsent = true;
                Ok(())
            }
            other => other.map_err(|error| format!("BiDi connection: {error}")),
        }
    }

    /// The next message that is already here.
    pub fn next(&mut self) -> Result<Option<String>, String> {
        loop {
            match self.socket.read() {
                Ok(Message::Text(text)) => return Ok(Some(text.as_str().to_owned())),
                Ok(Message::Close(_)) => return Err("Firefox closed the BiDi connection".into()),
                Ok(_) => {}
                Err(Error::Io(error)) if error.kind() == ErrorKind::WouldBlock => return Ok(None),
                Err(error) => return Err(format!("BiDi connection: {error}")),
            }
        }
    }
}
