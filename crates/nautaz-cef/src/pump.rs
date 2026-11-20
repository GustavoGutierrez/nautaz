//! Spec 010: CEF external message pump scheduling (`on_schedule_message_pump_work`).
//!
//! With `external_message_pump`, CEF asks the host to call `do_message_loop_work` after
//! `delay_ms` (any thread). `serve`/stdin already pump every 10 ms and need nothing; the
//! desktop window registers a waker that requests an egui frame at that time, so Chromium
//! is pumped when it has work instead of only when the UI happens to repaint.
use std::sync::OnceLock;
use std::time::Duration;

type Waker = Box<dyn Fn(Duration) + Send + Sync>;

static WAKER: OnceLock<Waker> = OnceLock::new();

/// Installs the waker once (desktop window); later calls are ignored.
pub fn set_pump_waker(waker: impl Fn(Duration) + Send + Sync + 'static) {
    let _ = WAKER.set(Box::new(waker));
}

/// CEF asked for a pump in `delay_ms` (negative or zero = as soon as possible).
pub(crate) fn schedule(delay_ms: i64) {
    if let Some(waker) = WAKER.get() {
        waker(Duration::from_millis(delay_ms.clamp(0, 60_000) as u64));
    }
}

/// Spec 016: one CEF pump inside a wait loop. In the desktop window the command runs as a
/// cooperative task and this yields to the UI driver (which pumps on its own stack and
/// keeps painting); in `serve`/stdin/headless it is `do_message_loop_work` as before.
pub(crate) fn wait_pump() {
    nautaz_runtime::cooperative::pump(cef::do_message_loop_work);
}

/// Spec 016: the sleep of a wait loop (cooperative inside a task, `thread::sleep` outside).
pub(crate) fn pause(duration: Duration) {
    nautaz_runtime::cooperative::sleep(duration);
}

/// Spec 016: one direct pump for the desktop driver while a task holds the engine.
pub fn pump_once() {
    cef::do_message_loop_work();
}
