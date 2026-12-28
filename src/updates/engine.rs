//! Spec 059: the engines of the light package, from the same signed release. Always an order
//! of the person: `nautaz engines install <engine>` or the button in «Motores web». Firefox
//! comes from Mozilla's own server (spec 047): the release only names its file and hash.

use super::files::Downloads;
use super::{EnginePlan, Installation, Progress, engine_error};
use nautaz_engines::Host;
use nautaz_engines::install::{Package, inspect};
use nautaz_protocol::EngineName;
use nautaz_update::fetch::Fetch;
use nautaz_update::release::RemoteFile;
use nautaz_update::{Result, UpdateError};
use std::sync::atomic::AtomicBool;

/// What installing an engine downloads, for the question to the person.
pub struct Offer {
    pub version: String,
    pub key_id: String,
    pub plan: EnginePlan,
}

// Only the light copy asks in a terminal.
#[cfg(not(feature = "cef-engine"))]
impl Offer {
    pub fn question(&self) -> String {
        use nautaz_engines::cli::size;
        let plan = &self.plan;
        let origins: Vec<String> = plan
            .origins()
            .into_iter()
            .map(|(host, bytes)| format!("{} from {host}", size(bytes)))
            .collect();
        let mut question = format!(
            "Install {} {} signed by key {}? It downloads {} ({}) and takes {} on disk.",
            plan.engine.title(),
            plan.version,
            self.key_id,
            size(plan.download_bytes()),
            origins.join(", "),
            size(plan.disk_bytes())
        );
        if let Some(url) = nautaz_engines::license(plan.engine) {
            question = format!("{question} Licence: {url}.");
        }
        question + &nautaz_engines::cli::notices(plan.engine)
    }
}

/// The engine of this very version: it only runs with the Nautaz it was made for.
pub fn offer(this: &Installation, fetch: &dyn Fetch, engine: EngineName) -> Result<Offer> {
    // Before anything is downloaded.
    nautaz_engines::sandbox::check(engine).map_err(engine_error)?;
    let name = engine.title();
    let found = this.look(fetch)?;
    let release = &found.release.release;
    if release.version()? != this.version {
        let message = if found.offer == nautaz_update::release::Offer::UpToDate {
            format!(
                "{name} is published for Nautaz {} and this is {}",
                release.version, this.version
            )
        } else {
            format!(
                "{name} is published for Nautaz {}; update this one first with `nautaz update install`",
                release.version
            )
        };
        return Err(UpdateError::new("ENGINE_VERSION_MISMATCH", message));
    }
    Ok(Offer {
        version: release.version.clone(),
        key_id: found.release.key_id.clone(),
        plan: this.engine_plan(release, engine, true)?,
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

/// `nautaz engines install <engine>... [--yes]`: one question for all of them, and then each
/// on its own: one that fails does not undo nor stop the others (spec 056).
#[cfg(not(feature = "cef-engine"))]
pub fn run(engines: &[EngineName], yes: bool) -> i32 {
    use serde_json::{Value, json};
    let this = Installation::current();
    let start = || -> Result<_> {
        nautaz_engines::cli::not_root("install").map_err(engine_error)?;
        let https = nautaz_download::Https::new()?;
        let offers: Vec<Result<Offer>> = engines
            .iter()
            .map(|engine| offer(&this, &https, *engine))
            .collect();
        let questions: Vec<String> = offers.iter().flatten().map(Offer::question).collect();
        if !questions.is_empty() {
            super::cli::confirm(yes, &questions.join("\n"))?;
        }
        Ok((https, offers))
    };
    let (https, offers) = match start() {
        Ok(started) => started,
        Err(error) => return super::cli::print(Err(error)),
    };
    let mut results: Vec<Result<Value>> = offers
        .into_iter()
        .map(|offer| install(&this, &https, &offer?))
        .collect();
    if results.len() == 1 {
        return super::cli::print(results.remove(0));
    }
    let failed = results.iter().any(Result::is_err);
    let each: Vec<Value> = engines
        .iter()
        .zip(results)
        .map(|(engine, result)| match result {
            Ok(result) => json!({"engine": engine, "ok": true, "result": result}),
            Err(error) => json!({
                "engine": engine,
                "ok": false,
                "error": {"code": error.code, "message": error.message},
            }),
        })
        .collect();
    println!("{}", json!({"ok": !failed, "result": {"engines": each}}));
    i32::from(failed)
}

#[cfg(not(feature = "cef-engine"))]
fn install(this: &Installation, fetch: &dyn Fetch, offer: &Offer) -> Result<serde_json::Value> {
    use nautaz_engines::cli::{Context, Failure, install_previewed};
    let cancel = AtomicBool::new(false);
    let mut progress = super::cli::progress();
    let (package, downloads) = download(this, fetch, offer, &cancel, &mut progress)?;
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
}
