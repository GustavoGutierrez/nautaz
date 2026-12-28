//! Specs 055–057: Settings › «Motores web» runs `nautaz engines` as a library.
//! `nautaz-desktop` only knows the port (`engines_port::EngineManager`); this composition
//! root implements it with `nautaz-engines`, so the window does exactly what the CLI does on
//! the same folder and the same preferences.

use nautaz_desktop::engines_port::{EngineManager, EngineRequest};
use serde_json::{Value, json};
use std::path::PathBuf;
#[cfg(unix)]
use std::sync::atomic::{AtomicU64, Ordering};

pub struct Engines {
    /// The `nautaz` the user runs: this process, or the base that handed over to it.
    #[cfg(unix)]
    base: Option<PathBuf>,
    /// This process is an installed engine that a base handed over to.
    handed_off: bool,
    #[cfg(unix)]
    build: Option<String>,
    /// The package last shown to the user, with the number the window knows it by.
    #[cfg(unix)]
    preview: std::sync::Mutex<Option<(u64, Reviewed)>>,
    #[cfg(unix)]
    cancel: std::sync::atomic::AtomicBool,
}

#[cfg(unix)]
enum Reviewed {
    Local(nautaz_engines::install::Package),
    /// Spec 059: still to be downloaded.
    Published(crate::updates::engine::Offer),
}

impl Engines {
    /// `handed_off_by`: the base and the build, when this process is an installed engine.
    pub fn new(handed_off_by: Option<(PathBuf, Option<String>)>) -> Self {
        let handed_off = handed_off_by.is_some();
        #[cfg(unix)]
        let (base, build) = handed_off_by.unzip();
        Self {
            #[cfg(unix)]
            base: base.or_else(|| std::env::current_exe().ok()),
            #[cfg(unix)]
            build: build.flatten(),
            handed_off,
            #[cfg(unix)]
            preview: Default::default(),
            #[cfg(unix)]
            cancel: Default::default(),
        }
    }

    /// The full package: Chromium comes inside and there is no separate engine to manage.
    fn included(&self) -> bool {
        cfg!(feature = "cef-engine") && !self.handed_off
    }
}

fn error(code: &str, message: impl std::fmt::Display) -> Value {
    json!({"ok": false, "error": {"code": code, "message": message.to_string()}})
}

impl EngineManager for Engines {
    fn run(&self, request: &EngineRequest, progress: &mut dyn FnMut(&str)) -> Value {
        if self.included() {
            return match request {
                EngineRequest::List => json!({"ok": true, "result": {
                    "manage": "included",
                    "engines": [],
                    "running": {
                        "engine": "chromium",
                        "version": nautaz_engines::CHROMIUM_VERSION,
                        "platform": nautaz_update::current_platform(),
                    },
                }}),
                // Spec 059: also after an update of the full package.
                EngineRequest::CheckRestart if crate::updates::restart_command().is_some() => {
                    json!({"ok": true, "result": {"restart": true}})
                }
                _ => error(
                    "ENGINE_PLATFORM_UNSUPPORTED",
                    "this Nautaz includes Chromium; there is no separate engine to manage",
                ),
            };
        }
        #[cfg(unix)]
        return self.manage(request, progress);
        #[cfg(not(unix))]
        {
            let _ = progress;
            match request {
                EngineRequest::List => {
                    json!({"ok": true, "result": {"manage": "unsupported", "engines": []}})
                }
                _ => error(
                    "ENGINE_PLATFORM_UNSUPPORTED",
                    "there are no separate engine packages for this system",
                ),
            }
        }
    }
}

#[cfg(unix)]
mod unix {
    use super::*;
    use crate::updates::engine::{self, Offer};
    use crate::updates::{Downloads, Installation, Step};
    use nautaz_download::Https;
    use nautaz_engines::cli::{self, Context, Failure};
    use nautaz_engines::install::Phase;
    use nautaz_engines::{EngineError, Host};
    use nautaz_protocol::EngineName;
    use std::path::Path;

    const DEB_PROGRAM: &str = "/opt/nautaz/bin/nautaz";
    /// Written by the `preinst` of the Debian package over one with Chromium inside.
    const REPLACED_FULL_PACKAGE: &str = "/var/lib/nautaz/replaced-full-package";

    impl Engines {
        pub(super) fn manage(
            &self,
            request: &EngineRequest,
            progress: &mut dyn FnMut(&str),
        ) -> Value {
            let mut downloads = None;
            if let EngineRequest::Install { preview } = request {
                match self.download(*preview, progress) {
                    Ok(kept) => downloads = kept,
                    Err(failure) => return error(failure.code, failure.message),
                }
            }
            let mut context = Context {
                host: Host::current(env!("CARGO_PKG_VERSION")),
                get: &|name| std::env::var(name).ok(),
                health: &crate::entry::engine_health,
                // The window asked already; the arguments below carry `--yes`.
                confirm: &mut |_| None,
                progress: &mut |phase: Phase, _| progress(phase.as_str()),
                now: std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |elapsed| elapsed.as_secs()),
            };
            let unsupported = context.host.platform != "linux-x86_64";
            let mut command = |args: &[&str]| {
                let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
                cli::execute(&args, &mut context)
            };
            let outcome = match request {
                EngineRequest::List if unsupported => {
                    Ok(json!({"manage": "unsupported", "engines": []}))
                }
                EngineRequest::List => command(&["list"]).map(|mut list| {
                    if self.handed_off {
                        list["running"] = running(&list, self.build.as_deref());
                    }
                    list["manage"] = json!("managed");
                    list["replacedFullPackage"] = json!(
                        self.base.as_deref() == Some(Path::new(DEB_PROGRAM))
                            && Path::new(REPLACED_FULL_PACKAGE).exists()
                    );
                    list
                }),
                EngineRequest::Preview { descriptor, key } => {
                    *self.preview.lock().unwrap() = None;
                    cli::preview(descriptor, key.as_deref(), &context)
                        .map(|(package, shown)| self.keep(Reviewed::Local(package), shown))
                }
                EngineRequest::PreviewPublished { engine } => {
                    *self.preview.lock().unwrap() = None;
                    published(engine)
                        .map(|(offer, shown)| self.keep(Reviewed::Published(offer), shown))
                        .map_err(engine_failure)
                }
                EngineRequest::Install { preview } => {
                    let kept = self.preview.lock().unwrap().take();
                    match kept.filter(|(id, _)| id == preview) {
                        Some((_, Reviewed::Local(package))) => {
                            cli::install_previewed(&package, &mut context)
                        }
                        _ => Err(EngineError::new(
                            "ENGINE_PREVIEW_EXPIRED",
                            "review the package again before installing it",
                        )
                        .into()),
                    }
                }
                EngineRequest::CancelDownload => {
                    self.cancel.store(true, Ordering::Relaxed);
                    Ok(Value::Null)
                }
                EngineRequest::Verify { engine } => command(&["verify", engine]),
                EngineRequest::Default { engine, mode } => match engine {
                    Some(engine) => command(&["default", engine, "--mode", mode]),
                    None => command(&["default", "--unset", "--mode", mode]),
                },
                EngineRequest::Rollback { engine } => command(&["rollback", engine, "--yes"]),
                EngineRequest::Remove { engine, build } => match build {
                    Some(build) => command(&["remove", engine, "--build", build, "--yes"]),
                    None => command(&["remove", engine, "--yes"]),
                },
                EngineRequest::CheckRestart => match self.base.as_deref().map(runnable) {
                    Some(true) => Ok(json!({"restart": true})),
                    _ => Err(EngineError::new(
                        "NAUTAZ_RESTART_FAILED",
                        format!(
                            "{} is no longer there or cannot run",
                            self.base
                                .as_deref()
                                .unwrap_or(Path::new("nautaz"))
                                .display()
                        ),
                    )
                    .into()),
                },
            };
            if let Some(downloads) = downloads.filter(|_| outcome.is_ok()) {
                downloads.discard();
            }
            match outcome {
                Ok(result) => json!({"ok": true, "result": result}),
                Err(Failure::Error(failure)) => error(failure.code, failure.message),
                Err(Failure::Usage(message)) => error("INVALID_ARGUMENT", message),
            }
        }
    }

    impl Engines {
        fn keep(&self, reviewed: Reviewed, mut shown: Value) -> Value {
            static NEXT: AtomicU64 = AtomicU64::new(1);
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            *self.preview.lock().unwrap() = Some((id, reviewed));
            shown["preview"] = json!(id);
            shown
        }

        /// Spec 059: the files of a published package, which then is one more local package.
        fn download(
            &self,
            preview: u64,
            progress: &mut dyn FnMut(&str),
        ) -> nautaz_update::Result<Option<Downloads>> {
            let mut kept = self.preview.lock().unwrap();
            let Some((id, Reviewed::Published(offer))) = kept.as_ref() else {
                return Ok(None);
            };
            if *id != preview {
                return Ok(None);
            }
            self.cancel.store(false, Ordering::Relaxed);
            let mut shown = None;
            let mut step = |step: Step, done: u64, total: u64| {
                let percent = done * 100 / total.max(1);
                if step == Step::Downloading && shown.replace(percent) != Some(percent) {
                    progress(&format!("downloading {percent}"));
                }
            };
            let https = Https::new()?;
            let this = Installation::current();
            let (package, downloads) =
                engine::download(&this, &https, offer, &self.cancel, &mut step)?;
            *kept = Some((preview, Reviewed::Local(package)));
            Ok(Some(downloads))
        }
    }

    fn engine_failure(error: nautaz_update::UpdateError) -> Failure {
        EngineError::new(error.code, error.message).into()
    }

    /// Spec 059: the engine of this version, in the words of [`cli::preview`].
    fn published(engine: &str) -> nautaz_update::Result<(Offer, Value)> {
        let engine = nautaz_protocol::parse_engine(engine)
            .map_err(|error| nautaz_update::UpdateError::new("ENGINE_UNKNOWN", error.message))?;
        let this = Installation::current();
        let offer = engine::offer(&this, &Https::new()?, engine)?;
        let plan = &offer.plan;
        let new = plan.missing.iter().map(
            |(role, file)| json!({"role": role, "sizeBytes": file.on_disk(), "reused": false}),
        );
        let reused = plan
            .reused
            .iter()
            .map(|role| json!({"role": role, "sizeBytes": 0, "reused": true}));
        let origins: Vec<Value> = plan
            .origins()
            .into_iter()
            .map(|(host, bytes)| json!({"host": host, "bytes": bytes}))
            .collect();
        let modes: &[&str] = match engine {
            EngineName::Chromium => &["headless", "desktop"],
            // `Execution::Executor`: never the engine of the window.
            _ => &["headless"],
        };
        let shown = json!({
            "engine": engine,
            "version": plan.version,
            "buildId": Value::Null,
            "keyId": offer.key_id,
            "modes": modes,
            "origins": origins,
            "licenseUrl": nautaz_engines::license(engine),
            "components": new.chain(reused).collect::<Vec<_>>(),
            "neededBytes": plan.disk_bytes(),
            "downloadBytes": plan.download_bytes(),
            "freeBytes": this.engines.as_deref().and_then(cli::free_bytes),
            "active": Value::Null,
        });
        Ok((offer, shown))
    }

    /// What this window runs on; the version is the listed one, or the one it was built with.
    fn running(list: &Value, build: Option<&str>) -> Value {
        let listed = list["engines"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|listed| build.is_some() && listed["buildId"].as_str() == build);
        json!({
            "engine": "chromium",
            "buildId": build,
            "version": listed.map_or(json!(nautaz_engines::CHROMIUM_VERSION), |b| b["version"].clone()),
        })
    }

    fn runnable(path: &Path) -> bool {
        use std::os::unix::fs::PermissionsExt;
        path.metadata()
            .is_ok_and(|file| file.is_file() && file.permissions().mode() & 0o111 != 0)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn m15_the_running_build_is_the_leased_one_even_with_a_shared_adapter() {
            let list = json!({"engines": [
                {"buildId": "a", "version": "1", "components": ["runtime-1", "adapter-1"]},
                {"buildId": "b", "version": "2", "components": ["runtime-1", "adapter-1"]},
            ]});
            let at = |build| running(&list, build);
            assert_eq!(at(Some("b"))["buildId"], "b");
            assert_eq!(at(Some("b"))["version"], "2");
            // Its registry entry is gone, but an engine is what runs.
            assert_eq!(at(Some("c"))["buildId"], "c");
            assert_eq!(at(None)["engine"], "chromium");
        }

        #[test]
        fn n02_a_restart_needs_an_executable_file() {
            let exe = std::env::current_exe().unwrap();
            assert!(runnable(&exe));
            assert!(!runnable(exe.parent().unwrap()));
            assert!(!runnable(Path::new("/none/nautaz")));
        }

        #[test]
        fn m15_only_the_package_of_the_last_preview_can_be_installed() {
            let engines = Engines::new(Some(("/none/nautaz".into(), None)));
            let reply = engines.run(&EngineRequest::Install { preview: 1 }, &mut |_| {});
            assert_eq!(reply["error"]["code"], "ENGINE_PREVIEW_EXPIRED");
            let reply = engines.run(&EngineRequest::CheckRestart, &mut |_| {});
            assert_eq!(reply["error"]["code"], "NAUTAZ_RESTART_FAILED");
        }
    }
}
