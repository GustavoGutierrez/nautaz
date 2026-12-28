//! Spec 057 (N08): `nautaz projects run --events` as a child process of the window.
//!
//! The window shows exactly what a terminal gets, an interrupted run never touches the
//! window, and nothing of it is left behind: it gets SIGTERM (it cancels, closes its spaces
//! and writes its summary) and then, if it does not end, SIGKILL. On Linux it also ends if
//! the window dies.

use serde_json::Value;
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

/// Time for a cancelled run to close its spaces and write its summary.
const CANCEL_GRACE: Duration = Duration::from_secs(10);
/// The same while the window closes.
const CLOSE_GRACE: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Stop {
    No,
    /// The person cancelled the run.
    Cancel,
    /// The window is closing.
    Now,
}

/// Runs a registered project on `socket` and returns when nothing of the run is left.
/// `stop` is asked all the time; `event` gets the lines of the run.
pub fn run(
    program: &Path,
    project: &str,
    socket: &Path,
    stop: &dyn Fn() -> Stop,
    event: &mut dyn FnMut(Value),
) -> std::io::Result<()> {
    let mut command = Command::new(program);
    command
        .args(["projects", "run", project, "--events", "--socket"])
        .arg(socket);
    let child = spawn(&mut command)?;
    follow(child, stop, event, [CANCEL_GRACE, CLOSE_GRACE]);
    Ok(())
}

#[cfg(unix)]
fn spawn(command: &mut Command) -> std::io::Result<Child> {
    use std::os::unix::process::CommandExt;
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .process_group(0);
    // SAFETY: prctl is async-signal-safe and only touches the new process.
    #[cfg(target_os = "linux")]
    unsafe {
        command.pre_exec(|| {
            // This thread waits for the child until it ends, so it only gets the signal if
            // the whole window dies.
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
            Ok(())
        });
    }
    command.spawn()
}

#[cfg(not(unix))]
fn spawn(command: &mut Command) -> std::io::Result<Child> {
    command.stdin(Stdio::null()).stdout(Stdio::piped()).spawn()
}

/// Asks the run to end; `force` does not ask.
fn end(child: &mut Child, force: bool) {
    #[cfg(unix)]
    {
        let signal = if force { libc::SIGKILL } else { libc::SIGTERM };
        // SAFETY: the child leads its own group and has not been waited for yet.
        unsafe { libc::kill(-(child.id() as libc::pid_t), signal) };
    }
    #[cfg(not(unix))]
    {
        let _ = force;
        let _ = child.kill();
    }
}

/// Passes the run's lines on until it ends, and makes it end when told to.
fn follow(
    mut child: Child,
    stop: &dyn Fn() -> Stop,
    event: &mut dyn FnMut(Value),
    [cancel, close]: [Duration; 2],
) {
    let (tx, rx) = mpsc::channel();
    let output = child.stdout.take();
    let reader = std::thread::spawn(move || {
        for line in output.into_iter().flat_map(|o| BufReader::new(o).lines()) {
            let Ok(line) = line else { break };
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    let mut asked: Option<(Stop, Instant)> = None;
    loop {
        match rx.recv_timeout(Duration::from_millis(50)) {
            Ok(line) => {
                if let Ok(value) = serde_json::from_str(&line) {
                    event(value);
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        let wanted = stop();
        if wanted != Stop::No && asked.is_none_or(|(before, _)| before < wanted) {
            if asked.is_none() {
                end(&mut child, false);
            }
            asked = Some((wanted, Instant::now()));
        }
        if let Some((stop, since)) = asked {
            let grace = if stop == Stop::Now { close } else { cancel };
            if since.elapsed() > grace {
                end(&mut child, true);
                break;
            }
        }
    }
    let _ = child.wait();
    let _ = reader.join();
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use serde_json::json;

    /// Cancels the script when it says `stop`.
    fn cancel(script: &str) -> Vec<Value> {
        let child = spawn(Command::new("sh").args(["-c", script])).unwrap();
        let wanted = std::cell::Cell::new(Stop::No);
        let mut events = Vec::new();
        let mut keep = |event: Value| {
            if event["stop"] == true {
                wanted.set(Stop::Cancel);
            }
            events.push(event);
        };
        let grace = Duration::from_millis(1500);
        follow(child, &|| wanted.get(), &mut keep, [grace, grace]);
        events
    }

    #[test]
    fn n08_a_cancelled_run_ends_by_itself_or_is_ended() {
        // It gets to say how it ended.
        let events = cancel(
            r#"trap 'echo "{\"end\":true}"; exit 5' TERM; echo '{"stop":true}'; while :; do sleep 0.02; done"#,
        );
        assert_eq!(events, [json!({"stop": true}), json!({"end": true})]);
        // One that ignores the order does not stay, and neither do its children.
        let events = cancel(r#"trap '' TERM; sleep 600 & echo "{\"pid\":$!,\"stop\":true}"; wait"#);
        let pid = events[0]["pid"].as_i64().unwrap() as libc::pid_t;
        let started = Instant::now();
        // SAFETY: signal 0 only asks whether the process exists.
        while unsafe { libc::kill(pid, 0) } == 0 {
            assert!(started.elapsed() < Duration::from_secs(10), "left behind");
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}
