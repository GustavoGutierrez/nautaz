//! The Firefox executor (spec 047): one process per space that drives an unmodified Firefox
//! over WebDriver BiDi and speaks the executor contract of `nautaz_protocol::executor` with
//! Nautaz. What a command means stays in Nautaz; here the page is opened, navigated, asked,
//! clicked and painted.
//!
//! `bidi`, `input`, `page` and `capture` are pure: messages in, messages out. `driver` owns
//! the processes and the two streams, on Linux only. Whatever Firefox says about a page is
//! untrusted.

pub mod bidi;
pub mod capture;
#[cfg(target_os = "linux")]
mod driver;
#[cfg(target_os = "linux")]
mod firefox;
pub mod input;
pub mod page;
pub mod profile;

/// Runs until Nautaz closes the space. `Err`: why there is no engine (any more).
#[cfg(target_os = "linux")]
pub fn run() -> Result<(), String> {
    driver::run()
}

#[cfg(not(target_os = "linux"))]
pub fn run() -> Result<(), String> {
    Err("the Firefox executor only runs on Linux for now".into())
}
