//! Spec 016: the window runs commands as cooperative tasks, so egui keeps painting.
//!
//! Socket requests, stdin lines and the window's own engine actions (layout and Canopy
//! menu, inspector reads) enter one arrival order ([`Planner`]). Each started job runs as
//! a [`Task`] on the UI thread: whenever it waits on the page it yields, and the frame goes
//! on (CEF pumped, panels drawn) while it waits. Each frame gives command work at most
//! [`COMMAND_SLICE`] of the UI thread, shared fairly between running tasks.
//!
//! Two lanes (spec 016 D1/D1b): engine-bound jobs run one at a time in arrival order (the
//! main task holds the engine, a `RefCell` borrow); page-local input (`mouseMove`, `wheel`,
//! `scrollBy`, `touch` on a space without evidence) runs in the side lane with cloned page
//! handles ([`InputLane`]), alongside a main job of another space. Per space, arrival order
//! is always kept. `cancel` never queues (the socket listener answers it on its own thread,
//! a stdin `cancel` is answered here before anything queued), and neither does `capabilities`
//! from the socket: a client asks it to know the window is there, and the command ahead may
//! be waiting for a page (spec 058, C20).
//!
//! While the main task holds the engine, the UI draws from [`EngineView`], the copy taken
//! when the engine was last free (surfaces are shared `Arc`s, so pages keep animating);
//! engine-bound UI actions wait their turn.
use crate::canopy_ui::{self, CanopyAction};
use crate::insights::FetchStamp;
use crate::{Viewer, repaint_after};
use eframe::egui;
use nautaz_protocol::{
    ActivitySource, AppMemory, CanopyTool, Command, CommandError, ConnectionRegistry, Request,
    Response, SpaceActor, respond,
};
use nautaz_runtime::BrowserEngine;
use nautaz_runtime::cooperative::{Poll, Task};
use nautaz_runtime::scheduler::{Admission, Planner, Scope, Slice, Start};
use nautaz_runtime::window::{InputLane, SharedSurface, WindowHost, lane_accepts};
use serde_json::Value;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

/// UI-thread time per frame for command work (the rest of a 60 Hz frame paints).
pub const COMMAND_SLICE: Duration = nautaz_runtime::scheduler::DEFAULT_SLICE;

/// The engine shared by the UI and the running task.
pub(crate) type SharedEngine = Rc<RefCell<WindowHost>>;

pub(crate) enum Job {
    /// One socket request and the channel its response goes back on.
    Socket(Request, mpsc::SyncSender<Response>),
    /// One stdin line: a protocol request or a desktop `ui.*` test hook.
    Stdin(Vec<u8>),
    /// An engine action of the window itself.
    Ui(UiJob),
}

pub(crate) enum UiJob {
    /// A layout action of the person (`source:"user"`); `fallback` = focused space.
    Layout {
        command: Command,
        fallback: Option<String>,
    },
    /// A Canopy menu action.
    Canopy { space: String, action: CanopyAction },
    /// Spec 018: a `cookies` action of the "Sesión" section or the preferences;
    /// `reply` = id of the `ui.session` hook line to answer when it finishes.
    Session {
        query: nautaz_protocol::CookiesQuery,
        reply: Option<String>,
    },
    /// Spec 019: an `artifacts` command (or `capabilities`) of the preferences section;
    /// `reply` = id of the `ui.artifacts` hook line to answer when it finishes.
    Artifacts {
        request: crate::artifacts_ui::ArtifactsRequest,
        reply: Option<String>,
    },
    /// Spec 043-A: a `group` action of the group bar, the toolbar or «Viewports»;
    /// `reply` = id of the `ui.group` hook line to answer when it finishes.
    Group {
        query: Box<nautaz_protocol::GroupQuery>,
        reply: Option<String>,
    },
    /// Spec 044-A: an `artifacts` brand action of the «Informes» section; `reply` = id of
    /// the `ui.reportBrands` hook line to answer when it finishes.
    Brands {
        query: Box<nautaz_protocol::ArtifactsQuery>,
        reply: Option<String>,
    },
    /// Spec 042-B: a command of the person (QA profiles, opening/closing a space, the
    /// manual control's input), through the host like an agent's (`source:"ui"`, leases
    /// honoured, provenance «user»).
    Supervision {
        command: Command,
        purpose: crate::supervision_ui::Purpose,
    },
    /// Spec 043: an action of the «Accesibilidad»/«Comparar» tabs (`audit`, Canopy
    /// highlight, a proposed check, `evidence export`, a simulation, `canopy compare`),
    /// the agent's path with `source:"ui"`; `reply` = id of the `ui.review` hook line.
    Review {
        space: String,
        command: Box<Command>,
        purpose: crate::review_ui::Purpose,
        reply: Option<String>,
    },
    /// A read-only inspector read (`meta` for SEO, `metrics` and `insights` for
    /// Rendimiento).
    Observe {
        kind: crate::insights::ObserveKind,
        space: String,
        command: Command,
        stamp: FetchStamp,
    },
}

/// What a finished task hands back to the frame.
#[allow(clippy::large_enum_variant)] // one per finished task; short-lived
pub(crate) enum Done {
    /// A side-lane input job: its activity entry and, for stdin, the reply to print.
    Side {
        space: String,
        method: String,
        source: ActivitySource,
        /// Spec 042-B: the command and its client tag, for the provenance of the entry.
        command: Box<Command>,
        client: Option<nautaz_protocol::ClientTag>,
        result: Result<Value, CommandError>,
        duration_ms: f64,
        stdin_reply: Option<Response>,
    },
    /// The task already answered on the socket; `shutdown` starts the orderly close.
    Socket { shutdown: bool },
    /// The stdin response to print.
    Stdin(Response),
    /// A window action, its result and how long it took (ms).
    Ui(Box<UiJob>, Result<Value, CommandError>, f64),
}

struct Active {
    task: Task<Done>,
    started: Instant,
    /// Wire method (perf attribution).
    method: String,
}

/// A side-lane activity entry: space, method, source, command + client tag (spec 042-B),
/// result and duration (ms).
type PendingActivity = (
    String,
    String,
    ActivitySource,
    Option<(Box<Command>, nautaz_protocol::ClientTag)>,
    Result<Value, CommandError>,
    f64,
);

/// The planner, the main task and the side tasks (space, task).
pub(crate) struct Runner {
    planner: Planner<Job>,
    active: Option<Active>,
    side: Vec<(String, Active)>,
    cancel: std::sync::Arc<nautaz_runtime::cancel::CancelRegistry>,
    /// A global cancel was sent because the window is closing.
    close_cancel_sent: bool,
    /// Side-lane activity entries waiting for the engine to be free.
    activity: Vec<PendingActivity>,
    /// Spec 053 (H04): socket `wait {kind:"handoff"}` requests parked on the host, so the
    /// main lane keeps serving (the person's input, other agents) while they wait.
    parked: Vec<nautaz_runtime::ParkedRequest>,
    capabilities: CapabilitiesView,
}

impl Runner {
    pub(crate) fn new(cancel: std::sync::Arc<nautaz_runtime::cancel::CancelRegistry>) -> Self {
        Self {
            planner: Planner::default(),
            active: None,
            side: Vec::new(),
            cancel,
            close_cancel_sent: false,
            activity: Vec::new(),
            parked: Vec::new(),
            capabilities: CapabilitiesView::default(),
        }
    }

    /// The main task holds the engine.
    pub(crate) fn busy(&self) -> bool {
        self.active.is_some()
    }

    /// Any task (main or side) is running.
    pub(crate) fn running(&self) -> bool {
        self.active.is_some() || !self.side.is_empty()
    }

    pub(crate) fn submit(&mut self, job: Job) -> Option<Job> {
        let (scope, candidate) = job_scope(&job);
        match self.planner.admit(job, scope, candidate, false) {
            (Admission::Queued, _) => None,
            (_, job) => job,
        }
    }
}

/// A `ui.supervision` line that only reports or presses a connection button.
fn immediate_supervision(line: &[u8]) -> bool {
    let Ok(value) = serde_json::from_slice::<Value>(line) else {
        return false;
    };
    if value["method"] != "ui.supervision" {
        return false;
    }
    match value.get("params") {
        None | Some(Value::Null) => true,
        Some(Value::Object(params)) => {
            params.is_empty() || (params.len() == 1 && params.contains_key("connection"))
        }
        Some(_) => false,
    }
}

/// For a protocol request job (socket or a parsable stdin line): its space and whether the
/// side lane accepts its command.
fn request_target(job: &Job) -> Option<(Option<String>, bool)> {
    let of = |command: &Command| {
        let value = serde_json::to_value(command).unwrap_or_default();
        (
            value["params"]["space"].as_str().map(str::to_owned),
            lane_accepts(command),
        )
    };
    match job {
        Job::Socket(request, _) => Some(of(&request.command)),
        Job::Stdin(line) => serde_json::from_slice::<Request>(line)
            .ok()
            .map(|r| of(&r.command)),
        Job::Ui(_) => None,
    }
}

/// Planner scope of a job and whether it is a side-lane candidate. Desktop `ui.*` hooks,
/// space-less commands and window layout actions are global.
fn job_scope(job: &Job) -> (Scope, bool) {
    match job {
        Job::Ui(UiJob::Layout { .. })
        | Job::Ui(UiJob::Artifacts { .. })
        | Job::Ui(UiJob::Group { .. })
        | Job::Ui(UiJob::Brands { .. }) => (Scope::Global, false),
        Job::Ui(UiJob::Canopy { space, .. }) | Job::Ui(UiJob::Observe { space, .. }) => {
            (Scope::Space(space.clone()), false)
        }
        Job::Ui(UiJob::Review { space, purpose, .. }) => {
            if purpose.global() {
                (Scope::Global, false)
            } else {
                (Scope::Space(space.clone()), false)
            }
        }
        Job::Ui(UiJob::Session { query, .. }) => match &query.space {
            Some(space) => (Scope::Space(space.clone()), false),
            None => (Scope::Global, false),
        },
        Job::Ui(UiJob::Supervision { purpose, .. }) => match purpose.space() {
            Some(space) => (Scope::Space(space.to_owned()), false),
            None => (Scope::Global, false),
        },
        _ => match request_target(job) {
            Some((Some(space), side)) => (Scope::Space(space), side),
            _ => (Scope::Global, false),
        },
    }
}

/// What the UI reads from the engine every frame, copied while the engine is free.
#[derive(Default)]
pub(crate) struct EngineView {
    pub surfaces: Vec<SharedSurface>,
    pub app_memory: Option<AppMemory>,
    pub canopy: HashMap<String, Vec<CanopyTool>>,
    /// Spec 016 D1b: side lanes of the spaces that may use one (no evidence).
    pub lanes: HashMap<String, Rc<dyn InputLane>>,
    /// Spec 043-A: the host's review groups (`ReviewGroup::view`) and presets.
    pub groups: Vec<Value>,
    pub presets: Value,
    /// Spec 042-B: the host's connection registry (pause/revoke checked in the side
    /// lane too; read by the space chips and the «Agentes» section).
    pub connections: Option<Arc<Mutex<ConnectionRegistry>>>,
    /// Spec 053: the host's handoff board (H02 is checked in the side lane too).
    pub handoffs: Option<Arc<Mutex<nautaz_protocol::HandoffBoard>>>,
    /// Spec 053 (N01): names of the named spaces.
    pub names: HashMap<String, String>,
    /// Spec 042-B: who last changed each space and the QA profile it runs on.
    pub actors: HashMap<String, SpaceActor>,
    pub profiles: HashMap<String, String>,
}

impl EngineView {
    pub(crate) fn refresh(&mut self, engine: &WindowHost) {
        self.groups = engine.groups().groups().iter().map(|g| g.view()).collect();
        self.presets = engine.presets().view();
        let inner = engine.inner();
        self.surfaces = inner.surfaces();
        self.app_memory = Some(inner.app_memory());
        self.canopy = self
            .surfaces
            .iter()
            .map(|shared| {
                let id = shared.lock().unwrap().state().id.clone();
                let active = inner.canopy_active(&id);
                (id, active)
            })
            .collect();
        self.lanes = self
            .canopy
            .keys()
            .filter_map(|id| Some((id.clone(), inner.input_lane(id)?)))
            .collect();
        self.connections = Some(engine.connections_handle());
        self.handoffs = Some(engine.handoffs_handle());
        self.names = self
            .canopy
            .keys()
            .filter_map(|id| Some((id.clone(), engine.space_name(id)?.to_owned())))
            .collect();
        self.actors = self
            .canopy
            .keys()
            .filter_map(|id| Some((id.clone(), engine.space_actor(id)?)))
            .collect();
        self.profiles = self
            .canopy
            .keys()
            .filter_map(|id| Some((id.clone(), engine.space_profile(id)?.to_owned())))
            .collect();
    }

    pub(crate) fn canopy_active(&self, space: &str) -> Vec<CanopyTool> {
        self.canopy.get(space).cloned().unwrap_or_default()
    }
}

/// Spec 042-B: the same admission as the host, for what runs while a task holds the engine
/// (a paused or revoked connection runs nothing here either).
fn admit(
    connections: Option<&Arc<Mutex<ConnectionRegistry>>>,
    request: &Request,
) -> Result<(), CommandError> {
    let (Some(tag), Some(connections)) = (&request.client, connections) else {
        return Ok(());
    };
    let client = tag.sanitize()?;
    let mut registry = connections.lock().unwrap_or_else(|e| e.into_inner());
    registry.admit(&client, &request.command, nautaz_protocol::unix_time_ms())
}

/// Spec 058 (C20): the last `capabilities` read with the engine free, for the clients that
/// ask while a task holds it. Commands of one space do not change it (only the disk usage it
/// reports, hence the age limit); the global ones may.
#[derive(Default)]
struct CapabilitiesView {
    value: Value,
    read: Option<Instant>,
}

impl CapabilitiesView {
    const MAX_AGE: Duration = Duration::from_secs(1);

    fn due(&self, now: Instant) -> bool {
        self.read
            .is_none_or(|read| now.duration_since(read) >= Self::MAX_AGE)
    }

    /// The answer to `request`, or `None` when there is nothing to answer from.
    fn answer(
        &self,
        request: &Request,
        connections: Option<&Arc<Mutex<ConnectionRegistry>>>,
    ) -> Option<Response> {
        let started = Instant::now();
        self.value.is_object().then(|| {
            let result = admit(connections, request).map(|()| self.value.clone());
            respond(request.id.clone(), started, result)
        })
    }
}

/// The work of a side-lane input job: cloned page handles only, never the engine.
fn side_work(
    lane: Rc<dyn InputLane>,
    job: Job,
    connections: Option<Arc<Mutex<ConnectionRegistry>>>,
    handoffs: Option<Arc<Mutex<nautaz_protocol::HandoffBoard>>>,
) -> Box<dyn FnOnce() -> Done> {
    Box::new(move || {
        let started = Instant::now();
        let (request, reply, source) = match job {
            Job::Socket(request, reply) => (Some(request), Some(reply), ActivitySource::Socket),
            Job::Stdin(line) => (
                serde_json::from_slice::<Request>(&line).ok(),
                None,
                ActivitySource::Stdin,
            ),
            Job::Ui(_) => (None, None, ActivitySource::Ui),
        };
        let Some(request) = request else {
            unreachable!("side jobs are protocol requests")
        };
        let method = serde_json::to_value(&request.command).unwrap_or_default()["method"]
            .as_str()
            .unwrap_or("unknown")
            .to_owned();
        let client = request.client.clone();
        let admitted = admit(connections.as_ref(), &request);
        // Spec 053 (H02): a space waiting for a person refuses the agent's input here too.
        let admitted = admitted.and_then(|()| {
            let Some(handoffs) = &handoffs else {
                return Ok(());
            };
            let client = client.as_ref().and_then(|tag| tag.sanitize().ok());
            let by = nautaz_protocol::provenance(source, client.as_ref());
            let board = handoffs.lock().unwrap_or_else(|e| e.into_inner());
            board.blocks(
                lane.space(),
                &request.command,
                &by,
                nautaz_protocol::unix_time_ms(),
            )
        });
        let command = Box::new(request.command.clone());
        let result = match admitted {
            Ok(()) => lane.execute(request.command),
            Err(error) => Err(error),
        };
        let response = respond(request.id, started, result.clone());
        let stdin_reply = match reply {
            Some(reply) => {
                let _ = reply.send(response);
                None
            }
            None => Some(response),
        };
        Done::Side {
            space: lane.space().to_owned(),
            method,
            source,
            command,
            client,
            result,
            duration_ms: started.elapsed().as_secs_f64() * 1000.0,
            stdin_reply,
        }
    })
}

/// The work of one job, run inside its task.
fn job_work(engine: SharedEngine, job: Job) -> Box<dyn FnOnce() -> Done> {
    match job {
        Job::Socket(request, reply) => Box::new(move || {
            let mut engine = engine.borrow_mut();
            let shutdown = nautaz_runtime::answer_socket_request(&mut *engine, request, reply);
            Done::Socket { shutdown }
        }),
        Job::Stdin(line) => Box::new(move || {
            let start = Instant::now();
            let reply = match serde_json::from_slice::<Request>(&line) {
                Ok(request) => respond(
                    request.id,
                    start,
                    // Spec 014: recorded by the host with source stdin.
                    engine
                        .borrow_mut()
                        .execute_from(request.command, ActivitySource::Stdin),
                ),
                Err(error) => respond("invalid".into(), start, Err(error.to_string())),
            };
            Done::Stdin(reply)
        }),
        Job::Ui(ui) => Box::new(move || {
            let started = Instant::now();
            let result = {
                let mut engine = engine.borrow_mut();
                match &ui {
                    UiJob::Layout { command, fallback } => {
                        let (method, space) = crate::layout_ui::command_target(command);
                        let result = engine.inner_mut().execute_user(command.clone());
                        if let Some(space) = space.or_else(|| fallback.clone()) {
                            engine.record_external(
                                &space,
                                &method,
                                ActivitySource::Ui,
                                &result,
                                started.elapsed().as_secs_f64() * 1000.0,
                            );
                        }
                        result
                    }
                    UiJob::Canopy { space, action } => {
                        engine.execute_from(canopy_ui::command(space, *action), ActivitySource::Ui)
                    }
                    // Same path as an agent's `cookies` (lease honoured, worker read).
                    UiJob::Session { query, .. } => engine.execute_from(
                        Command::Cookies(Box::new(query.clone())),
                        ActivitySource::Ui,
                    ),
                    // Spec 019: host-level, same path as an agent's `artifacts`.
                    UiJob::Artifacts { request, .. } => match request {
                        crate::artifacts_ui::ArtifactsRequest::Query(query) => engine
                            .execute_from(Command::Artifacts(query.clone()), ActivitySource::Ui),
                        crate::artifacts_ui::ArtifactsRequest::Capabilities => {
                            engine.execute_from(Command::Capabilities, ActivitySource::Ui)
                        }
                    },
                    // Spec 043-A: host-level, same path as an agent's `group`.
                    UiJob::Group { query, .. } => {
                        engine.execute_from(Command::Group(query.clone()), ActivitySource::Ui)
                    }
                    // Spec 044-A: host-level, same path as an agent's `artifacts`.
                    UiJob::Brands { query, .. } => {
                        engine.execute_from(Command::Artifacts(query.clone()), ActivitySource::Ui)
                    }
                    UiJob::Supervision { command, .. } => {
                        engine.execute_from(command.clone(), ActivitySource::Ui)
                    }
                    UiJob::Review { command, .. } => {
                        engine.execute_from((**command).clone(), ActivitySource::Ui)
                    }
                    // The inspector reads are not recorded (Actividad, evidence).
                    UiJob::Observe { command, .. } => {
                        engine.inner_mut().execute_observe(command.clone())
                    }
                }
            };
            Done::Ui(
                Box::new(ui),
                result,
                started.elapsed().as_secs_f64() * 1000.0,
            )
        }),
    }
}

/// Wire method of a job, for the perf report (`ui.*` for the window's own actions).
fn job_method(job: &Job) -> String {
    let command = match job {
        Job::Socket(request, _) => Some(&request.command),
        Job::Stdin(_) => None,
        Job::Ui(UiJob::Layout { .. }) => return "ui.layout".into(),
        Job::Ui(UiJob::Canopy { .. }) => return "ui.canopy".into(),
        Job::Ui(UiJob::Session { query, .. }) => {
            return format!("ui.cookies.{}", query.action.as_str());
        }
        Job::Ui(UiJob::Artifacts { request, .. }) => {
            return match request {
                crate::artifacts_ui::ArtifactsRequest::Query(query) => {
                    format!("ui.artifacts.{}", query.action.as_str())
                }
                crate::artifacts_ui::ArtifactsRequest::Capabilities => "ui.capabilities".into(),
            };
        }
        Job::Ui(UiJob::Group { query, .. }) => return format!("ui.group.{}", query.action),
        Job::Ui(UiJob::Brands { query, .. }) => {
            return format!("ui.artifacts.{}", query.action.as_str());
        }
        Job::Ui(UiJob::Observe { kind, .. }) => return kind.task_name().into(),
        Job::Ui(UiJob::Supervision { purpose, .. }) => return purpose.method().into(),
        Job::Ui(UiJob::Review { purpose, .. }) => return purpose.method().into(),
    };
    let value = match (command, job) {
        (Some(command), _) => serde_json::to_value(command).unwrap_or_default(),
        (None, Job::Stdin(line)) => serde_json::from_slice(line).unwrap_or_default(),
        _ => Value::Null,
    };
    let method = value["method"].as_str().unwrap_or("unknown");
    match value["params"]["action"].as_str() {
        Some(action) if method == "canopy" => format!("canopy.{action}"),
        _ => method.to_owned(),
    }
}

/// A stdin line that is a protocol `cancel`: answered at once, never queued.
fn stdin_cancel(line: &[u8]) -> Option<Request> {
    let request = serde_json::from_slice::<Request>(line).ok()?;
    matches!(request.command, Command::Cancel { .. }).then_some(request)
}

impl Viewer {
    /// Moves new socket requests and stdin lines into the queue (spec 009 channels).
    pub(crate) fn accept_inputs(&mut self) {
        if let Some(socket) = &self.socket {
            while let Ok((request, reply)) = socket.try_recv() {
                if matches!(request.command, Command::Capabilities)
                    && !self.runner.planner.closing()
                {
                    if let Ok(mut engine) = self.engine.try_borrow_mut() {
                        nautaz_runtime::answer_socket_request(&mut *engine, request, reply);
                        continue;
                    }
                    let connections = self.engine_view.connections.as_ref();
                    if let Some(answer) = self.runner.capabilities.answer(&request, connections) {
                        let _ = reply.send(answer);
                        continue;
                    }
                }
                // Closing: the request is dropped and its client gets a socket error.
                let _ = self.runner.submit(Job::Socket(request, reply));
            }
        }
        loop {
            match self.rx.try_recv() {
                Ok(line) => {
                    if let Some(request) = stdin_cancel(&line) {
                        self.answer_stdin_cancel(request);
                        continue;
                    }
                    // Spec 042-B: the «Agentes» buttons change the connection registry
                    // right away, even while a task holds the engine; so do their hook and
                    // its report (neither touches the engine).
                    if immediate_supervision(&line)
                        && let Some(crate::supervision_ui::SupervisionHook::Reply(reply)) =
                            self.ui_supervision_command(&line, Instant::now())
                    {
                        print_reply(&reply);
                        continue;
                    }
                    if let Some(Job::Stdin(line)) = self.runner.submit(Job::Stdin(line)) {
                        let id = serde_json::from_slice::<Request>(&line)
                            .map(|r| r.id)
                            .unwrap_or_else(|_| "invalid".into());
                        print_reply(&respond(
                            id,
                            Instant::now(),
                            Err::<Value, _>(CommandError::new(
                                "SHUTTING_DOWN",
                                "the window is closing",
                            )),
                        ));
                    }
                }
                Err(mpsc::TryRecvError::Empty) => break,
                // stdin EOF (desktop launcher, `< /dev/null`, controller gone): stop reading
                // and keep the window; it closes from the window or with `shutdown`.
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.stdin_open = false;
                    break;
                }
            }
        }
    }

    /// Spec 016: a stdin `cancel` reaches the cancellation registry right away, like the
    /// socket listener's control plane, even while a task holds the engine.
    fn answer_stdin_cancel(&mut self, request: Request) {
        let start = Instant::now();
        let reply = match request.command.validate() {
            Ok(()) => {
                let Command::Cancel { space, reason } = request.command else {
                    unreachable!("checked by stdin_cancel")
                };
                respond(
                    request.id,
                    start,
                    Ok::<Value, CommandError>(nautaz_runtime::cancel::cancel_result(
                        &self.runner.cancel,
                        space,
                        reason,
                    )),
                )
            }
            Err(error) => respond(request.id, start, Err(error)),
        };
        print_reply(&reply);
    }

    /// Queues an engine action of the window (runs after the jobs already queued).
    pub(crate) fn submit_ui(&mut self, job: UiJob) {
        let _ = self.runner.submit(Job::Ui(job));
    }

    /// Starts what the planner allows and runs the tasks for at most one slice of this
    /// frame, a short turn each so a busy task never starves the others.
    pub(crate) fn run_jobs(&mut self, ctx: &egui::Context) {
        const TURN: Duration = Duration::from_millis(2);
        let started = Instant::now();
        let slice = Slice::new(started, COMMAND_SLICE);
        let mut worked = false;
        loop {
            worked |= self.start_jobs(ctx, &slice);
            if !self.runner.running() {
                break;
            }
            worked = true;
            let mut hot = false;
            let mut wake = crate::MAX_PUMP_INTERVAL;
            let mut finished = Vec::new();
            {
                let perf = &mut self.perf;
                let mut pump = || {
                    let pumped = Instant::now();
                    if let Some(pump) = self.pump {
                        (pump.once)();
                    }
                    perf.pump(pumped.elapsed());
                };
                let now = Instant::now();
                let turn = Slice::new(
                    now,
                    TURN.min(slice.deadline().saturating_duration_since(now)),
                );
                let runner = &mut self.runner;
                let tasks = runner.active.iter_mut().map(|a| (None, a)).chain(
                    runner
                        .side
                        .iter_mut()
                        .map(|(space, a)| (Some(space.clone()), a)),
                );
                for (lane, active) in tasks {
                    match active.task.poll(&turn, &mut pump) {
                        Poll::Ready(done) => {
                            hot = true;
                            finished.push((lane, done));
                        }
                        Poll::Pending { wake_in } => {
                            hot |= wake_in.is_zero();
                            wake = wake.min(wake_in);
                        }
                    }
                }
            }
            for (lane, done) in finished {
                let finished = match &lane {
                    None => self.runner.active.take().expect("main task"),
                    Some(space) => {
                        let index = self
                            .runner
                            .side
                            .iter()
                            .position(|(s, _)| s == space)
                            .expect("side task");
                        self.runner.side.remove(index).1
                    }
                };
                self.perf.command(
                    &finished.method,
                    finished.task.longest_run(),
                    finished.started.elapsed(),
                );
                match &lane {
                    None => self.runner.planner.finish_main(),
                    Some(space) => self.runner.planner.finish_side(space),
                }
                self.finish_job(ctx, done);
                self.flush_free();
            }
            if !slice.open(Instant::now()) || !hot {
                if self.runner.running() {
                    repaint_after(ctx, wake);
                }
                break;
            }
        }
        if self.runner.planner.queued() > 0 && !slice.open(Instant::now()) {
            ctx.request_repaint();
        }
        if worked {
            self.perf.command_slice(started.elapsed());
        }
    }

    /// Starts every job the planner allows now; `true` if one started or a hook ran.
    fn start_jobs(&mut self, ctx: &egui::Context, slice: &Slice) -> bool {
        let mut started_any = false;
        while slice.open(Instant::now()) {
            let lanes = &self.engine_view.lanes;
            let side_ok = |job: &Job| matches!(request_target(job), Some((Some(space), true)) if lanes.contains_key(&space));
            let Some(start) = self.runner.planner.next(side_ok) else {
                break;
            };
            started_any = true;
            match start {
                Start::Side(job) => {
                    let (Scope::Space(space), _) = job_scope(&job) else {
                        unreachable!("side jobs have a space")
                    };
                    let lane = self.engine_view.lanes[&space].clone();
                    let method = job_method(&job);
                    let task = Task::spawn(side_work(
                        lane,
                        job,
                        self.engine_view.connections.clone(),
                        self.engine_view.handoffs.clone(),
                    ))
                    .expect("allocate a task stack");
                    self.runner.side.push((
                        space,
                        Active {
                            task,
                            started: Instant::now(),
                            method,
                        },
                    ));
                }
                Start::Main(job) => {
                    let global = matches!(job_scope(&job).0, Scope::Global);
                    if global {
                        self.runner.capabilities.read = None;
                    }
                    // Spec 053 (H04): a handoff wait parks on the host instead of holding
                    // the main lane until the person returns control.
                    let job = match job {
                        Job::Socket(request, reply) => {
                            let parked = nautaz_runtime::park_socket_request(
                                &mut *self.engine.borrow_mut(),
                                request,
                                reply,
                                &mut self.runner.parked,
                            );
                            match parked {
                                Some((request, reply)) => Job::Socket(request, reply),
                                None => {
                                    self.runner.planner.finish_main();
                                    self.flush_free();
                                    continue;
                                }
                            }
                        }
                        other => other,
                    };
                    // Spec 018: `ui.session` presses run as a task like the button does.
                    let mut job = job;
                    if let Job::Stdin(line) = &job {
                        match self.ui_session_command(line, Instant::now()) {
                            Some(crate::session_ui::SessionHook::Reply(reply)) => {
                                print_reply(&reply);
                                self.runner.planner.finish_main();
                                self.flush_free();
                                continue;
                            }
                            Some(crate::session_ui::SessionHook::Run(query, id)) => {
                                job = Job::Ui(UiJob::Session {
                                    query,
                                    reply: Some(id),
                                });
                            }
                            None => {}
                        }
                    }
                    // Spec 019: `ui.artifacts` presses run as a task like the buttons do.
                    if let Job::Stdin(line) = &job {
                        match self.ui_artifacts_command(line, Instant::now()) {
                            Some(crate::artifacts_ui::ArtifactsHook::Reply(reply)) => {
                                print_reply(&reply);
                                self.runner.planner.finish_main();
                                self.flush_free();
                                continue;
                            }
                            Some(crate::artifacts_ui::ArtifactsHook::Run(request, id)) => {
                                job = Job::Ui(UiJob::Artifacts {
                                    request,
                                    reply: Some(id),
                                });
                            }
                            None => {}
                        }
                    }
                    // Spec 043-A: `ui.group` presses run as a task like the buttons do.
                    if let Job::Stdin(line) = &job {
                        match self.ui_group_command(line, Instant::now()) {
                            Some(crate::group_ui::GroupHook::Reply(reply)) => {
                                print_reply(&reply);
                                self.runner.planner.finish_main();
                                self.flush_free();
                                continue;
                            }
                            Some(crate::group_ui::GroupHook::Run(query, id)) => {
                                job = Job::Ui(UiJob::Group {
                                    query,
                                    reply: Some(id),
                                });
                            }
                            None => {}
                        }
                    }
                    // Spec 043: `ui.review` presses run as a task like the buttons do.
                    if let Job::Stdin(line) = &job {
                        match self.ui_review_command(line, Instant::now()) {
                            Some(crate::review_ui::ReviewHook::Reply(reply)) => {
                                print_reply(&reply);
                                self.runner.planner.finish_main();
                                self.flush_free();
                                continue;
                            }
                            Some(crate::review_ui::ReviewHook::Run(
                                space,
                                command,
                                purpose,
                                id,
                            )) => {
                                job = Job::Ui(UiJob::Review {
                                    space,
                                    command,
                                    purpose,
                                    reply: Some(id),
                                });
                            }
                            None => {}
                        }
                    }
                    // Spec 044-A: `ui.reportBrands` presses run as a task like the buttons do.
                    if let Job::Stdin(line) = &job {
                        match self.ui_report_brands_command(ctx, line, Instant::now()) {
                            Some(crate::report_brands_ui::BrandsHook::Reply(reply)) => {
                                print_reply(&reply);
                                self.runner.planner.finish_main();
                                self.flush_free();
                                continue;
                            }
                            Some(crate::report_brands_ui::BrandsHook::Run(query, id)) => {
                                job = Job::Ui(UiJob::Brands {
                                    query,
                                    reply: Some(id),
                                });
                            }
                            None => {}
                        }
                    }
                    // Spec 052: `ui.credentials` (vault work on its own thread; the policy
                    // toggle as a task like the menu does).
                    if let Job::Stdin(line) = &job {
                        match self.ui_credentials_command(ctx, line, Instant::now()) {
                            Some(crate::credentials_ui::CredentialsHook::Reply(reply)) => {
                                print_reply(&reply);
                                self.runner.planner.finish_main();
                                self.flush_free();
                                continue;
                            }
                            Some(crate::credentials_ui::CredentialsHook::Run(
                                command,
                                purpose,
                                reply,
                            )) => {
                                print_reply(&reply);
                                job = Job::Ui(UiJob::Supervision { command, purpose });
                            }
                            None => {}
                        }
                    }
                    // Spec 042-B: `ui.supervision` presses run as tasks like the buttons do.
                    if let Job::Stdin(line) = &job {
                        match self.ui_supervision_command(line, Instant::now()) {
                            Some(crate::supervision_ui::SupervisionHook::Reply(reply)) => {
                                print_reply(&reply);
                                self.runner.planner.finish_main();
                                self.flush_free();
                                continue;
                            }
                            Some(crate::supervision_ui::SupervisionHook::Run(
                                command,
                                purpose,
                                reply,
                            )) => {
                                print_reply(&reply);
                                job = Job::Ui(UiJob::Supervision { command, purpose });
                            }
                            None => {}
                        }
                    }
                    if let Job::Stdin(line) = &job {
                        // Desktop `ui.*` hooks run here, in order, with the engine free.
                        if let Some(reply) = self.stdin_hook(ctx, line) {
                            print_reply(&reply);
                            self.runner.planner.finish_main();
                            self.flush_free();
                            continue;
                        }
                        if serde_json::from_slice::<Request>(line)
                            .is_ok_and(|r| matches!(r.command, Command::Shutdown))
                        {
                            self.closing = true;
                        }
                    }
                    let now = Instant::now();
                    if self.runner.capabilities.due(now)
                        && let Ok(value) = self.engine.borrow_mut().execute(Command::Capabilities)
                    {
                        self.runner.capabilities = CapabilitiesView {
                            value,
                            // What a global command changes is read again after it.
                            read: (!global).then_some(now),
                        };
                    }
                    let method = job_method(&job);
                    let work = job_work(self.engine.clone(), job);
                    let task = Task::spawn(work).expect("allocate a command task stack");
                    self.runner.active = Some(Active {
                        task,
                        started: Instant::now(),
                        method,
                    });
                }
            }
        }
        started_any
    }

    /// With the engine free: record side-lane activity and refresh the UI's engine view
    /// (and the side lanes) so the next start decision sees the current state.
    pub(crate) fn flush_free(&mut self) {
        if let Ok(mut engine) = self.engine.try_borrow_mut() {
            for (space, method, source, tagged, result, duration) in self.runner.activity.drain(..)
            {
                match tagged {
                    Some((command, client)) => engine.record_external_tagged(
                        &space,
                        &command,
                        Some(&client),
                        &result,
                        duration,
                    ),
                    None => engine.record_external(&space, &method, source, &result, duration),
                }
            }
            // Spec 043-A: spaces the window closed on the engine leave their group.
            let live: Vec<String> = engine
                .inner()
                .surfaces()
                .iter()
                .map(|shared| shared.lock().unwrap().state().id.clone())
                .collect();
            engine.retain_group_spaces(&live);
            self.engine_view.refresh(&engine);
        }
    }

    /// The `ui.*` stdin hooks (desktop tests and demos; not protocol).
    fn stdin_hook(&mut self, ctx: &egui::Context, line: &[u8]) -> Option<Response> {
        let start = Instant::now();
        self.ui_layout_command(line, start)
            .or_else(|| self.ui_canopy_command(line, start))
            .or_else(|| self.ui_view_command(line, start))
            .or_else(|| self.ui_command(ctx, line, start))
            .or_else(|| self.ui_connect_command(ctx, line, start))
            .or_else(|| self.ui_engines_command(ctx, line, start))
            .or_else(|| self.ui_updates_command(ctx, line, start))
            .or_else(|| self.ui_projects_command(ctx, line, start))
            .or_else(|| self.ui_reports_command(ctx, line, start))
            .or_else(|| self.ui_glow_command(line, start))
            .or_else(|| self.ui_handoff_command(line, start))
    }

    fn finish_job(&mut self, ctx: &egui::Context, done: Done) {
        match done {
            Done::Socket { shutdown } => {
                if shutdown {
                    self.closing = true;
                }
            }
            Done::Stdin(reply) => print_reply(&reply),
            Done::Side {
                space,
                method,
                source,
                command,
                client,
                result,
                duration_ms,
                stdin_reply,
            } => {
                if let Some(reply) = stdin_reply {
                    print_reply(&reply);
                }
                let tagged = client.map(|client| (command, client));
                self.runner
                    .activity
                    .push((space, method, source, tagged, result, duration_ms));
            }
            Done::Ui(job, result, took_ms) => self.finish_ui_job(*job, result, took_ms),
        }
        ctx.request_repaint();
    }

    fn finish_ui_job(&mut self, job: UiJob, result: Result<Value, CommandError>, took_ms: f64) {
        match job {
            UiJob::Layout { .. } => {
                if let Err(error) = result {
                    eprintln!("nautaz desktop: layout: {}", error.message);
                }
            }
            UiJob::Canopy { space, .. } => {
                let locale = self.prefs.locale();
                if let Err(error) = self.canopy_outcome(&space, locale, result) {
                    eprintln!("nautaz desktop: canopy: {}", error.message);
                }
            }
            UiJob::Session { query, reply } => self.finish_session(query, reply, result, took_ms),
            UiJob::Supervision { purpose, .. } => self.finish_supervision(purpose, result),
            UiJob::Artifacts { request, reply } => {
                self.finish_artifacts(request, reply, result, took_ms)
            }
            UiJob::Group { query, reply } => self.finish_group(query, reply, result, took_ms),
            UiJob::Brands { query, reply } => self.finish_brands(query, reply, result, took_ms),
            UiJob::Review {
                space,
                purpose,
                reply,
                ..
            } => self.finish_review(space, purpose, reply, result, took_ms),
            UiJob::Observe {
                kind, space, stamp, ..
            } => self.finish_observe(kind, &space, stamp, took_ms, result),
        }
    }

    /// While closing: cancel running waits once, close the spaces when the engine is free.
    pub(crate) fn close_when_free(&mut self) {
        if self.runner.running() {
            if !self.runner.close_cancel_sent {
                self.runner.close_cancel_sent = true;
                let _ = nautaz_runtime::cancel::cancel_result(
                    &self.runner.cancel,
                    None,
                    Some("window closing".into()),
                );
            }
            return;
        }
        if !self.runner.planner.closing() {
            // Queued socket clients get an error when the listener stops.
            drop(self.runner.planner.close());
        }
        // Spec 053: parked handoff waits are answered (cancelled) before the window closes.
        if !self.runner.parked.is_empty() {
            nautaz_runtime::drop_parked_requests(
                &mut *self.engine.borrow_mut(),
                &mut self.runner.parked,
            );
        }
    }

    /// Spec 053 (H04): answers the parked handoff waits that are ready (engine free).
    pub(crate) fn poll_parked(&mut self, ctx: &egui::Context) {
        if self.runner.parked.is_empty() {
            return;
        }
        if let Ok(mut engine) = self.engine.try_borrow_mut() {
            nautaz_runtime::poll_parked_requests(&mut *engine, &mut self.runner.parked);
        }
        if !self.runner.parked.is_empty() {
            repaint_after(ctx, Duration::from_millis(50));
        }
    }
}

impl Viewer {
    /// Spec 016: drawn spaces paint at `NAUTAZ_WINDOW_FPS`, the rest at the engine default.
    /// Applied when the engine is free (a running task delays it to a later frame).
    pub(crate) fn apply_frame_rates(&mut self) {
        let Ok(engine) = self.engine.try_borrow() else {
            return;
        };
        let now = Instant::now();
        let mut live = std::collections::HashSet::new();
        for shared in &self.engine_view.surfaces {
            let id = shared.lock().unwrap().state().id.clone();
            let desired = crate::frame_rate::desired_rate(
                self.drawn.get(&id).copied(),
                now,
                self.window_fps,
                nautaz_runtime::window::DEFAULT_FRAME_RATE,
            );
            if self.frame_rates.get(&id) != Some(&desired)
                && engine.inner().set_frame_rate(&id, desired)
            {
                self.frame_rates.insert(id.clone(), desired);
            }
            live.insert(id);
        }
        self.drawn.retain(|id, _| live.contains(id));
        self.frame_rates.retain(|id, _| live.contains(id));
    }
}

fn print_reply(reply: &Response) {
    if let Ok(line) = serde_json::to_string(reply) {
        println!("{line}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn request(client: Value) -> Request {
        serde_json::from_value(json!({"id":"1","client":client,"method":"capabilities"})).unwrap()
    }

    #[test]
    fn c20_capabilities_are_answered_while_a_command_waits() {
        let now = Instant::now();
        let mut view = CapabilitiesView::default();
        let tag = json!({"id":"s1","kind":"mcp","name":"claude-code"});
        assert!(view.due(now));
        assert!(view.answer(&request(tag.clone()), None).is_none());
        view.value = json!({"product":"Nautaz"});
        view.read = Some(now);
        assert!(!view.due(now));
        assert!(view.due(now + CapabilitiesView::MAX_AGE));

        let registry = Arc::new(Mutex::new(ConnectionRegistry::default()));
        let reply = view.answer(&request(tag.clone()), Some(&registry)).unwrap();
        assert_eq!(reply.result.unwrap()["product"], "Nautaz");
        // The same admission as the host: a revoked connection gets nothing.
        registry
            .lock()
            .unwrap()
            .set_state("s1", "revoke", 1)
            .unwrap();
        let reply = view.answer(&request(tag), Some(&registry)).unwrap();
        assert_eq!(reply.error.unwrap()["code"], "CONNECTION_REVOKED");
    }
}
