//! Several engines behind the one engine port (spec 056, M01–M06). The router owns which
//! engine each space runs in: Chromium inside this process (when this binary has it) and
//! every other engine in a process of its own per space ([`crate::worker`]).
//!
//! It composes with the hand-off of spec 055: the base becomes the installed Chromium
//! adapter, which runs this same router around its engine, so Chromium stays in process and
//! as fast as before. A base that only has other engines never becomes Chromium: it runs the
//! router around [`crate::no_engine::NoEngine`].
//!
//! What must hold for every engine is applied here before delegating: the choice of engine
//! (never a substitute), what it can do, sensitive data, and the limit of spaces.

use crate::cancel::CancelRegistry;
use crate::engine::{BrowserEngine, ScrollFollow, SyncSample};
use crate::executor::ExecutorSource;
use crate::window::{InputLane, SharedSurface, WindowEngine};
use crate::worker::{Answer, Worker, scrub_result};
use nautaz_protocol::{
    ActivitySource, AppMemory, CanopyTool, ClientTag, Command, CommandError, ENGINE_NOT_INSTALLED,
    EngineDefaults, EngineIdentity, EngineName, EngineSource, LayoutAction, LayoutSource,
    LayoutState, MAX_SPACES, ScrollApply, SecretValues, Support, check_engine_command,
    engine_capability, engine_support, layout_result, needs_executor, parse_engine,
    parse_layout_request, select_engine, unix_time_ms,
};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

/// How this process was started: installed once, before any engine exists.
#[derive(Default)]
pub struct Setup {
    pub defaults: EngineDefaults,
    /// Installed build of the engine inside this process, when it came from a package.
    pub embedded_build: Option<String>,
    pub executors: Option<Arc<dyn ExecutorSource>>,
    /// Chromium is installed but cannot run: what a space that asks for it is told.
    pub chromium_error: Option<CommandError>,
}

static SETUP: OnceLock<Setup> = OnceLock::new();

pub fn install(setup: Setup) {
    let _ = SETUP.set(setup);
}

pub fn embedded_build() -> Option<String> {
    SETUP.get().and_then(|setup| setup.embedded_build.clone())
}

pub fn defaults() -> EngineDefaults {
    SETUP
        .get()
        .map(|setup| setup.defaults.clone())
        .unwrap_or_default()
}

fn executor_sources() -> Vec<Arc<dyn ExecutorSource>> {
    let mut sources: Vec<Arc<dyn ExecutorSource>> = Vec::new();
    if cfg!(unix) {
        sources.extend(SETUP.get().and_then(|setup| setup.executors.clone()));
        #[cfg(debug_assertions)]
        sources.extend(test_source().into_iter().chain(firefox_source()));
    }
    sources
}

/// `built_in` and every engine that runs in its own process.
pub fn installed_engines(built_in: &[EngineName]) -> Vec<EngineName> {
    let mut names = built_in.to_vec();
    for source in executor_sources() {
        names.extend(source.list().into_iter().map(|identity| identity.name));
    }
    names
}

/// The engine of this process with every other one around it.
pub fn wrap(
    engine: Box<dyn WindowEngine>,
    embedded: Option<Embedded>,
    cancel: Arc<CancelRegistry>,
) -> Box<dyn WindowEngine> {
    Box::new(EngineRouter::new(
        engine,
        embedded,
        defaults(),
        executor_sources(),
        cancel,
    ))
}

/// The engine that runs inside this process.
pub struct Embedded {
    pub identity: EngineIdentity,
    pub modes: Vec<&'static str>,
}

/// The executor of the contract's own tests (`src/bin/nautaz-test-executor.rs`). Only debug
/// builds look for it.
#[cfg(debug_assertions)]
fn test_source() -> Option<Arc<dyn ExecutorSource>> {
    use crate::executor::Launch;
    struct Test(std::path::PathBuf);
    impl ExecutorSource for Test {
        fn list(&self) -> Vec<EngineIdentity> {
            vec![EngineIdentity {
                name: EngineName::Test,
                version: "1.0".into(),
                build: "test-1".into(),
            }]
        }
        fn launch(&self, _: EngineName, _: Option<&str>) -> Result<Launch, CommandError> {
            // Read on every launch, so one service can open well and badly behaved ones.
            let mode = std::env::var_os("NAUTAZ_TEST_EXECUTOR_MODE_FILE")
                .and_then(|path| std::fs::read_to_string(path).ok())
                .unwrap_or_default();
            Ok(Launch {
                engine: EngineName::Test,
                program: self.0.clone(),
                args: vec![mode.trim().into()],
                library_dir: None,
                env: Vec::new(),
                identity: self.list().pop(),
                keep: None,
            })
        }
    }
    std::env::var_os("NAUTAZ_TEST_EXECUTOR")
        .map(|path| Arc::new(Test(path.into())) as Arc<dyn ExecutorSource>)
}

/// Firefox before it is a package (spec 047): `NAUTAZ_FIREFOX_EXECUTOR` is the built
/// `nautaz-firefox-executor` and `NAUTAZ_FIREFOX_RUNTIME` a folder with Mozilla's own
/// `firefox/` inside, as the runtime of the package will be. Only debug builds look for them.
#[cfg(debug_assertions)]
fn firefox_source() -> Option<Arc<dyn ExecutorSource>> {
    use crate::executor::Launch;
    use std::path::PathBuf;
    struct Firefox {
        executor: PathBuf,
        runtime: PathBuf,
    }
    impl ExecutorSource for Firefox {
        fn list(&self) -> Vec<EngineIdentity> {
            let file = self.runtime.join("firefox").join("application.ini");
            let text = std::fs::read_to_string(file).unwrap_or_default();
            let field = |name: &str| {
                text.lines()
                    .find_map(|line| line.strip_prefix(name)?.strip_prefix('='))
                    .map(|value| value.trim().to_owned())
            };
            field("Version")
                .zip(field("BuildID"))
                .map(|(version, build)| EngineIdentity {
                    name: EngineName::Firefox,
                    version,
                    build,
                })
                .into_iter()
                .collect()
        }
        fn launch(&self, _: EngineName, _: Option<&str>) -> Result<Launch, CommandError> {
            Ok(Launch {
                engine: EngineName::Firefox,
                program: self.executor.clone(),
                args: Vec::new(),
                library_dir: Some(self.runtime.clone()),
                env: Vec::new(),
                identity: self.list().pop(),
                keep: None,
            })
        }
    }
    let path = |name| std::env::var_os(name).map(PathBuf::from);
    Some(Arc::new(Firefox {
        executor: path("NAUTAZ_FIREFOX_EXECUTOR")?,
        runtime: path("NAUTAZ_FIREFOX_RUNTIME")?,
    }))
}

/// The space a command acts on.
fn space_of(command: &Command) -> Option<String> {
    let value = serde_json::to_value(command).ok()?;
    value["params"]["space"].as_str().map(str::to_owned)
}

fn unknown_space() -> CommandError {
    "Unknown space".into()
}

pub struct EngineRouter {
    embedded: Box<dyn WindowEngine>,
    /// `None`: `embedded` is [`crate::no_engine::NoEngine`].
    identity: Option<Embedded>,
    defaults: EngineDefaults,
    executors: Vec<Arc<dyn ExecutorSource>>,
    cancel: Arc<CancelRegistry>,
    workers: Vec<Worker>,
    closing: Vec<Worker>,
    /// Who chose the engine of the embedded spaces opened here (popups are not).
    sources: HashMap<String, EngineSource>,
    layout: Option<Arc<Mutex<LayoutState>>>,
    parked: HashMap<u64, Answer>,
    next_parked: u64,
    shutting_down: bool,
}

impl EngineRouter {
    pub fn new(
        embedded: Box<dyn WindowEngine>,
        identity: Option<Embedded>,
        defaults: EngineDefaults,
        executors: Vec<Arc<dyn ExecutorSource>>,
        cancel: Arc<CancelRegistry>,
    ) -> Self {
        Self {
            embedded,
            identity,
            defaults,
            executors,
            cancel,
            workers: Vec::new(),
            closing: Vec::new(),
            sources: HashMap::new(),
            layout: None,
            parked: HashMap::new(),
            next_parked: 0,
            shutting_down: false,
        }
    }

    fn worker(&self, space: &str) -> Option<&Worker> {
        self.workers.iter().find(|worker| worker.id == space)
    }

    /// The worker space a command is for. Nothing is looked at while there is none.
    fn worker_of(&self, command: &Command) -> Option<&Worker> {
        if self.workers.is_empty() {
            return None;
        }
        self.worker(&space_of(command)?)
    }

    /// Everything installed right now, the embedded engine first.
    fn installed(&self) -> Vec<(EngineIdentity, Option<&Arc<dyn ExecutorSource>>)> {
        let embedded = self
            .identity
            .iter()
            .map(|embedded| (embedded.identity.clone(), None));
        let executors = self
            .executors
            .iter()
            .flat_map(|source| source.list().into_iter().map(move |it| (it, Some(source))));
        embedded.chain(executors).collect()
    }

    /// M01–M03: the engine, its build and who chose it.
    #[allow(clippy::type_complexity)]
    fn choose(
        &self,
        engine: Option<&str>,
        build: Option<&str>,
    ) -> Result<
        (
            EngineIdentity,
            EngineSource,
            Option<&Arc<dyn ExecutorSource>>,
        ),
        CommandError,
    > {
        let requested = engine.map(parse_engine).transpose()?;
        let installed = self.installed();
        let names: Vec<EngineName> = installed
            .iter()
            .map(|(identity, _)| identity.name)
            .collect();
        let (name, source) = select_engine(requested, &self.defaults, &names).map_err(|error| {
            let broken = SETUP.get().and_then(|setup| setup.chromium_error.clone());
            match broken {
                Some(broken) if requested == Some(EngineName::Chromium) => broken,
                _ => error,
            }
        })?;
        installed
            .into_iter()
            .find(|(identity, _)| {
                identity.name == name && build.is_none_or(|build| build == identity.build)
            })
            .map(|(identity, executors)| (identity, source, executors))
            .ok_or_else(|| {
                CommandError::new(
                    ENGINE_NOT_INSTALLED,
                    format!(
                        "build {} of {} is not installed",
                        build.unwrap_or_default(),
                        name.as_str()
                    ),
                )
                .with_details(json!({"engine": name, "engineBuild": build}))
            })
    }

    fn worker_spaces(&self) -> usize {
        self.workers.len() + self.closing.len()
    }

    /// The embedded engine counts its own spaces and popups; it is told about the others.
    fn count_spaces(&mut self) {
        let others = self.worker_spaces();
        self.embedded.set_other_spaces(others);
    }

    /// `Ok(None)`: the embedded engine opens it.
    fn open_worker(&mut self, command: &Command) -> Result<Option<(String, Answer)>, CommandError> {
        let Command::Create {
            viewport,
            engine,
            engine_build,
            ..
        } = command
        else {
            return Ok(None);
        };
        command.validate()?;
        let (identity, source, executors) =
            self.choose(engine.as_deref(), engine_build.as_deref())?;
        check_engine_command(identity.name, command)?;
        let Some(executors) = executors else {
            return Ok(None);
        };
        if self.shutting_down {
            return Err(CommandError::new("CANCELLED", "Nautaz is shutting down"));
        }
        if self.embedded.surfaces().len() + self.worker_spaces() >= MAX_SPACES {
            return Err("Maximum 8 live/closing spaces".into());
        }
        let launch = executors.launch(identity.name, Some(&identity.build))?;
        let (worker, answer) = Worker::open(
            launch,
            identity,
            source,
            viewport.clone(),
            self.cancel.clone(),
        )?;
        let id = worker.id.clone();
        self.workers.push(worker);
        self.count_spaces();
        Ok(Some((id, answer)))
    }

    /// Sends `command` where it belongs, or `None` for the embedded engine.
    fn post(&mut self, command: &Command) -> Option<Result<Answer, CommandError>> {
        if matches!(command, Command::Create { .. }) {
            return match self.open_worker(command) {
                Ok(None) => None,
                Ok(Some((_, answer))) => Some(Ok(answer)),
                Err(error) => Some(Err(error)),
            };
        }
        let worker = self.worker_of(command)?;
        if !needs_executor(command) {
            return None;
        }
        let admitted = command
            .validate()
            .and_then(|()| self.admits(command))
            .and_then(|()| worker.post(command.clone()));
        Some(admitted)
    }

    /// The answer of a worker, as this port gives it.
    fn answered(&mut self, result: Result<Value, CommandError>) -> Result<Value, CommandError> {
        self.reap();
        let result = result.map(|mut value| {
            // Only `space.create` answers with a space.
            if let Some(worker) = value["space"].as_str().and_then(|id| self.worker(id)) {
                let surface = worker.shared.lock().unwrap();
                surface.identity.describe(surface.source, &mut value);
            }
            value
        });
        self.scrub(result)
    }

    /// Values typed in any space are redacted in the answers of all of them.
    fn scrub(&self, result: Result<Value, CommandError>) -> Result<Value, CommandError> {
        if self.workers.is_empty() {
            return result;
        }
        let mut secrets = SecretValues::default();
        for surface in self.surfaces() {
            secrets.extend_from(&surface.lock().unwrap().state().secrets);
        }
        scrub_result(&secrets, result)
    }

    /// Forgets engines that did not start and processes that ended.
    fn reap(&mut self) {
        let before = self.worker_spaces();
        self.workers.retain(|worker| {
            let surface = worker.shared.lock().unwrap();
            surface.open || surface.lost.is_none()
        });
        self.closing.retain(|worker| !worker.finished());
        if self.worker_spaces() != before {
            self.count_spaces();
        }
    }

    fn close_worker(&mut self, space: &str) {
        if let Some(at) = self.workers.iter().position(|worker| worker.id == space) {
            let mut worker = self.workers.remove(at);
            worker.close();
            self.closing.push(worker);
            if let Some(layout) = &self.layout {
                layout.lock().unwrap().space_closed(space);
            }
        }
    }

    fn worker_status(&self, worker: &Worker) -> Value {
        let surface = worker.shared.lock().unwrap();
        let mut status = surface.state.to_json(surface.frame.generation);
        surface.identity.describe(surface.source, &mut status);
        if let Some(layout) = &self.layout {
            status["layout"] = layout.lock().unwrap().status_for(&worker.id);
        }
        status
    }

    /// Host state of a worker space: answered here, the process is not asked.
    fn execute_state(&mut self, command: Command) -> Result<Value, CommandError> {
        let space = space_of(&command).unwrap_or_default();
        let worker = self.worker(&space).ok_or_else(unknown_space)?;
        let now = unix_time_ms();
        if command.requires_lease() {
            let mut surface = worker.shared.lock().unwrap();
            surface.state.check_lease(command.lease_token(), now)?;
        }
        match command {
            Command::Status { .. } => Ok(self.worker_status(worker)),
            Command::Close { .. } => {
                self.close_worker(&space);
                Ok(json!({"closing": true}))
            }
            Command::Claim { owner, ttl_ms, .. } => {
                let token = uuid::Uuid::new_v4().to_string();
                let mut surface = worker.shared.lock().unwrap();
                let expires = surface.state.claim_lease(&owner, ttl_ms, now, &token)?;
                Ok(json!({"lease": token, "owner": owner, "expiresAt": expires}))
            }
            Command::Release { lease, .. } => {
                let mut surface = worker.shared.lock().unwrap();
                surface.state.release_lease(&lease, now)?;
                Ok(json!({"released": true}))
            }
            Command::Handoff(_) => {
                let surface = worker.shared.lock().unwrap();
                let (owner, expires) = surface.state.lease_status(now);
                Ok(json!({
                    "leaseOwner": owner,
                    "leaseExpiresAt": expires,
                    "navigationId": surface.state.navigation_id,
                }))
            }
            _ => Err(unknown_space()),
        }
    }

    /// `layout` over the spaces of every engine. Only while a worker space is open: until
    /// then the embedded engine answers as always.
    fn execute_layout(
        &mut self,
        command: Command,
        source: LayoutSource,
    ) -> Result<Value, CommandError> {
        let Command::Layout {
            action,
            space,
            fit_viewport,
            lease,
        } = command
        else {
            return Err(unknown_space());
        };
        let parsed = parse_layout_request(&action, space.as_deref(), fit_viewport)?;
        let layout = self.layout.clone().ok_or_else(unknown_space)?;
        let surfaces = self.surfaces();
        let find = |id: &str| {
            surfaces
                .iter()
                .find(|surface| surface.lock().unwrap().state().id == id)
        };
        let current = |id: &str| Some(find(id)?.lock().unwrap().state().viewport.clone());
        let mut state = layout.lock().unwrap();
        let outcome = match parsed {
            LayoutAction::Status => return Ok(state.status()),
            LayoutAction::Restore => state.restore(source, current),
            LayoutAction::Maximize { fit_viewport } => {
                let space = space.expect("validated");
                if fit_viewport {
                    let surface = find(&space).ok_or_else(unknown_space)?;
                    let mut held = surface.lock().unwrap().state().clone();
                    held.check_lease(lease.as_deref(), unix_time_ms())?;
                }
                state.maximize(&space, fit_viewport, source, current)?
            }
        };
        let mut result = layout_result(&state, &outcome);
        result["by"] = json!(source);
        drop(state);
        for change in outcome.viewport_changes {
            let lease = self.handoff_lease(&change.space);
            let resize = Command::Resize {
                space: change.space.clone(),
                viewport: change.viewport,
                lease,
            };
            match self.worker(&change.space) {
                // The window does not wait for another process.
                Some(worker) => drop(worker.post(resize)?),
                None => drop(self.embedded.execute(resize)?),
            }
        }
        Ok(result)
    }

    /// Adds which engine answered to what the embedded engine says.
    fn describe(&self, space: &str, value: &mut Value) {
        if let Some(embedded) = &self.identity {
            let source = self.sources.get(space).copied();
            embedded
                .identity
                .describe(source.unwrap_or(EngineSource::Popup), value);
        }
    }

    fn capabilities(&self, value: &mut Value) {
        let installed = self.installed();
        let mut engines = Vec::new();
        for (identity, executors) in &installed {
            let (execution, modes): (_, &[&str]) = match (executors, &self.identity) {
                (None, Some(embedded)) => ("embedded", &embedded.modes),
                _ => ("executor", &["headless"]),
            };
            let recording = value["recording"]["available"] == false;
            let missing: &[&str] = match execution {
                "embedded" if recording => &["record"],
                _ => &[],
            };
            engines.push(engine_capability(identity, execution, modes, missing));
        }
        let names: Vec<EngineName> = installed
            .iter()
            .map(|(identity, _)| identity.name)
            .collect();
        value["engines"] = json!(engines);
        value["defaultEngine"] = match select_engine(None, &self.defaults, &names) {
            Ok((engine, source)) => json!({"engine": engine, "source": source}),
            Err(error) => json!({"error": error.code}),
        };
        if self.identity.is_none() && !names.is_empty() {
            // The list of the process without an engine, plus what the others do.
            value["browserAvailable"] = json!(true);
            let commands: Vec<String> = engines
                .iter()
                .flat_map(|engine| engine["commands"].as_object().into_iter().flatten())
                .filter(|(name, _)| {
                    names
                        .iter()
                        .any(|engine| engine_support(*engine, name) != Support::Unsupported)
                })
                .map(|(name, _)| name.clone())
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .filter(|name| !HOST_ADDS.contains(&name.as_str()))
                .collect();
            value["commands"] = json!(commands);
        }
    }

    fn route(&mut self, command: Command, user: bool) -> Result<Value, CommandError> {
        if let Some(posted) = self.post(&command) {
            let answer = posted?;
            let result = loop {
                match answer.try_recv() {
                    Ok(result) => break result,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => break Err(ended()),
                    Err(std::sync::mpsc::TryRecvError::Empty) => {
                        crate::cooperative::sleep(Duration::from_millis(5));
                    }
                }
            };
            return self.answered(result);
        }
        if matches!(command, Command::Layout { .. })
            && !self.workers.is_empty()
            && self.layout.is_some()
        {
            let source = if user {
                LayoutSource::User
            } else {
                LayoutSource::Agent
            };
            return self.execute_layout(command, source);
        }
        if self.worker_of(&command).is_some() && !matches!(command, Command::Cancel { .. }) {
            self.admits(&command)?;
            let result = self.execute_state(command);
            return self.scrub(result);
        }
        self.embedded_execute(command, user)
    }

    fn embedded_execute(&mut self, command: Command, user: bool) -> Result<Value, CommandError> {
        let created = match &command {
            Command::Create {
                engine,
                engine_build,
                ..
            } if self.identity.is_some() => {
                let chosen = self.choose(engine.as_deref(), engine_build.as_deref())?;
                Some(chosen.1)
            }
            _ => None,
        };
        let status = match &command {
            Command::Status { space } => Some(space.clone()),
            _ => None,
        };
        let closed = match &command {
            Command::Close { space, .. } => Some(space.clone()),
            _ => None,
        };
        let shutdown = matches!(command, Command::Shutdown);
        let listing = matches!(command, Command::List);
        let capabilities = matches!(command, Command::Capabilities);
        if self.identity.is_none()
            && space_of(&command).is_some()
            && !matches!(command, Command::Cancel { .. } | Command::Layout { .. })
            && !self.installed().is_empty()
        {
            // There are engines; what does not exist is the space.
            return Err(unknown_space());
        }
        let mut result = if user {
            self.embedded.execute_user(command)
        } else {
            self.embedded.execute(command)
        };
        if shutdown {
            self.close_workers();
        }
        let Ok(value) = &mut result else {
            return self.scrub(result);
        };
        if let Some(source) = created
            && let Some(space) = value["space"].as_str().map(str::to_owned)
        {
            self.sources.insert(space.clone(), source);
            self.describe(&space, value);
        }
        if let Some(space) = status {
            self.describe(&space, value);
        }
        if let Some(space) = closed {
            self.sources.remove(&space);
        }
        if listing && let Some(list) = value.as_array_mut() {
            for space in list.iter_mut() {
                let id = space["id"].as_str().unwrap_or_default().to_owned();
                self.describe(&id, space);
            }
            let open = |worker: &&Worker| worker.shared.lock().unwrap().open;
            for worker in self.workers.iter().filter(open) {
                list.push(self.worker_status(worker));
            }
        }
        if capabilities {
            self.capabilities(value);
        }
        self.scrub(result)
    }

    fn close_workers(&mut self) {
        self.shutting_down = true;
        while let Some(id) = self.workers.first().map(|worker| worker.id.clone()) {
            self.close_worker(&id);
        }
    }
}

/// `capabilities.commands` the host appends itself.
const HOST_ADDS: [&str; 6] = [
    "activity",
    "artifacts",
    "group",
    "connections",
    "profiles",
    "handoff",
];

fn ended() -> CommandError {
    CommandError::new(
        nautaz_protocol::ENGINE_WORKER_EXITED,
        "the engine process of this space ended",
    )
}

impl BrowserEngine for EngineRouter {
    fn tick(&mut self) {
        self.embedded.tick();
        if self.worker_spaces() > 0 {
            self.reap();
        }
    }

    fn execute(&mut self, command: Command) -> Result<Value, CommandError> {
        self.route(command, false)
    }

    fn observe_status(&mut self, space: &str) -> Result<Value, CommandError> {
        if let Some(worker) = self.worker(space) {
            let status = Ok(self.worker_status(worker));
            return self.scrub(status);
        }
        let mut status = self.embedded.observe_status(space)?;
        self.describe(space, &mut status);
        self.scrub(Ok(status))
    }

    fn sync_sample(&mut self, space: &str, scroll: bool) -> Result<SyncSample, CommandError> {
        self.embedded.sync_sample(space, scroll)
    }

    fn scroll_follow(&mut self, apply: &ScrollApply) -> Result<ScrollFollow, CommandError> {
        self.embedded.scroll_follow(apply)
    }

    fn record_handoff_event(&mut self, space: &str, event: Value) {
        match self.worker(space) {
            Some(worker) => {
                let mut surface = worker.shared.lock().unwrap();
                surface.state.handoff_events.push(event);
            }
            None => self.embedded.record_handoff_event(space, event),
        }
    }

    fn handoff_lease(&mut self, space: &str) -> Option<String> {
        match self.worker(space) {
            Some(worker) => {
                let surface = worker.shared.lock().unwrap();
                surface.state.lease_token(unix_time_ms()).map(str::to_owned)
            }
            None => self.embedded.handoff_lease(space),
        }
    }

    fn admits(&self, command: &Command) -> Result<(), CommandError> {
        match command {
            Command::Create {
                engine,
                engine_build,
                ..
            } => {
                let (identity, ..) = self.choose(engine.as_deref(), engine_build.as_deref())?;
                return check_engine_command(identity.name, command).map(drop);
            }
            // Its members would open in the default engine.
            Command::Group(query) if query.action == "create" => {
                let (identity, ..) = self.choose(None, None)?;
                return check_engine_command(identity.name, command).map(drop);
            }
            _ => {}
        }
        match self.worker_of(command) {
            Some(worker) => {
                let engine = worker.shared.lock().unwrap().identity.name;
                check_engine_command(engine, command).map(drop)
            }
            None => Ok(()),
        }
    }

    fn runs_apart(&self, command: &Command) -> bool {
        match command {
            Command::Create {
                engine,
                engine_build,
                ..
            } => self
                .choose(engine.as_deref(), engine_build.as_deref())
                .is_ok_and(|(_, _, executors)| executors.is_some()),
            command => self.worker_of(command).is_some() && needs_executor(command),
        }
    }

    fn try_park(
        &mut self,
        command: &Command,
        source: ActivitySource,
        client: Option<&ClientTag>,
    ) -> Option<Result<u64, CommandError>> {
        let _ = (source, client);
        let answer = match self.post(command)? {
            Ok(answer) => answer,
            Err(error) => return Some(Err(error)),
        };
        self.next_parked += 1;
        self.parked.insert(self.next_parked, answer);
        Some(Ok(self.next_parked))
    }

    fn poll_parked(&mut self, id: u64) -> Option<Result<Value, CommandError>> {
        let result = match self.parked.get(&id)?.try_recv() {
            Ok(result) => result,
            Err(std::sync::mpsc::TryRecvError::Empty) => return None,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => Err(ended()),
        };
        self.parked.remove(&id);
        Some(self.answered(result))
    }

    fn drop_parked(&mut self) -> Vec<(u64, CommandError)> {
        self.parked
            .drain()
            .map(|(id, _)| {
                (
                    id,
                    CommandError::new("CANCELLED", "Nautaz is shutting down"),
                )
            })
            .collect()
    }

    fn browser_available(&self) -> bool {
        self.identity.is_some()
            || !self.workers.is_empty()
            || self
                .executors
                .iter()
                .any(|source| !source.list().is_empty())
    }

    fn close_all(&mut self) {
        self.embedded.close_all();
        self.close_workers();
    }

    fn closing_done(&self) -> bool {
        self.embedded.closing_done()
            && self.workers.is_empty()
            && self.closing.iter().all(Worker::finished)
    }
}

impl WindowEngine for EngineRouter {
    fn surfaces(&self) -> Vec<SharedSurface> {
        let mut surfaces = self.embedded.surfaces();
        for worker in &self.workers {
            if worker.shared.lock().unwrap().open {
                surfaces.push(worker.shared.clone());
            }
        }
        surfaces
    }
    fn app_memory(&self) -> AppMemory {
        self.embedded.app_memory()
    }
    fn canopy_active(&self, space: &str) -> Vec<CanopyTool> {
        self.embedded.canopy_active(space)
    }
    fn input_lane(&self, space: &str) -> Option<Rc<dyn InputLane>> {
        self.embedded.input_lane(space)
    }
    fn attach_layout(&mut self) -> Arc<Mutex<LayoutState>> {
        self.layout.insert(self.embedded.attach_layout()).clone()
    }
    fn cancel_registry(&self) -> Arc<CancelRegistry> {
        self.cancel.clone()
    }
    fn execute_observe(&mut self, command: Command) -> Result<Value, CommandError> {
        if self.worker_of(&command).is_some() {
            return self.route(command, false);
        }
        self.embedded.execute_observe(command)
    }
    fn execute_user(&mut self, command: Command) -> Result<Value, CommandError> {
        self.route(command, true)
    }
    fn set_frame_rate(&self, space: &str, fps: i32) -> bool {
        self.worker(space).is_some() || self.embedded.set_frame_rate(space, fps)
    }
    fn set_other_spaces(&mut self, count: usize) {
        self.embedded.set_other_spaces(count);
    }
}
