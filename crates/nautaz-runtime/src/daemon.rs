//! Transport-agnostic daemon loop plus Unix socket and stdin transports.

use crate::BrowserEngine;
use crate::cancel::{CancelRegistry, cancel_result};
use nautaz_protocol::{Command, CommandError, MAX_REQUEST_BYTES, Request, Response, respond};
use serde_json::Value;
use std::io::BufRead;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use std::time::{Duration, Instant};

fn command_method(command: &Command) -> String {
    serde_json::to_value(command)
        .ok()
        .and_then(|value| {
            value
                .get("method")
                .and_then(|method| method.as_str())
                .map(str::to_string)
        })
        .unwrap_or_else(|| "unknown".to_string())
}

fn command_space(command: &Command) -> Option<String> {
    serde_json::to_value(command).ok().and_then(|value| {
        value
            .get("params")
            .and_then(|params| params.get("space"))
            .and_then(|space| space.as_str())
            .map(str::to_string)
    })
}

fn log_request(id: &str, method: &str, space: Option<&str>, reply: &Response) {
    if !tracing::enabled!(tracing::Level::INFO) {
        return;
    }
    let error_code = reply
        .error
        .as_ref()
        .and_then(|error| error.get("code"))
        .and_then(|code| code.as_str())
        .unwrap_or("-");
    tracing::info!(
        request_id = %id,
        method = %method,
        space = %space.unwrap_or("-"),
        duration_ms = reply.duration_ms,
        ok = reply.ok,
        error_code = %error_code,
        "request"
    );
}

/// Reads one newline-terminated request without exceeding `MAX_REQUEST_BYTES`.
pub fn read_request(reader: &mut impl BufRead) -> std::io::Result<Option<Vec<u8>>> {
    let mut line = Vec::new();
    loop {
        let available = reader.fill_buf()?;
        if available.is_empty() {
            return if line.is_empty() {
                Ok(None)
            } else {
                Ok(Some(line))
            };
        }
        let n = available
            .iter()
            .position(|b| *b == b'\n')
            .map(|n| n + 1)
            .unwrap_or(available.len());
        if line.len() + n > MAX_REQUEST_BYTES {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "Request exceeds 256 KiB",
            ));
        }
        let end = available[n - 1] == b'\n';
        line.extend_from_slice(&available[..n]);
        reader.consume(n);
        if end {
            return Ok(Some(line));
        }
    }
}

#[cfg(unix)]
pub struct SocketFile(std::path::PathBuf);

#[cfg(unix)]
impl Drop for SocketFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[cfg(unix)]
pub fn bind_socket(
    path: &std::path::Path,
) -> Result<(std::os::unix::net::UnixListener, SocketFile), String> {
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::{UnixListener, UnixStream};

    if let Some(parent) = path.parent() {
        let existed = parent.exists();
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("SOCKET_ERROR: {}: {error}", parent.display()))?;
        if !existed {
            std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700))
                .map_err(|error| format!("SOCKET_ERROR: {}: {error}", parent.display()))?;
        }
    }
    if path.exists() {
        match UnixStream::connect(path) {
            Ok(_) => {
                return Err(format!(
                    "SOCKET_BUSY: {} already accepts connections",
                    path.display()
                ));
            }
            Err(error) if error.kind() == std::io::ErrorKind::ConnectionRefused => {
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
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
        .map_err(|error| format!("SOCKET_ERROR: {}: {error}", path.display()))?;
    listener
        .set_nonblocking(true)
        .map_err(|error| format!("SOCKET_ERROR: {error}"))?;
    Ok((listener, SocketFile(path.to_path_buf())))
}

#[cfg(unix)]
fn write_socket_response(stream: &mut std::os::unix::net::UnixStream, response: &Response) {
    use std::io::Write;
    if let Ok(mut bytes) = serde_json::to_vec(response) {
        bytes.push(b'\n');
        let _ = stream.write_all(&bytes);
        let _ = stream.flush();
    }
}

#[cfg(unix)]
fn handle_socket_connection(
    stream: std::os::unix::net::UnixStream,
    request_tx: mpsc::Sender<(Request, mpsc::SyncSender<Response>)>,
    cancel: Arc<CancelRegistry>,
) {
    use std::io::BufReader;

    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(20)));
    let mut writer = match stream.try_clone() {
        Ok(writer) => writer,
        Err(error) => {
            tracing::warn!(error = %error, "socket clone failed");
            return;
        }
    };
    let mut reader = BufReader::new(stream);
    let start = Instant::now();
    let request = match read_request(&mut reader) {
        Ok(Some(line)) => match serde_json::from_slice::<Request>(&line) {
            Ok(request) => request,
            Err(error) => {
                let reply = respond("invalid".into(), start, Err(error.to_string()));
                write_socket_response(&mut writer, &reply);
                return;
            }
        },
        Ok(None) => return,
        Err(error) => {
            let reply = respond("invalid".into(), start, Err(error.to_string()));
            write_socket_response(&mut writer, &reply);
            return;
        }
    };

    // Cancellation is a control-plane operation. It never enters the engine
    // request queue, so it can run while a wait/act/plan owns the engine thread.
    if matches!(&request.command, Command::Cancel { .. }) {
        let method = command_method(&request.command);
        let space = command_space(&request.command);
        let id = request.id.clone();
        let reply = match request.command.validate() {
            Ok(()) => {
                let Command::Cancel { space, reason } = request.command else {
                    unreachable!()
                };
                respond(
                    request.id,
                    start,
                    Ok::<Value, CommandError>(cancel_result(&cancel, space, reason)),
                )
            }
            Err(error) => respond(request.id, start, Err(error)),
        };
        log_request(&id, &method, space.as_deref(), &reply);
        write_socket_response(&mut writer, &reply);
        return;
    }

    let (reply_tx, reply_rx) = mpsc::sync_channel(1);
    if request_tx.send((request, reply_tx)).is_err() {
        let reply = respond(
            "invalid".into(),
            start,
            Err("SOCKET_ERROR: daemon control queue is unavailable"),
        );
        write_socket_response(&mut writer, &reply);
        return;
    }
    match reply_rx.recv_timeout(Duration::from_secs(180)) {
        Ok(reply) => write_socket_response(&mut writer, &reply),
        Err(_) => {
            let reply = respond(
                "timeout".into(),
                start,
                Err("SOCKET_ERROR: daemon did not produce a response"),
            );
            write_socket_response(&mut writer, &reply);
        }
    }
}

#[cfg(unix)]
pub fn serve<E: BrowserEngine>(
    mut engine: E,
    listener: std::os::unix::net::UnixListener,
    cancel: Arc<CancelRegistry>,
    on_shutdown: impl FnOnce(),
) {
    let stop = Arc::new(AtomicBool::new(false));
    let (request_tx, request_rx) = mpsc::channel::<(Request, mpsc::SyncSender<Response>)>();
    let listener_stop = stop.clone();
    let listener_cancel = cancel.clone();
    if let Ok(address) = listener.local_addr()
        && let Some(path) = address.as_pathname()
    {
        tracing::info!(socket = %path.display(), "daemon listening");
    }
    let listener_thread = std::thread::spawn(move || {
        while !listener_stop.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((stream, _)) => {
                    let tx = request_tx.clone();
                    let cancel = listener_cancel.clone();
                    std::thread::spawn(move || handle_socket_connection(stream, tx, cancel));
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                Err(error) => tracing::warn!(error = %error, "socket accept error"),
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    });

    let mut closing = false;
    let mut deadline = None;
    loop {
        engine.tick();
        if closing {
            if engine.closing_done() {
                break;
            }
            if deadline
                .map(|value| Instant::now() > value)
                .unwrap_or(false)
            {
                tracing::error!(
                    "engine close timeout; terminate process rather than shutdown with live browser references"
                );
                std::process::exit(1)
            }
            std::thread::sleep(Duration::from_millis(10));
            continue;
        }
        match request_rx.recv_timeout(Duration::from_millis(10)) {
            Ok((request, reply_tx)) => {
                let start = Instant::now();
                let method = command_method(&request.command);
                let space = command_space(&request.command);
                let id = request.id.clone();
                let shutdown = matches!(request.command, Command::Shutdown);
                let reply = respond(request.id, start, engine.execute(request.command));
                log_request(&id, &method, space.as_deref(), &reply);
                let _ = reply_tx.send(reply);
                if shutdown {
                    closing = true;
                    deadline = Some(Instant::now() + Duration::from_secs(5));
                    stop.store(true, Ordering::Relaxed);
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                closing = true;
                engine.close_all();
                stop.store(true, Ordering::Relaxed);
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    }
    stop.store(true, Ordering::Relaxed);
    let _ = listener_thread.join();
    drop(engine);
    on_shutdown();
}

pub fn service<E: BrowserEngine>(
    mut engine: E,
    rx: mpsc::Receiver<Vec<u8>>,
    mut output: impl FnMut(&Response),
    on_shutdown: impl FnOnce(),
) {
    let mut closing = false;
    let mut deadline = None;
    loop {
        engine.tick();
        if closing {
            if engine.closing_done() {
                break;
            }
            if deadline.map(|d| Instant::now() > d).unwrap_or(false) {
                tracing::error!(
                    "engine close timeout; terminate process rather than shutdown with live browser references"
                );
                std::process::exit(1)
            }
            std::thread::sleep(Duration::from_millis(10));
            continue;
        }
        match rx.recv_timeout(Duration::from_millis(10)) {
            Ok(line) => {
                let start = Instant::now();
                let (response, method, space, id) = match serde_json::from_slice::<Request>(&line) {
                    Ok(request) => {
                        let method = command_method(&request.command);
                        let space = command_space(&request.command);
                        let id = request.id.clone();
                        closing = matches!(request.command, Command::Shutdown);
                        (
                            respond(request.id, start, engine.execute(request.command)),
                            method,
                            space,
                            id,
                        )
                    }
                    Err(error) => (
                        respond("invalid".into(), start, Err(error.to_string())),
                        "invalid".to_string(),
                        None,
                        "invalid".to_string(),
                    ),
                };
                log_request(&id, &method, space.as_deref(), &response);
                output(&response);
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                closing = true;
                engine.close_all();
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
        if closing {
            deadline = Some(Instant::now() + Duration::from_secs(5));
        }
    }
    drop(engine);
    on_shutdown();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::FakeEngine;
    use serde_json::json;
    use std::io::{BufReader, Write};
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex};

    #[test]
    fn command_method_and_space_use_the_wire_shape() {
        assert_eq!(command_method(&Command::Capabilities), "capabilities");
        assert_eq!(command_method(&Command::Shutdown), "shutdown");
        assert_eq!(command_method(&Command::List), "space.list");
        assert_eq!(command_space(&Command::List), None);

        let navigate = Command::Navigate {
            space: "s".to_string(),
            url: "https://example.com".to_string(),
            lease: None,
        };
        assert_eq!(command_space(&navigate).as_deref(), Some("s"));
    }

    #[test]
    fn read_request_reads_one_line_and_rejects_oversized_requests() {
        let mut input = &b"{\"id\":\"1\"}\n{\"id\":\"2\"}\n"[..];
        assert_eq!(
            read_request(&mut input).unwrap().unwrap(),
            b"{\"id\":\"1\"}\n"
        );
        assert_eq!(
            read_request(&mut input).unwrap().unwrap(),
            b"{\"id\":\"2\"}\n"
        );
        assert_eq!(read_request(&mut input).unwrap(), None);

        let oversized = vec![b'x'; MAX_REQUEST_BYTES + 1];
        let mut input = &oversized[..];
        assert!(read_request(&mut input).is_err());
    }

    #[test]
    fn service_responds_and_shuts_down() {
        let (tx, rx) = mpsc::channel();
        let responses = Arc::new(Mutex::new(Vec::<(String, bool)>::new()));
        let sink = responses.clone();
        let engine = FakeEngine::new(|command| match command {
            Command::Capabilities => Ok(json!({"product": "fake"})),
            Command::Shutdown => Ok(json!({"closing": true})),
            _ => Err(CommandError::new("UNEXPECTED", "unexpected command")),
        });
        tx.send(br#"{"id":"1","method":"capabilities"}"#.to_vec())
            .unwrap();
        tx.send(br#"{"id":"2","method":"shutdown"}"#.to_vec())
            .unwrap();
        service(
            engine,
            rx,
            |response| {
                sink.lock()
                    .unwrap()
                    .push((response.id.clone(), response.ok))
            },
            || {},
        );
        let responses = responses.lock().unwrap();
        assert_eq!(responses.len(), 2);
        assert_eq!(responses[0], ("1".to_string(), true));
        assert_eq!(responses[1], ("2".to_string(), true));
    }

    #[cfg(unix)]
    fn temp_socket(label: &str) -> PathBuf {
        std::env::temp_dir().join(format!("nautaz-{label}-{}.sock", uuid::Uuid::new_v4()))
    }

    #[cfg(unix)]
    fn start_daemon(engine: FakeEngine, path: &Path) -> (std::thread::JoinHandle<()>, SocketFile) {
        let cancel = Arc::new(CancelRegistry::new());
        let (listener, socket_file) = bind_socket(path).unwrap();
        let handle = std::thread::spawn(move || serve(engine, listener, cancel, || {}));
        (handle, socket_file)
    }

    #[cfg(unix)]
    fn request(path: &Path, body: &str) -> Value {
        use std::os::unix::net::UnixStream;
        let mut stream = UnixStream::connect(path).unwrap();
        stream.write_all(body.as_bytes()).unwrap();
        stream.write_all(b"\n").unwrap();
        let mut reader = BufReader::new(stream);
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    }

    #[cfg(unix)]
    #[test]
    fn daemon_serves_capabilities_and_shutdown_over_socket() {
        let path = temp_socket("serve");
        let engine = FakeEngine::new(|command| match command {
            Command::Capabilities => Ok(json!({"product": "fake"})),
            Command::Shutdown => Ok(json!({"closing": true})),
            _ => Err(CommandError::new("UNEXPECTED", "unexpected command")),
        });
        let (handle, socket) = start_daemon(engine, &path);

        let reply = request(&path, r#"{"id":"1","method":"capabilities"}"#);
        assert_eq!(reply["ok"].as_bool(), Some(true));
        assert_eq!(reply["result"]["product"], "fake");

        let reply = request(&path, r#"{"id":"2","method":"shutdown"}"#);
        assert_eq!(reply["ok"].as_bool(), Some(true));

        handle.join().unwrap();
        drop(socket);
    }

    #[cfg(unix)]
    #[test]
    fn daemon_rejects_invalid_json_without_dying() {
        let path = temp_socket("invalid");
        let engine = FakeEngine::new(|_| Ok(json!({})));
        let (handle, socket) = start_daemon(engine, &path);

        let reply = request(&path, "{not json");
        assert_eq!(reply["id"], "invalid");
        assert_eq!(reply["ok"].as_bool(), Some(false));

        let _ = request(&path, r#"{"id":"2","method":"shutdown"}"#);
        handle.join().unwrap();
        drop(socket);
    }

    #[cfg(unix)]
    #[test]
    fn daemon_propagates_lease_errors() {
        let path = temp_socket("lease");
        let engine = FakeEngine::new(|command| match command {
            Command::Navigate { .. } => Err(CommandError::new("LEASE_REQUIRED", "lease required")),
            Command::Shutdown => Ok(json!({})),
            _ => Ok(json!({})),
        });
        let (handle, socket) = start_daemon(engine, &path);

        let reply = request(
            &path,
            r#"{"id":"1","method":"navigate","params":{"space":"s","url":"https://example.com"}}"#,
        );
        assert_eq!(reply["ok"].as_bool(), Some(false));
        assert_eq!(reply["error"]["code"], "LEASE_REQUIRED");

        let _ = request(&path, r#"{"id":"2","method":"shutdown"}"#);
        handle.join().unwrap();
        drop(socket);
    }

    #[cfg(unix)]
    #[test]
    fn daemon_answers_cancel_while_the_engine_is_busy() {
        let path = temp_socket("cancel");
        let (started_tx, started_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let engine = FakeEngine::new(move |command| match command {
            Command::Snapshot { .. } => {
                started_tx.send(()).unwrap();
                release_rx.recv_timeout(Duration::from_secs(5)).unwrap();
                Ok(json!({"blocked": true}))
            }
            Command::Shutdown => Ok(json!({})),
            _ => Ok(json!({})),
        });
        let (handle, socket) = start_daemon(engine, &path);

        let snapshot_path = path.clone();
        let snapshot = std::thread::spawn(move || {
            request(
                &snapshot_path,
                r#"{"id":"1","method":"snapshot","params":{"space":"s"}}"#,
            )
        });
        started_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("engine did not start the blocking command");

        let started = Instant::now();
        let reply = request(
            &path,
            r#"{"id":"2","method":"cancel","params":{"space":"s"}}"#,
        );
        assert!(started.elapsed() < Duration::from_secs(1));
        assert_eq!(reply["ok"].as_bool(), Some(true));
        assert_eq!(reply["result"]["generation"], 1);

        release_tx.send(()).unwrap();
        let snapshot_reply = snapshot.join().unwrap();
        assert_eq!(snapshot_reply["ok"].as_bool(), Some(true));

        let _ = request(&path, r#"{"id":"3","method":"shutdown"}"#);
        handle.join().unwrap();
        drop(socket);
    }
}
