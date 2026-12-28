//! Spec 059 (A02): `serve` looks for a new version when it starts and once a day, in a thread
//! nobody waits for. Whatever goes wrong only leaves a line in the log.

use super::{Found, Installation, env, executable};
use nautaz_update::fetch::Fetch;
use nautaz_update::release::Offer;
use nautaz_update::settings::{CHECK_EVERY, why_not_automatic};
use std::time::Duration;

/// Offline when it started: sooner than the next day.
const RETRY: Duration = Duration::from_secs(60 * 60);

pub fn start() {
    let started = std::thread::Builder::new()
        .name("nautaz-updates".into())
        .spawn(|| {
            loop {
                std::thread::sleep(if check() { CHECK_EVERY } else { RETRY });
            }
        });
    if let Err(error) = started {
        tracing::warn!(%error, "no automatic update check");
    }
}

/// `false`: try again soon.
fn check() -> bool {
    let this = Installation::current();
    if let Some(why) = automatic(&this) {
        tracing::debug!(why, "no automatic update check");
        return true;
    }
    let found = nautaz_download::Https::new().and_then(|https| notice(&this, &https));
    match found {
        Ok(Some(version)) => {
            // stdout is only for JSON.
            eprintln!(
                "Nautaz {version} is available (this is {}). To install it: nautaz update install",
                this.version
            );
            true
        }
        Ok(None) => true,
        Err(error) => {
            tracing::debug!(%error, "the update check failed");
            false
        }
    }
}

/// Why this process does not check by itself.
pub fn automatic(this: &Installation) -> Option<&'static str> {
    match this.load_settings() {
        Ok(settings) => why_not_automatic(&settings, executable().as_deref(), &env),
        Err(_) => Some("setting"),
    }
}

/// Looks, and leaves what it found where clients read it. The version to announce, if any.
pub fn notice(this: &Installation, fetch: &dyn Fetch) -> nautaz_update::Result<Option<String>> {
    let found = this.look(fetch)?;
    announce(this, &found);
    let quiet = matches!(found.offer, Offer::UpToDate | Offer::Skipped);
    Ok((!quiet).then(|| found.release.release.version.clone()))
}

/// Leaves the answer in `capabilities.update`.
pub fn announce(this: &Installation, found: &Found) {
    nautaz_runtime::update_notice::set((found.offer != Offer::UpToDate).then(|| {
        (
            this.version.to_string(),
            found.release.release.version.clone(),
        )
    }));
}
