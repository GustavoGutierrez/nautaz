//! F47: graceful termination on SIGTERM/SIGINT/SIGHUP.
//!
//! The handler only sets a flag (async-signal-safe). The daemon loops poll it and
//! run the same orderly close as `shutdown`, so CEF closes its helpers and the
//! temporary profile is removed instead of leaking on a plain `kill`.

use std::sync::atomic::{AtomicBool, Ordering};

static TERMINATION: AtomicBool = AtomicBool::new(false);

/// `true` once a termination signal arrived.
pub fn termination_requested() -> bool {
    TERMINATION.load(Ordering::Relaxed)
}

/// Test/helper hook: request the same orderly close a signal would.
pub fn request_termination() {
    TERMINATION.store(true, Ordering::Relaxed);
}

#[cfg(unix)]
extern "C" fn on_signal(_signal: libc::c_int) {
    TERMINATION.store(true, Ordering::Relaxed);
}

/// Install the handlers. Call it in the browser process after CEF initialized,
/// so it replaces any handler Chromium set for these signals.
#[cfg(unix)]
pub fn install_termination_handlers() {
    for signal in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
        // SAFETY: plain sigaction with an async-signal-safe handler that only stores
        // to a static atomic; `sa_mask` is emptied before use.
        unsafe {
            let mut action: libc::sigaction = std::mem::zeroed();
            action.sa_sigaction = on_signal as *const () as usize;
            action.sa_flags = libc::SA_RESTART;
            libc::sigemptyset(&mut action.sa_mask);
            if libc::sigaction(signal, &action, std::ptr::null_mut()) != 0 {
                tracing::warn!(signal, "could not install termination handler");
            }
        }
    }
}

#[cfg(not(unix))]
pub fn install_termination_handlers() {}
