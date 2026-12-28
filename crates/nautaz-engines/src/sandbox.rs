//! Whether this process may start an engine with its whole sandbox (spec 055, E18).
//!
//! Chromium and Firefox isolate their pages with user namespaces. Ubuntu 23.10 and later give
//! them only to programs with an AppArmor profile that says so: the Debian package brings one
//! for its own `nautaz`, and everything that one starts keeps it. A copy in the user's folder
//! has none, and Nautaz neither changes the system nor turns a sandbox off.

use crate::{EngineError, Result};
use nautaz_protocol::EngineName;
use std::io;
use std::process::{Command, Stdio};

const APPARMOR_RESTRICTION: &str = "/proc/sys/kernel/apparmor_restrict_unprivileged_userns";
pub const HELP: &str =
    "https://github.com/GustavoGutierrez/nautaz/blob/main/docs/release-linux.md#sandbox";

/// Creates the namespaces a browser needs in a child that ends there.
pub fn user_namespaces() -> bool {
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::process::CommandExt;
        // Never reached as a program: the child stops before `exec` with this error.
        const CREATED: i32 = libc::EALREADY;
        let mut command = Command::new("/");
        command.stdin(Stdio::null());
        // SAFETY: both calls are async-signal-safe and touch only the new process.
        unsafe {
            command.pre_exec(|| {
                // Restricted by AppArmor, the first one works and gives no capability.
                for namespace in [libc::CLONE_NEWUSER, libc::CLONE_NEWNET] {
                    if libc::unshare(namespace) == -1 {
                        return Err(io::Error::last_os_error());
                    }
                }
                Err(io::Error::from_raw_os_error(CREATED))
            });
        }
        command
            .spawn()
            .is_err_and(|error| error.raw_os_error() == Some(CREATED))
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (Command::new("/"), Stdio::null(), io::ErrorKind::Other);
        true
    }
}

/// Whether AppArmor is why.
fn restricted_by_apparmor() -> bool {
    std::fs::read_to_string(APPARMOR_RESTRICTION).is_ok_and(|value| value.trim() == "1")
}

/// Before Chromium is downloaded, tested or started: it does not run without its sandbox.
pub fn check(engine: EngineName) -> Result<()> {
    decide(engine, user_namespaces(), restricted_by_apparmor())
}

fn decide(engine: EngineName, available: bool, apparmor: bool) -> Result<()> {
    if available || engine != EngineName::Chromium {
        return Ok(());
    }
    let why = if apparmor {
        "this system only lets programs with an AppArmor profile create the sandbox of Chromium, and this copy of Nautaz has none. Install the Debian package of Nautaz, which brings it"
    } else {
        "this system does not let this user create the namespaces that the sandbox of Chromium needs"
    };
    Err(EngineError::new(
        "ENGINE_SANDBOX_UNAVAILABLE",
        format!("{why}. Nautaz never runs Chromium without its sandbox. More: {HELP}"),
    ))
}

/// What to tell the person of an engine that does run here, with a smaller sandbox.
pub fn notice(engine: EngineName) -> Option<&'static str> {
    (engine == EngineName::Firefox && !user_namespaces()).then_some(
        "On this system Firefox runs with less isolation: its processes keep their system call filter but not their own namespaces. The Debian package of Nautaz does not have this limit.",
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use EngineName::{Chromium, Firefox};

    #[test]
    fn e18_chromium_is_refused_without_its_sandbox_and_the_text_says_what_to_do() {
        assert!(decide(Chromium, true, true).is_ok());
        assert!(decide(Firefox, false, true).is_ok());
        let error = decide(Chromium, false, true).unwrap_err();
        assert_eq!(error.code, "ENGINE_SANDBOX_UNAVAILABLE");
        assert!(error.message.contains("Debian package"), "{error}");
        let error = decide(Chromium, false, false).unwrap_err();
        assert!(!error.message.contains("AppArmor"), "{error}");
    }

    #[test]
    fn e18_the_probe_leaves_no_child_and_this_process_as_it_was() {
        let ns = || std::fs::read_link("/proc/self/ns/user").ok();
        let before = ns();
        assert_eq!(user_namespaces(), user_namespaces());
        assert_eq!(ns(), before);
    }
}
