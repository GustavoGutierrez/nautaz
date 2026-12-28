//! Slow-shutdown evidence. Once the window or the daemon stops serving, the CEF teardown
//! and the profile cleanup normally take well under a second. If the process is still alive
//! at each step of [`STEPS`], one warning on stderr lists this process's threads and its
//! direct children (pid, state, kernel wait channel, Chromium process type), so a hang
//! leaves enough to tell what it waits for.
//!
//! Spec 058 (C18): the CEF teardown waits, without any limit, for the disk writes Chromium
//! still has queued (threads in `rq_qos_wait`/`jbd2_log_wait_commit`): 4-20 s measured on a
//! busy disk. With a temporary profile those writes are for a folder deleted right after, so
//! [`Teardown`] gives them [`TEMPORARY_LIMIT`] and then ends the process. A persistent
//! profile holds the user's sessions: its teardown is never cut short, only described.

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::Duration;

/// How long the teardown of a temporary profile may take (normally well under a second).
pub const TEMPORARY_LIMIT: Duration = Duration::from_secs(3);

const RUNNING: u8 = 0;
const FINISHED: u8 = 1;
const ABANDONED: u8 = 2;

/// The CEF teardown and its limit: exactly one side ends it.
#[derive(Debug, Clone, Default)]
pub struct Teardown(Arc<AtomicU8>);

impl Teardown {
    fn end(&self, how: u8) -> bool {
        self.0
            .compare_exchange(RUNNING, how, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    }

    /// The teardown returned. False when the limit already took over: the process is
    /// ending and the caller must not touch the profile.
    pub fn finish(&self) -> bool {
        self.end(FINISHED)
    }

    /// Runs `leave` after `limit` unless the teardown finished before.
    pub fn limit(&self, limit: Duration, leave: impl FnOnce() + Send + 'static) {
        let teardown = self.clone();
        let _ = std::thread::Builder::new()
            .name("nautaz-shutdown-limit".into())
            .spawn(move || {
                std::thread::sleep(limit);
                if teardown.end(ABANDONED) {
                    leave();
                }
            });
    }
}

/// Delays after the teardown starts at which the process describes itself.
pub const STEPS: [Duration; 3] = [
    Duration::from_secs(5),
    Duration::from_secs(20),
    Duration::from_secs(60),
];

/// Ends the process with success without running exit handlers: Chromium's threads are still
/// using what those would destroy.
pub fn exit_now() -> ! {
    #[cfg(unix)]
    // SAFETY: `_exit` has no preconditions and does not return.
    unsafe {
        libc::_exit(0)
    }
    #[cfg(not(unix))]
    std::process::exit(0)
}

/// `(state, ppid)` from `/proc/<pid>/stat` (fields after the last `)`, the name may hold
/// spaces and parentheses).
pub fn parse_state(stat: &str) -> Option<(char, u32)> {
    let rest = &stat[stat.rfind(')')? + 1..];
    let mut fields = rest.split_whitespace();
    let state = fields.next()?.chars().next()?;
    let ppid = fields.next()?.parse().ok()?;
    Some((state, ppid))
}

/// Short role of a child from its argv: Chromium `--type` (+ utility sub-type), else the
/// program name.
pub fn child_kind(args: &[String]) -> String {
    let switch = |name: &str| args.iter().find_map(|arg| arg.strip_prefix(name));
    match (switch("--type="), switch("--utility-sub-type=")) {
        (Some(kind), Some(sub)) => format!("{kind}:{sub}"),
        (Some(kind), None) => kind.to_string(),
        _ => args
            .first()
            .map(|program| program.rsplit('/').next().unwrap_or(program).to_string())
            .unwrap_or_else(|| "?".into()),
    }
}

/// One entry of the report: `name(state wchan)`; `wchan` "0" (running) is left out.
pub fn describe(name: &str, state: char, wchan: &str) -> String {
    let wchan = wchan.trim();
    if wchan.is_empty() || wchan == "0" {
        format!("{name}({state})")
    } else {
        format!("{name}({state} {wchan})")
    }
}

/// Starts the watcher thread; it ends with the process.
pub fn arm(context: &'static str) {
    let _ = std::thread::Builder::new()
        .name("nautaz-shutdown-watch".into())
        .spawn(move || {
            let started = std::time::Instant::now();
            for step in STEPS {
                if let Some(left) = step.checked_sub(started.elapsed()) {
                    std::thread::sleep(left);
                }
                let (threads, children) = snapshot();
                tracing::warn!(
                    context,
                    elapsed_s = started.elapsed().as_secs(),
                    threads = %threads.join(" "),
                    children = %children.join(" "),
                    "shutdown still running"
                );
            }
        });
}

#[cfg(target_os = "linux")]
fn snapshot() -> (Vec<String>, Vec<String>) {
    use std::fs;
    let read = |path: String| fs::read_to_string(path).unwrap_or_default();
    let me = std::process::id();
    let mut threads = Vec::new();
    if let Ok(tasks) = fs::read_dir("/proc/self/task") {
        for task in tasks.flatten() {
            let path = task.path();
            let base = path.display().to_string();
            let name = read(format!("{base}/comm"));
            let state = parse_state(&read(format!("{base}/stat"))).map_or('?', |(s, _)| s);
            let tid = task.file_name().to_string_lossy().into_owned();
            threads.push(describe(
                &format!("{}#{tid}", name.trim()),
                state,
                &read(format!("{base}/wchan")),
            ));
        }
    }
    let mut children = Vec::new();
    if let Ok(entries) = fs::read_dir("/proc") {
        for entry in entries.flatten() {
            let Some(pid) = entry
                .file_name()
                .to_str()
                .and_then(|n| n.parse::<u32>().ok())
            else {
                continue;
            };
            let Some((state, ppid)) = parse_state(&read(format!("/proc/{pid}/stat"))) else {
                continue;
            };
            if ppid != me {
                continue;
            }
            let args: Vec<String> = fs::read(format!("/proc/{pid}/cmdline"))
                .unwrap_or_default()
                .split(|b| *b == 0)
                .filter(|arg| !arg.is_empty())
                .map(|arg| String::from_utf8_lossy(arg).into_owned())
                .collect();
            children.push(describe(
                &format!("{pid}:{}", child_kind(&args)),
                state,
                &read(format!("/proc/{pid}/wchan")),
            ));
        }
    }
    (threads, children)
}

#[cfg(not(target_os = "linux"))]
fn snapshot() -> (Vec<String>, Vec<String>) {
    (vec!["unsupported-platform".into()], Vec::new())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn c18_a_teardown_that_never_returns_is_left_after_its_limit() {
        let (tx, rx) = std::sync::mpsc::channel();
        let teardown = Teardown::default();
        teardown.limit(Duration::from_millis(20), move || tx.send(()).unwrap());
        rx.recv_timeout(Duration::from_secs(10)).expect("left");
        // Late: the profile belongs to the side that is ending the process.
        assert!(!teardown.finish());
    }

    #[test]
    fn c18_a_teardown_that_returns_in_time_is_never_left() {
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        let teardown = Teardown::default();
        assert!(teardown.finish());
        teardown.limit(Duration::ZERO, move || tx.send(()).unwrap());
        // The closure is dropped without running: the channel closes empty.
        assert!(rx.recv_timeout(Duration::from_secs(10)).is_err());
    }

    #[test]
    fn stat_state_and_ppid_survive_names_with_parentheses() {
        assert_eq!(
            parse_state("4242 (nautaz (x) y) D 4100 4242 4100 0 -1 4194560"),
            Some(('D', 4100))
        );
        assert_eq!(parse_state("garbage"), None);
    }

    #[test]
    fn child_kind_names_chromium_process_types() {
        let args = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            child_kind(&args(&[
                "/proc/self/exe",
                "--type=utility",
                "--utility-sub-type=network.mojom.NetworkService"
            ])),
            "utility:network.mojom.NetworkService"
        );
        assert_eq!(
            child_kind(&args(&["/opt/nautaz/lib/nautaz/nautaz", "--type=zygote"])),
            "zygote"
        );
        assert_eq!(child_kind(&args(&["/usr/bin/ffmpeg", "-i", "-"])), "ffmpeg");
        assert_eq!(child_kind(&[]), "?");
    }

    #[test]
    fn describe_leaves_out_a_running_wait_channel() {
        assert_eq!(
            describe("nautaz#1", 'S', "do_wait\n"),
            "nautaz#1(S do_wait)"
        );
        assert_eq!(describe("nautaz#2", 'R', "0"), "nautaz#2(R)");
    }
}
