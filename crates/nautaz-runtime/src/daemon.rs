//! Transport-agnostic daemon loop over [`crate::transport`] plus the stdin transport.

use crate::BrowserEngine;
use crate::cancel::{CancelRegistry, cancel_result};
use crate::transport::{Connection, Listener};
use nautaz_protocol::{
    ActivitySource, Command, CommandError, MAX_REQUEST_BYTES, Request, Response, respond,
};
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

fn write_socket_response(stream: &mut impl std::io::Write, response: &Response) {
    if let Ok(mut bytes) = serde_json::to_vec(response) {
        bytes.push(b'\n');
        let _ = stream.write_all(&bytes);
        let _ = stream.flush();
    }
}

fn handle_socket_connection<C: Connection>(
    mut stream: C,
    request_tx: mpsc::Sender<(Request, mpsc::SyncSender<Response>)>,
    cancel: Arc<CancelRegistry>,
) {
    use std::io::BufReader;

    if let Err(error) =
        stream.set_timeouts(Some(Duration::from_secs(5)), Some(Duration::from_secs(20)))
    {
        tracing::warn!(error = %error, "socket timeout setup failed");
        return;
    }
    let start = Instant::now();
    // One request per connection: the reader is dropped before the response is
    // written, so any bytes after the first line are intentionally ignored.
    let line = read_request(&mut BufReader::new(&mut stream));
    let writer = &mut stream;
    let request = match line {
        Ok(Some(line)) => match serde_json::from_slice::<Request>(&line) {
            Ok(request) => request,
            Err(error) => {
                let reply = respond("invalid".into(), start, Err(error.to_string()));
                write_socket_response(writer, &reply);
                return;
            }
        },
        Ok(None) => return,
        Err(error) => {
            let reply = respond("invalid".into(), start, Err(error.to_string()));
            write_socket_response(writer, &reply);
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
        write_socket_response(writer, &reply);
        return;
    }

    // Spec 053: a handoff wait may take up to 30 minutes; keep the connection that long.
    let reply_timeout = response_timeout(&request.command);
    let (reply_tx, reply_rx) = mpsc::sync_channel(1);
    if request_tx.send((request, reply_tx)).is_err() {
        let reply = respond(
            "invalid".into(),
            start,
            Err("SOCKET_ERROR: daemon control queue is unavailable"),
        );
        write_socket_response(writer, &reply);
        return;
    }
    match reply_rx.recv_timeout(reply_timeout) {
        Ok(reply) => write_socket_response(writer, &reply),
        Err(_) => {
            let reply = respond(
                "timeout".into(),
                start,
                Err("SOCKET_ERROR: daemon did not produce a response"),
            );
            write_socket_response(writer, &reply);
        }
    }
}

/// One socket request and the channel its single response goes back on.
pub type SocketRequest = (Request, mpsc::SyncSender<Response>);

/// How long the listener waits for the engine's answer: 180 s, or a handoff wait's own
/// `timeoutMs` plus a margin (spec 053).
pub fn response_timeout(command: &Command) -> Duration {
    let base = Duration::from_secs(180);
    match nautaz_protocol::handoff_wait_timeout(command) {
        Some(ms) => base.max(Duration::from_millis(ms) + Duration::from_secs(30)),
        None => base,
    }
}

/// Spec 053: a socket request the engine parked (a handoff wait), answered when ready.
pub struct ParkedRequest {
    ticket: u64,
    id: String,
    method: String,
    space: Option<String>,
    start: Instant,
    reply_tx: mpsc::SyncSender<Response>,
}

/// [`answer_socket_request`], or park the request when the engine only waits for a person
/// (`wait {condition:{kind:"handoff"}}`), so the engine thread keeps serving the others.
/// Answer parked requests with [`poll_parked_requests`].
pub fn answer_or_park<E: BrowserEngine>(
    engine: &mut E,
    request: Request,
    reply_tx: mpsc::SyncSender<Response>,
    parked: &mut Vec<ParkedRequest>,
) -> bool {
    match park_socket_request(engine, request, reply_tx, parked) {
        Some((request, reply_tx)) => answer_socket_request(engine, request, reply_tx),
        None => false,
    }
}

/// Spec 053: park `request` when the engine only waits for a person (or answer its
/// refusal right away). Gives the request back when it is not parkable, for the caller to
/// run as usual (the desktop window runs it as a cooperative task).
pub fn park_socket_request<E: BrowserEngine>(
    engine: &mut E,
    request: Request,
    reply_tx: mpsc::SyncSender<Response>,
    parked: &mut Vec<ParkedRequest>,
) -> Option<(Request, mpsc::SyncSender<Response>)> {
    let start = Instant::now();
    match engine.try_park(
        &request.command,
        ActivitySource::Socket,
        request.client.as_ref(),
    ) {
        None => Some((request, reply_tx)),
        Some(Ok(ticket)) => {
            parked.push(ParkedRequest {
                ticket,
                method: command_method(&request.command),
                space: command_space(&request.command),
                id: request.id,
                start,
                reply_tx,
            });
            None
        }
        Some(Err(error)) => {
            let method = command_method(&request.command);
            let space = command_space(&request.command);
            let id = request.id.clone();
            let reply = respond(request.id, start, Err::<Value, _>(error));
            log_request(&id, &method, space.as_deref(), &reply);
            let _ = reply_tx.send(reply);
            None
        }
    }
}

/// Answer the parked requests that are ready (call it on every loop turn).
pub fn poll_parked_requests<E: BrowserEngine>(engine: &mut E, parked: &mut Vec<ParkedRequest>) {
    parked.retain(|request| match engine.poll_parked(request.ticket) {
        None => true,
        Some(result) => {
            let reply = respond(request.id.clone(), request.start, result);
            log_request(
                &request.id,
                &request.method,
                request.space.as_deref(),
                &reply,
            );
            let _ = request.reply_tx.send(reply);
            false
        }
    });
}

/// Shutting down: every parked request is answered with the engine's error.
pub fn drop_parked_requests<E: BrowserEngine>(engine: &mut E, parked: &mut Vec<ParkedRequest>) {
    let errors = engine.drop_parked();
    for request in parked.drain(..) {
        let error = errors
            .iter()
            .find(|(ticket, _)| *ticket == request.ticket)
            .map(|(_, error)| error.clone())
            .unwrap_or_else(|| CommandError::new("CANCELLED", "Nautaz is shutting down"));
        let reply = respond(request.id.clone(), request.start, Err::<Value, _>(error));
        let _ = request.reply_tx.send(reply);
    }
}

/// Stops and joins the accept thread of [`spawn_listener`] (also on drop).
pub struct ListenerHandle {
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl ListenerHandle {
    /// Stop accepting new connections and join the accept thread.
    pub fn stop(mut self) {
        self.join();
    }

    /// Flag the accept loop to stop without joining (callable from the engine loop).
    pub fn stop_flag(&self) -> Arc<AtomicBool> {
        self.stop.clone()
    }

    fn join(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for ListenerHandle {
    fn drop(&mut self) {
        self.join();
    }
}

/// Accept connections on a thread of their own. Each connection reads one request;
/// `cancel` is answered right there (control plane, never queued behind the engine) and
/// everything else is handed to whoever owns the engine through the returned receiver:
/// the [`serve`] loop, or the desktop UI thread (spec 009).
pub fn spawn_listener<L: Listener>(
    mut listener: L,
    cancel: Arc<CancelRegistry>,
) -> (ListenerHandle, mpsc::Receiver<SocketRequest>) {
    let stop = Arc::new(AtomicBool::new(false));
    let (request_tx, request_rx) = mpsc::channel::<SocketRequest>();
    let listener_stop = stop.clone();
    tracing::info!(socket = %listener.endpoint(), "daemon listening");
    let thread = std::thread::spawn(move || {
        while !listener_stop.load(Ordering::Relaxed) {
            match listener.poll_accept() {
                Ok(Some(stream)) => {
                    let tx = request_tx.clone();
                    let cancel = cancel.clone();
                    std::thread::spawn(move || handle_socket_connection(stream, tx, cancel));
                    continue;
                }
                Ok(None) => {}
                Err(error) => tracing::warn!(error = %error, "socket accept error"),
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    });
    (
        ListenerHandle {
            stop,
            thread: Some(thread),
        },
        request_rx,
    )
}

/// Execute one socket request on the engine thread and send its response.
/// Returns `true` when it was `shutdown` (the caller starts the orderly close).
pub fn answer_socket_request<E: BrowserEngine>(
    engine: &mut E,
    request: Request,
    reply_tx: mpsc::SyncSender<Response>,
) -> bool {
    let start = Instant::now();
    let method = command_method(&request.command);
    let space = command_space(&request.command);
    let id = request.id.clone();
    let shutdown = matches!(request.command, Command::Shutdown);
    let reply = respond(
        request.id,
        start,
        engine.execute_tagged(
            request.command,
            ActivitySource::Socket,
            request.client.as_ref(),
        ),
    );
    log_request(&id, &method, space.as_deref(), &reply);
    // A refused `shutdown` (paused or revoked connection) does not close anything.
    let shutdown = shutdown && reply.ok;
    let _ = reply_tx.send(reply);
    shutdown
}

/// Serve the engine over a bound [`Listener`] (Unix socket or Windows named pipe).
/// `socket_file` goes as soon as nobody answers there: what follows may end the process without
/// running destructors (spec 058, C26), and a socket left behind is `SOCKET_STALE` for the next.
pub fn serve<E: BrowserEngine, L: Listener, F>(
    mut engine: E,
    listener: L,
    socket_file: F,
    cancel: Arc<CancelRegistry>,
    on_shutdown: impl FnOnce(),
) {
    let (listener, request_rx) = spawn_listener(listener, cancel);
    let stop = listener.stop_flag();

    let mut closing = false;
    let mut deadline = None;
    let mut parked: Vec<ParkedRequest> = Vec::new();
    loop {
        engine.tick();
        poll_parked_requests(&mut engine, &mut parked);
        if closing {
            drop_parked_requests(&mut engine, &mut parked);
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
                drop(socket_file);
                std::process::exit(1)
            }
            std::thread::sleep(Duration::from_millis(10));
            continue;
        }
        if crate::signals::termination_requested() {
            tracing::info!("termination signal: closing spaces");
            closing = true;
            engine.close_all();
            deadline = Some(Instant::now() + Duration::from_secs(5));
            stop.store(true, Ordering::Relaxed);
            continue;
        }
        match request_rx.recv_timeout(Duration::from_millis(10)) {
            Ok((request, reply_tx)) => {
                if answer_or_park(&mut engine, request, reply_tx, &mut parked) {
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
    listener.stop();
    drop(socket_file);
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
    // Spec 053: handoff waits parked by the engine (ticket, id, method, space, start).
    let mut parked: Vec<(u64, String, String, Option<String>, Instant)> = Vec::new();
    loop {
        engine.tick();
        parked.retain(
            |(ticket, id, method, space, start)| match engine.poll_parked(*ticket) {
                None => true,
                Some(result) => {
                    let response = respond(id.clone(), *start, result);
                    log_request(id, method, space.as_deref(), &response);
                    output(&response);
                    false
                }
            },
        );
        if closing {
            let errors = engine.drop_parked();
            for (ticket, id, _, _, start) in parked.drain(..) {
                let error = errors
                    .iter()
                    .find(|(t, _)| *t == ticket)
                    .map(|(_, e)| e.clone())
                    .unwrap_or_else(|| CommandError::new("CANCELLED", "Nautaz is shutting down"));
                output(&respond(id, start, Err::<Value, _>(error)));
            }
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
        if crate::signals::termination_requested() {
            tracing::info!("termination signal: closing spaces");
            closing = true;
            engine.close_all();
            deadline = Some(Instant::now() + Duration::from_secs(5));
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
                        match engine.try_park(&request.command, ActivitySource::Stdin, None) {
                            Some(Ok(ticket)) => {
                                parked.push((ticket, id, method, space, start));
                                continue;
                            }
                            Some(Err(error)) => (
                                respond(request.id, start, Err::<Value, _>(error)),
                                method,
                                space,
                                id,
                            ),
                            None => (
                                respond(
                                    request.id,
                                    start,
                                    engine.execute_from(request.command, ActivitySource::Stdin),
                                ),
                                method,
                                space,
                                id,
                            ),
                        }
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
    #[cfg(any(unix, windows))]
    use crate::transport::bind_socket;
    use serde_json::json;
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

    #[cfg(any(unix, windows))]
    fn temp_socket(label: &str) -> PathBuf {
        // Short unique suffix: macOS $TMPDIR (/var/folders/../T/) is ~50 bytes and
        // sun_path allows 103, so a full UUID overflows (SOCKET_PATH_TOO_LONG).
        let id = &uuid::Uuid::new_v4().simple().to_string()[..12];
        if cfg!(windows) {
            PathBuf::from(format!(r"\\.\pipe\nautaz-{label}-{id}"))
        } else {
            std::env::temp_dir().join(format!("nautaz-{label}-{id}.sock"))
        }
    }

    #[cfg(any(unix, windows))]
    fn start_daemon(engine: FakeEngine, path: &Path) -> std::thread::JoinHandle<()> {
        let cancel = Arc::new(CancelRegistry::new());
        let (listener, socket_file) = bind_socket(path).unwrap();
        #[cfg(unix)]
        let socket = path.to_owned();
        std::thread::spawn(move || {
            serve(engine, listener, socket_file, cancel, || {
                // C26: the teardown may never return.
                #[cfg(unix)]
                assert!(!socket.exists());
            })
        })
    }

    #[cfg(any(unix, windows))]
    fn request(path: &Path, body: &str) -> Value {
        let line = crate::transport::exchange(path, body, Duration::from_secs(10)).unwrap();
        serde_json::from_str(&line).unwrap()
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn daemon_serves_capabilities_and_shutdown_over_socket() {
        let path = temp_socket("serve");
        let engine = FakeEngine::new(|command| match command {
            Command::Capabilities => Ok(json!({"product": "fake"})),
            Command::Shutdown => Ok(json!({"closing": true})),
            _ => Err(CommandError::new("UNEXPECTED", "unexpected command")),
        });
        let handle = start_daemon(engine, &path);

        let reply = request(&path, r#"{"id":"1","method":"capabilities"}"#);
        assert_eq!(reply["ok"].as_bool(), Some(true));
        assert_eq!(reply["result"]["product"], "fake");

        let reply = request(&path, r#"{"id":"2","method":"shutdown"}"#);
        assert_eq!(reply["ok"].as_bool(), Some(true));

        handle.join().unwrap();
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn daemon_rejects_invalid_json_without_dying() {
        let path = temp_socket("invalid");
        let engine = FakeEngine::new(|_| Ok(json!({})));
        let handle = start_daemon(engine, &path);

        let reply = request(&path, "{not json");
        assert_eq!(reply["id"], "invalid");
        assert_eq!(reply["ok"].as_bool(), Some(false));

        let _ = request(&path, r#"{"id":"2","method":"shutdown"}"#);
        handle.join().unwrap();
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn daemon_propagates_lease_errors() {
        let path = temp_socket("lease");
        let engine = FakeEngine::new(|command| match command {
            Command::Navigate { .. } => Err(CommandError::new("LEASE_REQUIRED", "lease required")),
            Command::Shutdown => Ok(json!({})),
            _ => Ok(json!({})),
        });
        let handle = start_daemon(engine, &path);

        let reply = request(
            &path,
            r#"{"id":"1","method":"navigate","params":{"space":"s","url":"https://example.com"}}"#,
        );
        assert_eq!(reply["ok"].as_bool(), Some(false));
        assert_eq!(reply["error"]["code"], "LEASE_REQUIRED");

        let _ = request(&path, r#"{"id":"2","method":"shutdown"}"#);
        handle.join().unwrap();
    }

    /// Spec 009 (desktop window): the UI thread owns the engine and drains the listener
    /// bridge itself; `cancel` is still answered by the listener while the engine is busy.
    #[cfg(any(unix, windows))]
    #[test]
    fn w2_listener_bridge_feeds_an_external_engine_loop() {
        let path = temp_socket("bridge");
        let (listener, socket_file) = bind_socket(&path).unwrap();
        let cancel = Arc::new(CancelRegistry::new());
        let (handle, requests) = spawn_listener(listener, cancel);
        let (started_tx, started_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel::<()>();
        let mut engine = FakeEngine::new(move |command| match command {
            Command::Capabilities => Ok(json!({"product": "fake"})),
            Command::Snapshot { .. } => {
                started_tx.send(()).unwrap();
                release_rx.recv_timeout(Duration::from_secs(5)).unwrap();
                Ok(json!({"blocked": true}))
            }
            _ => Ok(json!({})),
        });
        // The "UI thread": answers requests until a shutdown went through.
        let ui = std::thread::spawn(move || {
            loop {
                let (request, reply) = requests.recv_timeout(Duration::from_secs(10)).unwrap();
                if answer_socket_request(&mut engine, request, reply) {
                    return engine.closing;
                }
            }
        });
        let reply = request(&path, r#"{"id":"1","method":"capabilities"}"#);
        assert_eq!(reply["result"]["product"], "fake");

        let snapshot_path = path.clone();
        let snapshot = std::thread::spawn(move || {
            request(
                &snapshot_path,
                r#"{"id":"2","method":"snapshot","params":{"space":"s"}}"#,
            )
        });
        started_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        let started = Instant::now();
        let reply = request(
            &path,
            r#"{"id":"3","method":"cancel","params":{"space":"s"}}"#,
        );
        assert!(started.elapsed() < Duration::from_secs(1));
        assert_eq!(reply["ok"].as_bool(), Some(true));
        release_tx.send(()).unwrap();
        assert_eq!(snapshot.join().unwrap()["ok"].as_bool(), Some(true));

        let reply = request(&path, r#"{"id":"4","method":"shutdown"}"#);
        assert_eq!(reply["ok"].as_bool(), Some(true));
        assert!(ui.join().unwrap(), "shutdown reached the engine");
        handle.stop();
        drop(socket_file);
        assert!(!path.exists() || cfg!(windows));
    }

    #[cfg(any(unix, windows))]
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
        let handle = start_daemon(engine, &path);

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
    }
}
