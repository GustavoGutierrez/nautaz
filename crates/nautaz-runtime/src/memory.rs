//! Spec 011: memory sampler of the Nautaz process tree.
//!
//! A worker thread (never the UI thread) walks `/proc` every
//! [`MEMORY_INTERVAL_MS`](nautaz_protocol::MEMORY_INTERVAL_MS), keeps the descendants of the
//! browser process and reads each one's PSS from `smaps_rollup` (RSS from `status` when that
//! file is unreadable). The engine attributes the latest sample to spaces with
//! [`nautaz_protocol::attribute_memory`]. Linux only: other targets report
//! `unsupported-platform` instead of a number.

use nautaz_protocol::MemorySample;
use std::sync::{Arc, Mutex, mpsc};

struct Shared {
    latest: Mutex<Option<(u64, Arc<MemorySample>)>>,
}

/// Handle of the sampler worker; dropping it stops the worker.
pub struct MemorySampler {
    shared: Arc<Shared>,
    wake: Option<mpsc::SyncSender<()>>,
}

impl MemorySampler {
    /// Starts sampling `root_pid` and its descendants. On non-Linux targets nothing runs.
    pub fn start(root_pid: u32) -> Self {
        let shared = Arc::new(Shared {
            latest: Mutex::new(None),
        });
        #[cfg(target_os = "linux")]
        {
            let (wake, requests) = mpsc::sync_channel(1);
            let worker = shared.clone();
            let spawned = std::thread::Builder::new()
                .name("nautaz-memory".into())
                .spawn(move || linux::run(root_pid, &worker, &requests));
            match spawned {
                Ok(_) => Self {
                    shared,
                    wake: Some(wake),
                },
                Err(error) => {
                    tracing::warn!(error = %error, "memory sampler thread failed to start");
                    Self { shared, wake: None }
                }
            }
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = root_pid;
            Self { shared, wake: None }
        }
    }

    /// Whether this platform measures memory at all.
    pub fn supported(&self) -> bool {
        self.wake.is_some()
    }

    /// Latest sample and its generation (increments with every pass).
    pub fn latest(&self) -> Option<(u64, Arc<MemorySample>)> {
        self.shared.latest.lock().unwrap().clone()
    }

    /// Ask for a pass now (space created/closed, navigation committed). Coalesced.
    pub fn request_now(&self) {
        if let Some(wake) = &self.wake {
            let _ = wake.try_send(());
        }
    }
}

/// Renames the calling thread (`/proc/<pid>/task/<tid>/comm`, and `/proc/<pid>/comm` on the
/// main thread). Used by sandboxed renderers to publish their Chromium child id.
pub fn set_current_thread_name(name: &str) -> bool {
    #[cfg(target_os = "linux")]
    {
        let Ok(name) = std::ffi::CString::new(name) else {
            return false;
        };
        // SAFETY: PR_SET_NAME reads a NUL-terminated string of at most 16 bytes; longer
        // names are truncated by the kernel.
        unsafe { libc::prctl(libc::PR_SET_NAME, name.as_ptr() as libc::c_ulong, 0, 0, 0) == 0 }
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = name;
        false
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use super::Shared;
    use nautaz_protocol::{
        MEMORY_INTERVAL_MS, MemoryMetric, MemoryProcessKind, MemorySample, ProcessMemory,
        classify_process, parse_renderer_marker, parse_smaps_rollup, parse_stat, parse_status_rss,
        unix_time_ms,
    };
    use std::collections::{BTreeSet, HashMap};
    use std::fs;
    use std::sync::{Arc, mpsc};
    use std::time::Duration;

    /// Classification of a process, valid while its start time does not change.
    #[derive(Clone)]
    struct Known {
        start: u64,
        kind: MemoryProcessKind,
        subtype: Option<String>,
        renderer_id: Option<u32>,
    }

    pub(super) fn run(root: u32, shared: &Shared, requests: &mpsc::Receiver<()>) {
        let mut known: HashMap<u32, Known> = HashMap::new();
        let mut generation = 0u64;
        loop {
            let sample = scan(root, &mut known);
            generation += 1;
            *shared.latest.lock().unwrap() = Some((generation, Arc::new(sample)));
            match requests.recv_timeout(Duration::from_millis(MEMORY_INTERVAL_MS)) {
                Ok(()) | Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    fn read(path: &str) -> Option<String> {
        fs::read_to_string(path).ok()
    }

    fn descendants(root: u32) -> Vec<(u32, u64)> {
        let mut parent_of: HashMap<u32, Vec<(u32, u64)>> = HashMap::new();
        let mut root_start = 0;
        let Ok(entries) = fs::read_dir("/proc") else {
            return Vec::new();
        };
        for entry in entries.flatten() {
            let Some(pid) = entry
                .file_name()
                .to_str()
                .and_then(|n| n.parse::<u32>().ok())
            else {
                continue;
            };
            let Some((ppid, start)) =
                read(&format!("/proc/{pid}/stat")).and_then(|s| parse_stat(&s))
            else {
                continue;
            };
            if pid == root {
                root_start = start;
            }
            parent_of.entry(ppid).or_default().push((pid, start));
        }
        let mut result = vec![(root, root_start)];
        let mut index = 0;
        while index < result.len() {
            if let Some(children) = parent_of.get(&result[index].0) {
                result.extend(children.iter().copied());
            }
            index += 1;
        }
        result
    }

    fn thread_names(pid: u32) -> Vec<String> {
        let Ok(tasks) = fs::read_dir(format!("/proc/{pid}/task")) else {
            return Vec::new();
        };
        tasks
            .flatten()
            .filter_map(|task| fs::read_to_string(task.path().join("comm")).ok())
            .map(|name| name.trim_end().to_string())
            .collect()
    }

    fn classify(pid: u32, start: u64, root: u32) -> Known {
        let args: Vec<String> = fs::read(format!("/proc/{pid}/cmdline"))
            .map(|bytes| {
                bytes
                    .split(|b| *b == 0)
                    .filter(|arg| !arg.is_empty())
                    .map(|arg| String::from_utf8_lossy(arg).into_owned())
                    .collect()
            })
            .unwrap_or_default();
        let threads = thread_names(pid);
        let marker = threads.iter().find_map(|name| parse_renderer_marker(name));
        let (kind, subtype) = classify_process(&args, &threads, pid == root, marker);
        Known {
            start,
            kind,
            subtype,
            renderer_id: marker,
        }
    }

    fn measure(pid: u32) -> Option<(u64, MemoryMetric)> {
        if let Some((pss, _)) =
            read(&format!("/proc/{pid}/smaps_rollup")).and_then(|s| parse_smaps_rollup(&s))
        {
            return Some((pss, MemoryMetric::Pss));
        }
        read(&format!("/proc/{pid}/status"))
            .and_then(|s| parse_status_rss(&s))
            .map(|rss| (rss, MemoryMetric::Rss))
    }

    fn scan(root: u32, known: &mut HashMap<u32, Known>) -> MemorySample {
        let tree = descendants(root);
        let alive: BTreeSet<u32> = tree.iter().map(|(pid, _)| *pid).collect();
        known.retain(|pid, _| alive.contains(pid));
        let mut processes = Vec::new();
        for (pid, start) in tree {
            // Renderers publish their marker after start-up, so only roles that cannot
            // change are cached; zygote/other are classified again on every pass.
            let cached = known
                .get(&pid)
                .filter(|k| k.start == start)
                .filter(|k| !matches!(k.kind, MemoryProcessKind::Other | MemoryProcessKind::Zygote))
                .cloned();
            let info = cached.unwrap_or_else(|| {
                let info = classify(pid, start, root);
                known.insert(pid, info.clone());
                info
            });
            let Some((bytes, metric)) = measure(pid) else {
                continue;
            };
            processes.push(ProcessMemory {
                pid,
                kind: info.kind,
                subtype: info.subtype,
                renderer_id: info.renderer_id,
                bytes,
                metric,
            });
        }
        MemorySample {
            measured_at_ms: unix_time_ms(),
            processes,
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn m011_scan_measures_this_process_as_the_browser() {
            let root = std::process::id();
            let sample = scan(root, &mut HashMap::new());
            let me = sample
                .processes
                .iter()
                .find(|p| p.pid == root)
                .expect("own process measured");
            assert_eq!(me.kind, MemoryProcessKind::Browser);
            assert!(me.bytes > 0);
            assert!(sample.measured_at_ms > 0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn m011_sampler_publishes_a_first_sample() {
        let sampler = MemorySampler::start(std::process::id());
        if !sampler.supported() {
            assert!(sampler.latest().is_none());
            return;
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while sampler.latest().is_none() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let (generation, sample) = sampler.latest().expect("sample");
        assert!(generation >= 1);
        assert!(!sample.processes.is_empty());
    }
}
