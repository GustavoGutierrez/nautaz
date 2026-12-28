//! Spec 056 (M02, M03, M17): which engines this process can use. Read once at the start and
//! given to the router (`nautaz_runtime::router`), whatever engine ends up inside.
//!
//! The base becomes the installed Chromium whenever there is one, also when another engine is
//! the default: Chromium's spaces need it in their process, and the others do not care who
//! starts them. Without Chromium the base runs the router itself.

use nautaz_engines::{Mode, preferences};
use nautaz_protocol::{
    CommandError, ENV_ENGINE, EngineDefaults, EngineName, RequiredEngine, parse_engine,
    select_engine,
};
use nautaz_runtime::router::{self, Setup};

/// Engines inside this binary.
const BUILT_IN: &[EngineName] = if cfg!(feature = "cef-engine") {
    &[EngineName::Chromium]
} else {
    &[]
};

/// The choices of the user that hold for the whole process.
pub struct Choices {
    pub defaults: EngineDefaults,
}

impl Choices {
    /// `serve`: `--engine`. `managed`: this process is the base package or an engine it handed
    /// over to; the full package has no separate engines nor defaults for them.
    pub fn read(
        serve: Option<EngineName>,
        mode: Mode,
        managed: bool,
    ) -> Result<Self, CommandError> {
        let get = |name: &str| std::env::var(name).ok();
        let env = get(ENV_ENGINE)
            .filter(|name| !name.trim().is_empty())
            .map(|name| parse_engine(&name))
            .transpose()?;
        let preference = preferences::path(&get)
            .filter(|_| managed)
            .and_then(|path| {
                preferences::Preferences::load(&path)
                    .and_then(|preferences| preferences.engine(mode))
                    .map_err(|error| CommandError::new(error.code, error.message))
                    .transpose()
            });
        Ok(Self {
            defaults: EngineDefaults {
                serve,
                env,
                preference,
            },
        })
    }

    #[cfg(all(unix, not(feature = "cef-engine")))]
    /// The engine of the spaces that do not ask for one, when the user chose it.
    pub fn chosen(&self) -> Result<Option<EngineName>, CommandError> {
        match self.defaults.serve.or(self.defaults.env) {
            Some(engine) => Ok(Some(engine)),
            None => self.defaults.preference.clone().transpose(),
        }
    }

    /// Gives the router what it needs. `chromium_error`: why the installed one cannot run.
    pub fn install(self, embedded_build: Option<String>, chromium_error: Option<CommandError>) {
        router::install(Setup {
            defaults: self.defaults,
            embedded_build,
            #[cfg(unix)]
            executors: installed::source(),
            #[cfg(not(unix))]
            executors: None,
            chromium_error,
        });
    }
}

/// Before the profile, the socket or an engine exist: `--require-engine`, and an engine named
/// by `--engine` or `NAUTAZ_ENGINE` that is not here (M03).
pub fn check(required: Option<RequiredEngine>) -> Result<(), CommandError> {
    let installed = router::installed_engines(BUILT_IN);
    nautaz_protocol::check_required_engine(required, &installed)?;
    let defaults = router::defaults();
    if defaults.serve.or(defaults.env).is_some() {
        select_engine(None, &defaults, &installed)?;
    }
    Ok(())
}

#[cfg(unix)]
pub mod installed {
    use nautaz_engines::handoff::{executors, prepare_executor};
    use nautaz_engines::install::HealthTarget;
    use nautaz_engines::store::{Store, default_root};
    use nautaz_engines::{EngineError, Host};
    use nautaz_protocol::{CommandError, ENGINE_NOT_INSTALLED, EngineIdentity, EngineName};
    use nautaz_runtime::executor::{ExecutorSource, Launch};
    use std::sync::{Arc, Mutex, Once};
    use std::time::{Duration, Instant};

    /// Every command asks what is installed, and looking checks the files of each package.
    const FRESH: Duration = Duration::from_secs(1);

    struct Installed {
        host: Host,
        seen: Mutex<Option<(Instant, Vec<EngineIdentity>)>>,
    }

    pub fn source() -> Option<Arc<dyn ExecutorSource>> {
        Some(Arc::new(Installed {
            host: Host::current(env!("CARGO_PKG_VERSION")),
            seen: Mutex::new(None),
        }))
    }

    fn store() -> nautaz_engines::Result<Option<Store>> {
        match default_root(&|name| std::env::var(name).ok()) {
            Some(root) => Store::open(&root),
            None => Ok(None),
        }
    }

    fn failed(error: EngineError) -> CommandError {
        CommandError::new(error.code, error.message)
    }

    impl ExecutorSource for Installed {
        fn list(&self) -> Vec<EngineIdentity> {
            let mut seen = self.seen.lock().unwrap();
            if let Some((at, list)) = &*seen
                && at.elapsed() < FRESH
            {
                return list.clone();
            }
            let list = store()
                .and_then(|store| match store {
                    Some(store) => executors(&store, &self.host),
                    None => Ok(Vec::new()),
                })
                .unwrap_or_else(|error| {
                    static TOLD: Once = Once::new();
                    TOLD.call_once(|| eprintln!("the installed engines cannot be read: {error}"));
                    Vec::new()
                });
            *seen = Some((Instant::now(), list.clone()));
            list
        }

        fn launch(&self, engine: EngineName, build: Option<&str>) -> Result<Launch, CommandError> {
            let missing = || {
                CommandError::new(
                    ENGINE_NOT_INSTALLED,
                    format!("{} is not installed", engine.as_str()),
                )
            };
            let store = store().map_err(failed)?.ok_or_else(missing)?;
            let build = build.ok_or_else(missing)?;
            static TOLD: Once = Once::new();
            TOLD.call_once(|| {
                if let Some(notice) = nautaz_engines::sandbox::notice(engine) {
                    eprintln!("{notice}");
                }
            });
            let prepared = prepare_executor(&store, &self.host, engine, build).map_err(failed)?;
            Ok(Launch {
                engine,
                program: prepared.entrypoint.clone(),
                args: Vec::new(),
                library_dir: Some(prepared.runtime.clone()),
                env: Vec::new(),
                identity: Some(prepared.identity.clone()),
                keep: Some(Box::new(prepared.into_lease())),
            })
        }
    }

    /// The package about to be installed, for its health check.
    pub fn candidate(target: &HealthTarget) -> Launch {
        Launch {
            engine: target.engine.name,
            program: target.entrypoint.clone(),
            args: Vec::new(),
            library_dir: Some(target.runtime.clone()),
            env: Vec::new(),
            identity: Some(target.engine.clone()),
            keep: None,
        }
    }
}
