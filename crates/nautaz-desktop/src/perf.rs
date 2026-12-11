//! Spec 010: opt-in render instrumentation of the desktop window (`NAUTAZ_PERF=1`).
//!
//! Off by default; when on, it prints one JSON line to stderr per report window (2 s by
//! default; stdout stays reserved for protocol replies). It measures the UI thread only:
//! interval between frames, time in `update`, time pumping CEF, time turning OSR frames
//! into textures, uploads/s and bytes/s, the longest gap between two CEF pumps and the
//! CPU of this (browser) process. Helper processes are measured by the bench driver.
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const ENV_PERF: &str = "NAUTAZ_PERF";
/// Report window in ms (default 2000, 250..=60000) for benches that need finer phases.
pub const ENV_PERF_WINDOW_MS: &str = "NAUTAZ_PERF_WINDOW_MS";

fn window_from_env() -> Duration {
    let ms = std::env::var(ENV_PERF_WINDOW_MS)
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(2000)
        .clamp(250, 60_000);
    Duration::from_millis(ms)
}

/// p50/p95/max of a sample set, in the same unit as the samples.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Summary {
    pub p50: f64,
    pub p95: f64,
    pub max: f64,
}

/// Nearest-rank percentiles; an empty set is all zeros.
pub fn summarize(samples: &mut [f64]) -> Summary {
    if samples.is_empty() {
        return Summary::default();
    }
    samples.sort_by(f64::total_cmp);
    let rank = |p: f64| {
        let index = ((p * samples.len() as f64).ceil() as usize).clamp(1, samples.len()) - 1;
        samples[index]
    };
    Summary {
        p50: rank(0.50),
        p95: rank(0.95),
        max: samples[samples.len() - 1],
    }
}

fn ms(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

fn json(summary: Summary) -> serde_json::Value {
    let round = |v: f64| (v * 100.0).round() / 100.0;
    serde_json::json!({"p50": round(summary.p50), "p95": round(summary.p95), "max": round(summary.max)})
}

/// utime+stime of this process in clock ticks (Linux); `None` elsewhere.
fn cpu_ticks() -> Option<u64> {
    let stat = std::fs::read_to_string("/proc/self/stat").ok()?;
    let fields: Vec<&str> = stat.rsplit_once(')')?.1.split_whitespace().collect();
    Some(fields.get(11)?.parse::<u64>().ok()? + fields.get(12)?.parse::<u64>().ok()?)
}

/// CEF pump requests (`on_schedule_message_pump_work`) by delay: 0 ms, 1-15 ms, 16+ ms.
/// Static because CEF calls the waker from any thread.
static PUMP_REQUESTS: [std::sync::atomic::AtomicU64; 3] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 3];

/// Counts one CEF pump request; cheap enough to call even when instrumentation is off.
pub fn pump_requested(delay: Duration) {
    let bucket = match delay.as_millis() {
        0 => 0,
        1..=15 => 1,
        _ => 2,
    };
    PUMP_REQUESTS[bucket].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

fn take_pump_requests() -> [u64; 3] {
    PUMP_REQUESTS
        .each_ref()
        .map(|c| c.swap(0, std::sync::atomic::Ordering::Relaxed))
}

/// Clock ticks per second; the kernel ABI value `USER_HZ` is 100 on Linux.
const CLOCK_TICKS: f64 = 100.0;

#[derive(Default)]
struct Window {
    intervals: Vec<f64>,
    updates: Vec<f64>,
    ticks: Vec<f64>,
    uploads_ms: Vec<f64>,
    uploads: u64,
    upload_bytes: u64,
    pump_gap_max: f64,
    /// Spec 016: UI-thread time spent on command work, per frame that had some.
    command_slices: Vec<f64>,
    /// Spec 016: per finished command, its longest single run on the UI thread.
    command_blocks: Vec<f64>,
    /// Spec 016: per finished command, start to response.
    command_totals: Vec<f64>,
    /// Spec 016: the longest UI-thread run of each method in the window.
    command_worst: std::collections::BTreeMap<String, f64>,
    /// Why egui repainted (`file:line` of the request), counted per frame.
    causes: std::collections::BTreeMap<String, u64>,
    /// Spec 054: UI-thread time of the agent glow per frame, and frames that drew one.
    glow_ms: Vec<f64>,
    glow_frames: u64,
}

pub struct Perf {
    enabled: bool,
    every: Duration,
    window: Window,
    started: Instant,
    cpu_start: Option<u64>,
    last_frame: Option<Instant>,
    last_pump: Option<Instant>,
    frame_start: Option<Instant>,
    frame_upload: Duration,
    adapter_reported: bool,
}

impl Perf {
    pub fn from_env() -> Self {
        let enabled = std::env::var(ENV_PERF).is_ok_and(|v| v == "1" || v == "true");
        Self::new(enabled)
    }

    pub fn new(enabled: bool) -> Self {
        Self {
            enabled,
            every: if enabled {
                window_from_env()
            } else {
                Duration::from_secs(2)
            },
            window: Window::default(),
            started: Instant::now(),
            cpu_start: if enabled { cpu_ticks() } else { None },
            last_frame: None,
            last_pump: None,
            frame_start: None,
            frame_upload: Duration::ZERO,
            adapter_reported: false,
        }
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    /// Start of `update`: records the interval since the previous frame.
    pub fn frame_begin(&mut self) {
        if !self.enabled {
            return;
        }
        let now = Instant::now();
        if let Some(last) = self.last_frame {
            self.window.intervals.push(ms(now - last));
        }
        self.last_frame = Some(now);
        self.frame_start = Some(now);
        self.frame_upload = Duration::ZERO;
    }

    /// One CEF pump (`do_message_loop_work`) that took `took`, ending now.
    pub fn pump(&mut self, took: Duration) {
        if !self.enabled {
            return;
        }
        let now = Instant::now();
        if let Some(last) = self.last_pump {
            let gap = ms(now - last);
            if gap > self.window.pump_gap_max {
                self.window.pump_gap_max = gap;
            }
        }
        self.last_pump = Some(now);
        self.window.ticks.push(ms(took));
    }

    /// One texture refresh of `bytes` that took `took` (copy, conversion and `set`).
    pub fn upload(&mut self, took: Duration, bytes: usize) {
        if !self.enabled {
            return;
        }
        self.frame_upload += took;
        self.window.uploads += 1;
        self.window.upload_bytes += bytes as u64;
    }

    /// Spec 016: one frame spent `took` on command work (polling tasks, starting jobs).
    pub fn command_slice(&mut self, took: Duration) {
        if self.enabled {
            self.window.command_slices.push(ms(took));
        }
    }

    /// Spec 016: a command finished; `longest` is its longest UI-thread run between yields.
    pub fn command(&mut self, method: &str, longest: Duration, total: Duration) {
        if self.enabled {
            let longest = ms(longest);
            self.window.command_blocks.push(longest);
            self.window.command_totals.push(ms(total));
            let worst = self
                .window
                .command_worst
                .entry(method.to_owned())
                .or_default();
            *worst = worst.max((longest * 100.0).round() / 100.0);
        }
    }

    /// Spec 054: the agent glow took `took` on the UI thread this frame over `panels`.
    pub fn glow(&mut self, took: Duration, panels: usize) {
        if self.enabled {
            self.window.glow_ms.push(ms(took));
            if panels > 0 {
                self.window.glow_frames += 1;
            }
        }
    }

    /// Prints the wgpu adapter once (which GPU and backend draw the window).
    pub fn adapter(&mut self, info: &str) {
        if self.enabled && !self.adapter_reported {
            self.adapter_reported = true;
            eprintln!(
                "{}",
                serde_json::json!({"perf": "desktop-adapter", "adapter": info})
            );
        }
    }

    /// End of `update`: closes the frame and prints the window when it is due.
    pub fn frame_end(&mut self, ctx: &eframe::egui::Context, window_size: (f32, f32)) {
        if !self.enabled {
            return;
        }
        for cause in ctx.repaint_causes() {
            let key = format!(
                "{}:{}",
                cause.file.rsplit('/').next().unwrap_or(cause.file),
                cause.line
            );
            *self.window.causes.entry(key).or_default() += 1;
        }
        if let Some(start) = self.frame_start.take() {
            self.window.updates.push(ms(start.elapsed()));
            self.window.uploads_ms.push(ms(self.frame_upload));
        }
        let elapsed = self.started.elapsed();
        if elapsed < self.every {
            return;
        }
        let seconds = elapsed.as_secs_f64();
        let cpu = cpu_ticks();
        let cpu_pct = match (self.cpu_start, cpu) {
            (Some(a), Some(b)) => Some(((b - a) as f64 / CLOCK_TICKS) / seconds * 100.0),
            _ => None,
        };
        let mut w = std::mem::take(&mut self.window);
        let frames = w.updates.len();
        let over_50 = w.intervals.iter().filter(|v| **v > 50.0).count();
        let requests = take_pump_requests();
        let line = serde_json::json!({
            "perf": "desktop",
            "t": SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0),
            "windowMs": (seconds * 1000.0).round(),
            "size": [window_size.0.round(), window_size.1.round()],
            "frames": frames,
            "fps": (frames as f64 / seconds * 10.0).round() / 10.0,
            "intervalMs": json(summarize(&mut w.intervals)),
            "updateMs": json(summarize(&mut w.updates)),
            "pumpMs": json(summarize(&mut w.ticks)),
            "pumpGapMaxMs": (w.pump_gap_max * 100.0).round() / 100.0,
            "uploadMs": json(summarize(&mut w.uploads_ms)),
            "uploadsPerSec": (w.uploads as f64 / seconds * 10.0).round() / 10.0,
            "uploadMBPerSec": (w.upload_bytes as f64 / seconds / 1e6 * 10.0).round() / 10.0,
            "cpuPct": cpu_pct.map(|v| v.round()),
            "repaintCauses": w.causes,
            "pumpRequests": {"now": requests[0], "under16ms": requests[1], "later": requests[2]},
            "framesOver50ms": over_50,
            "commands": w.command_totals.len(),
            "commandSliceMs": json(summarize(&mut w.command_slices)),
            "commandBlockMs": json(summarize(&mut w.command_blocks)),
            "commandTotalMs": json(summarize(&mut w.command_totals)),
            "commandBlockByMethodMs": w.command_worst,
            "glowMs": json(summarize(&mut w.glow_ms)),
            "glowFrames": w.glow_frames,
        });
        eprintln!("{line}");
        self.started = Instant::now();
        self.cpu_start = cpu;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spec010_summary_uses_nearest_rank() {
        let mut samples: Vec<f64> = (1..=100).map(f64::from).collect();
        assert_eq!(
            summarize(&mut samples),
            Summary {
                p50: 50.0,
                p95: 95.0,
                max: 100.0
            }
        );
        assert_eq!(summarize(&mut []), Summary::default());
        assert_eq!(summarize(&mut [7.0]).p95, 7.0);
    }

    #[test]
    fn spec010_disabled_perf_records_nothing() {
        let mut perf = Perf::new(false);
        perf.frame_begin();
        perf.pump(Duration::from_millis(3));
        perf.upload(Duration::from_millis(3), 10);
        perf.frame_end(&eframe::egui::Context::default(), (1.0, 1.0));
        assert!(perf.window.ticks.is_empty() && perf.window.uploads == 0);
    }
}
