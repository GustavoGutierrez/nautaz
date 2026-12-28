//! Spec 059: the port of the window (`nautaz_desktop::updates_port`) with the same code as
//! `nautaz update`.

use super::{Found, Installation, Step, watch};
use nautaz_desktop::updates_port::{Progress, UpdateRequest, Updater};
use nautaz_download::Https;
use nautaz_update::fetch::Fetch;
use nautaz_update::{Result, UpdateError};
use serde_json::{Value, json};
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;

#[derive(Default)]
pub struct Updates {
    /// The release of the last check: the only one that can be installed.
    found: Mutex<Option<Found>>,
}

impl Updates {
    fn check(&self, this: &Installation, fetch: &dyn Fetch) -> Result<Value> {
        let found = this.look(fetch)?;
        watch::announce(this, &found);
        #[cfg_attr(not(unix), allow(unused_mut))]
        let mut value = this.describe(&found);
        #[cfg(unix)]
        if is_package(this) {
            if super::deb::asker(true).is_ok() {
                value["install"]["asksPassword"] = json!(value["install"]["ready"] == true);
            } else if value["install"]["ready"] == true {
                value["install"] = json!({
                    "ready": false,
                    "code": "UPDATE_NEEDS_ROOT",
                    "command": "nautaz update install",
                });
            }
        }
        *self.found.lock().unwrap() = Some(found);
        Ok(value)
    }

    fn install(
        &self,
        this: &Installation,
        fetch: &dyn Fetch,
        version: &str,
        progress: Progress<'_>,
        cancel: &AtomicBool,
    ) -> Result<Value> {
        let found = self.found.lock().unwrap();
        let found = found
            .as_ref()
            .filter(|found| found.release.release.version == version)
            .ok_or_else(|| UpdateError::new("UPDATE_EXPIRED", "check for updates again"))?;
        let mut progress = |step: Step, done: u64, total: u64| progress(step.as_str(), done, total);
        #[cfg(unix)]
        {
            this.install(fetch, found, cancel, &mut progress, true)
        }
        #[cfg(not(unix))]
        {
            let _ = (found, fetch, cancel, &mut progress);
            Err(this.obstacle().map_or_else(
                || UpdateError::new("UPDATE_BY_HAND", "download it by hand"),
                |obstacle| obstacle.error(),
            ))
        }
    }
}

/// The Debian package from a user's window: the system has to ask for permission.
#[cfg(unix)]
fn is_package(this: &Installation) -> bool {
    matches!(this.copy, nautaz_update::installed::Copy::Deb { .. }) && !super::is_root()
}

impl Updater for Updates {
    fn run(&self, request: &UpdateRequest, progress: Progress<'_>, cancel: &AtomicBool) -> Value {
        let this = Installation::current();
        let result = match request {
            UpdateRequest::Status => this.load_settings().map(|settings| {
                let mut value = super::cli::automatic(&this, &settings);
                value["version"] = json!(this.version.to_string());
                value
            }),
            UpdateRequest::Check { manual } => match watch::automatic(&this) {
                Some(why) if !manual => Ok(json!({"off": why})),
                _ => Https::new().and_then(|https| self.check(&this, &https)),
            },
            UpdateRequest::Install { version } => Https::new()
                .and_then(|https| self.install(&this, &https, version, progress, cancel)),
            UpdateRequest::AutoCheck(on) => this
                .change_settings(|settings| settings.auto_check = *on)
                .map(|_| Value::Null),
            UpdateRequest::Skip { version } => this
                .change_settings(|settings| settings.skipped = Some(version.clone()))
                .map(|_| Value::Null),
        };
        match result {
            Ok(result) => json!({"ok": true, "result": result}),
            Err(error) => {
                json!({"ok": false, "error": {"code": error.code, "message": error.message}})
            }
        }
    }
}
