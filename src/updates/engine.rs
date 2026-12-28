//! Spec 059: Chromium for the light package, from the same signed release. Always an order of
//! the person: `nautaz engines install chromium` or the button in «Motores web».

use super::files::Downloads;
use super::{EnginePlan, Installation, Progress, engine_error};
use nautaz_engines::Host;
use nautaz_engines::install::{Package, inspect};
use nautaz_update::fetch::Fetch;
use nautaz_update::release::RemoteFile;
use nautaz_update::{Result, UpdateError};
use std::sync::atomic::AtomicBool;

/// What installing Chromium downloads, for the question to the person.
pub struct Offer {
    pub version: String,
    pub key_id: String,
    pub plan: EnginePlan,
}

/// The Chromium of this very version: an engine only runs with the Nautaz it was made for.
pub fn offer(this: &Installation, fetch: &dyn Fetch) -> Result<Offer> {
    let found = this.look(fetch)?;
    let release = &found.release.release;
    if release.version()? != this.version {
        let message = if found.offer == nautaz_update::release::Offer::UpToDate {
            format!(
                "Chromium is published for Nautaz {} and this is {}",
                release.version, this.version
            )
        } else {
            format!(
                "Chromium is published for Nautaz {}; update this one first with `nautaz update install`",
                release.version
            )
        };
        return Err(UpdateError::new("ENGINE_VERSION_MISMATCH", message));
    }
    Ok(Offer {
        version: release.version.clone(),
        key_id: found.release.key_id.clone(),
        plan: this.engine_plan(release)?,
    })
}

/// Downloads the package. The returned folder has to live until it is installed.
pub fn download(
    this: &Installation,
    fetch: &dyn Fetch,
    offer: &Offer,
    cancel: &AtomicBool,
    progress: Progress<'_>,
) -> Result<(Package, Downloads)> {
    let downloads = Downloads::open(this.cache.as_deref(), &offer.version)?;
    let files: Vec<&RemoteFile> = offer.plan.files().collect();
    let root = this
        .engines
        .as_deref()
        .ok_or_else(|| UpdateError::new("ENGINE_IO", "no folder for the engines: set HOME"))?;
    let installs = [(root, offer.plan.disk_bytes())];
    downloads.get(fetch, &files, &installs, cancel, progress)?;
    let envelope = downloads.path(&offer.plan.descriptor);
    let host = Host::current(&this.version.to_string());
    let package = inspect(&envelope, &this.keys, &host).map_err(engine_error)?;
    Ok((package, downloads))
}

/// `nautaz engines install chromium [--yes]`.
#[cfg(not(feature = "cef-engine"))]
pub fn run(yes: bool) -> i32 {
    use nautaz_engines::cli::{Context, Failure, install_previewed, size};
    use serde_json::Value;
    let install = || -> Result<Value> {
        let this = Installation::current();
        let https = nautaz_download::Https::new()?;
        let offer = offer(&this, &https)?;
        super::cli::confirm(
            yes,
            &format!(
                "Install Chromium {} signed by key {}? It downloads {} and takes {} on disk.",
                offer.plan.version,
                offer.key_id,
                size(offer.plan.download_bytes()),
                size(offer.plan.disk_bytes())
            ),
        )?;
        let cancel = AtomicBool::new(false);
        let mut progress = super::cli::progress();
        let (package, downloads) = download(&this, &https, &offer, &cancel, &mut progress)?;
        let result = install_previewed(
            &package,
            &mut Context {
                host: Host::current(&this.version.to_string()),
                get: &super::env,
                health: &crate::entry::engine_health,
                confirm: &mut |_| None,
                progress: &mut |_, line| eprintln!("{line}"),
                now: std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |elapsed| elapsed.as_secs()),
            },
        )
        .map_err(|failure| match failure {
            Failure::Error(error) => engine_error(error),
            Failure::Usage(message) => UpdateError::new("INVALID_ARGUMENT", message),
        })?;
        downloads.discard();
        Ok(result)
    };
    super::cli::print(install())
}
