//! A space whose engine runs in its own process (spec 056, M16). Everything a command means
//! is decided here with the same pure code and page scripts as Chromium; the executor only
//! navigates, evaluates, sends input and paints.
//!
//! One thread per space owns the process and runs its commands in order, so a slow or hung
//! engine never holds the host or another space. A crash ends this space only: nothing is
//! started again or sent twice.

use crate::cancel::{CancelRegistry, CancelToken};
use crate::executor::{Executor, ExecutorObserver, Launch, Reply, Stop};
use crate::spaces::SpaceState;
use crate::visual::{VisualEnvironment, VisualPage, expect_visual, write_capture_png};
use crate::window::PageSurface;
use nautaz_protocol::{
    Assertion, CLICK_PROBE_BODY, CONTENT_HELPERS, CaptureClip, CaptureImage, CaptureMode, Command,
    CommandError, DEFAULT_POLL_MS, ENGINE_WORKER_EXITED, ENGINE_WORKER_TIMEOUT, EXPECT_PROBE_BODY,
    EngineIdentity, EngineSource, ExecutorEvent, ExecutorOp, ExecutorRequest, ExpectObservation,
    ExpectOutcome, ExpectQuery, FIND_PROBE_BODY, FIND_SCAN_CAP, FOCUS_PROBE_BODY, FOCUS_REF_BODY,
    FaviconState, FindElementsQuery, FindMatch, Frame, KeyModifiers, Locator, LocatorStrategy,
    MAX_CONTENT_SOURCE_CHARS, MaskArea, MouseButton, Phase, PixelRect, ProbeScript,
    RESOLVE_REF_BODY, RefRange, SecretValues, SslFacts, TEXT_PROBE_BODY, TextBlock, TextQuery,
    Viewport, WaitCondition, build_find_result, build_text_result, check_ref_hit,
    choose_locator_target, compare, expect_failure, expect_success, find_probe_options,
    locator_candidates, mask_in_image, near_locator, parse_click_probe, parse_find_probe,
    parse_focus_probe, probe_error, probe_expression, probe_matched, redact_display_url, ref_check,
    screenshot_mode, unix_time_ms, wait_probe_body,
};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

const NAVIGATE_TIMEOUT: Duration = Duration::from_secs(30);
const CALL_TIMEOUT: Duration = Duration::from_secs(10);
/// Commands waiting in one space before new ones are refused.
const QUEUE: usize = 32;
const NEAR_RULE: &str = "name contains the text, case-insensitive; pass exact:false to match them";

/// What the window and `status` read of the space.
pub struct WorkerSurface {
    pub state: SpaceState,
    /// The last capture, not a live picture.
    pub frame: Frame,
    favicon: FaviconState,
    pub identity: EngineIdentity,
    pub source: EngineSource,
    refs: RefRange,
    /// Documents seen, to date the answers of the page.
    document: u64,
    /// The executor greeted: the space exists for the clients.
    pub open: bool,
    /// Why there is no engine behind the space any more.
    pub lost: Option<String>,
}

impl PageSurface for WorkerSurface {
    fn state(&self) -> &SpaceState {
        &self.state
    }
    fn frame(&self) -> &Frame {
        &self.frame
    }
    fn favicon(&self) -> &FaviconState {
        &self.favicon
    }
    fn security(&self) -> Option<&SslFacts> {
        None
    }
    fn recording(&self) -> bool {
        false
    }
    fn engine(&self) -> Option<&EngineIdentity> {
        Some(&self.identity)
    }
    fn live(&self) -> bool {
        false
    }
}

pub type SharedWorker = Arc<Mutex<WorkerSurface>>;
pub type Answer = mpsc::Receiver<Result<Value, CommandError>>;

struct Job {
    command: Command,
    token: CancelToken,
    answer: mpsc::SyncSender<Result<Value, CommandError>>,
}

/// The host's side of the space.
pub struct Worker {
    pub id: String,
    pub shared: SharedWorker,
    jobs: Option<mpsc::SyncSender<Job>>,
    cancel: Arc<CancelRegistry>,
    closing: Arc<AtomicBool>,
    thread: std::thread::JoinHandle<()>,
}

/// Spaces of this process so far: each numbers its refs from its own base.
static SPACES: AtomicU64 = AtomicU64::new(1);

impl Worker {
    /// Starts the engine in the background; the answer is the one of `space.create`.
    pub fn open(
        launch: Launch,
        identity: EngineIdentity,
        source: EngineSource,
        viewport: Viewport,
        cancel: Arc<CancelRegistry>,
    ) -> Result<(Self, Answer), CommandError> {
        let state = SpaceState::new(viewport);
        let id = state.id.clone();
        let shared = Arc::new(Mutex::new(WorkerSurface {
            state,
            frame: Frame::default(),
            favicon: FaviconState::default(),
            identity,
            source,
            refs: RefRange::new(SPACES.fetch_add(1, Ordering::Relaxed)),
            document: 0,
            open: false,
            lost: None,
        }));
        let closing = Arc::new(AtomicBool::new(false));
        let (jobs, queue) = mpsc::sync_channel(QUEUE);
        let (opened, answer) = mpsc::sync_channel(1);
        let space = Space {
            id: id.clone(),
            shared: shared.clone(),
            cancel: cancel.clone(),
            closing: closing.clone(),
        };
        // A `cancel` of everything also stops an engine that is starting.
        let token = cancel.capture(Some(&id));
        let thread = std::thread::Builder::new()
            .name("nautaz-worker".into())
            .spawn(move || run(space, launch, token, queue, opened))
            .map_err(|error| {
                CommandError::new("ENGINE_START_FAILED", format!("no thread: {error}"))
            })?;
        Ok((
            Self {
                id,
                shared,
                jobs: Some(jobs),
                cancel,
                closing,
                thread,
            },
            answer,
        ))
    }

    /// Queues an already admitted command.
    pub fn post(&self, command: Command) -> Result<Answer, CommandError> {
        let (sender, answer) = mpsc::sync_channel(1);
        let job = Job {
            command,
            token: self.cancel.capture(Some(&self.id)),
            answer: sender,
        };
        let queue = self.jobs.as_ref().ok_or("Unknown space")?;
        match queue.try_send(job) {
            Ok(()) => Ok(answer),
            Err(mpsc::TrySendError::Full(_)) => Err(CommandError::new(
                "ENGINE_WORKER_BUSY",
                format!("{QUEUE} commands are already waiting for this space"),
            )),
            Err(mpsc::TrySendError::Disconnected(_)) => Err(CommandError::new(
                ENGINE_WORKER_EXITED,
                "the engine process of this space ended",
            )),
        }
    }

    /// Ends the process in the background; see [`Self::finished`].
    pub fn close(&mut self) {
        let mut surface = self.shared.lock().unwrap();
        surface.state.phase = Phase::Closing;
        surface.state.secrets.clear();
        self.closing.store(true, Ordering::Relaxed);
        self.jobs = None;
    }

    /// The process is gone and its thread too.
    pub fn finished(&self) -> bool {
        self.thread.is_finished()
    }
}

/// What the space's thread and its stream reader share.
#[derive(Clone)]
struct Space {
    id: String,
    shared: SharedWorker,
    cancel: Arc<CancelRegistry>,
    closing: Arc<AtomicBool>,
}

impl Space {
    fn stop(&self, token: CancelToken) -> Option<Stop> {
        if self.closing.load(Ordering::Relaxed) {
            Some(Stop::Closing)
        } else if self.cancel.is_cancelled(Some(&self.id), token) {
            Some(Stop::Cancelled)
        } else {
            None
        }
    }
}

impl ExecutorObserver for Space {
    fn event(&mut self, event: ExecutorEvent) {
        let mut surface = self.shared.lock().unwrap();
        if matches!(surface.state.phase, Phase::Closing) {
            return;
        }
        match event {
            ExecutorEvent::Started { url } => {
                surface.state.mark_navigation_requested();
                surface.state.observe_navigation_start(&url);
            }
            ExecutorEvent::Committed { url } => {
                surface.document += 1;
                surface.refs.new_document();
                surface.state.observe_address_change(&url);
            }
            ExecutorEvent::AddressChanged { url } => surface.state.observe_address_change(&url),
            ExecutorEvent::Title { title } => surface.state.observe_title(&title),
            ExecutorEvent::Loaded { url } => surface.state.observe_load_end(&url),
            ExecutorEvent::Failed { url, error } => {
                surface.state.observe_load_failure(&url, &error);
            }
            ExecutorEvent::Crashed { reason } => {
                surface.document += 1;
                surface.refs.new_document();
                surface.state.observe_renderer_terminated(&reason);
            }
        }
    }

    fn document(&self) -> u64 {
        self.shared.lock().unwrap().document
    }

    fn gone(&mut self, reason: &str) {
        let mut surface = self.shared.lock().unwrap();
        surface.lost = Some(reason.to_owned());
        if !matches!(surface.state.phase, Phase::Closing) {
            surface
                .state
                .observe_renderer_terminated(&format!("{ENGINE_WORKER_EXITED}: {reason}"));
        }
    }
}

fn run(
    space: Space,
    launch: Launch,
    token: CancelToken,
    queue: mpsc::Receiver<Job>,
    opened: mpsc::SyncSender<Result<Value, CommandError>>,
) {
    let viewport = space.shared.lock().unwrap().state.viewport.clone();
    let started = Executor::start(
        launch,
        (viewport.width, viewport.height),
        Box::new(space.clone()),
        &|| space.stop(token),
    );
    let executor = match started {
        Ok(executor) => executor,
        Err(error) => {
            space.shared.lock().unwrap().lost = Some(error.message.clone());
            let _ = opened.send(Err(error));
            return;
        }
    };
    let operations = executor.greeting().operations.clone();
    {
        let mut surface = space.shared.lock().unwrap();
        surface.open = true;
    }
    let _ = opened.send(Ok(json!({"space": space.id})));
    let mut page = Page {
        space,
        executor: Some(executor),
        operations,
        token,
    };
    loop {
        match queue.recv_timeout(Duration::from_millis(250)) {
            Ok(job) => {
                page.token = job.token;
                let result = page.execute(job.command);
                let _ = job.answer.send(page.scrub(result));
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
        // Dropping it reaps the process and kills what it left behind.
        if page.executor.as_ref().is_some_and(Executor::is_gone) {
            page.executor = None;
        }
    }
    if let Some(executor) = page.executor.take() {
        executor.shutdown();
    }
}

/// The page as the space's thread works with it.
struct Page {
    space: Space,
    executor: Option<Executor>,
    operations: Vec<ExecutorOp>,
    token: CancelToken,
}

type Target = (i32, i32, Value, Option<Value>);

impl Page {
    fn with<T>(&self, read: impl FnOnce(&mut WorkerSurface) -> T) -> T {
        read(&mut self.space.shared.lock().unwrap())
    }

    fn scrub(&self, result: Result<Value, CommandError>) -> Result<Value, CommandError> {
        let secrets = self.with(|surface| surface.state.secrets.clone());
        scrub_result(&secrets, result)
    }

    /// Cancelled, closing, or no page behind the space.
    fn check(&self, at: &str) -> Result<(), CommandError> {
        self.check_engine(at)?;
        match self.with(|surface| surface.state.renderer_crashed()) {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    /// Cancelled, closing, or no engine behind the space.
    fn check_engine(&self, at: &str) -> Result<(), CommandError> {
        if self.space.stop(self.token).is_some() {
            return Err(
                CommandError::new("CANCELLED", "operation cancelled").with_details(json!({
                    "cancelledAt": at,
                    "effectsMayHaveApplied": false,
                    "space": self.space.id,
                    "generation": self.space.cancel.current_generation(Some(&self.space.id)),
                })),
            );
        }
        self.with(|surface| match &surface.lost {
            Some(reason) => Err(CommandError::new(
                ENGINE_WORKER_EXITED,
                format!(
                    "the engine process of this space ended: {reason}; close the space and open another one"
                ),
            )
            .with_details(json!({"effectsMayHaveApplied": false, "spaceLost": true}))),
            None => Ok(()),
        })
    }

    fn call(&mut self, op: ExecutorRequest, timeout: Duration) -> Result<Reply, CommandError> {
        let (space, token) = (self.space.clone(), self.token);
        let Some(executor) = self.executor.as_mut() else {
            return Err(self.check("engine").err().unwrap_or_else(|| {
                CommandError::new(ENGINE_WORKER_EXITED, "the engine process ended")
            }));
        };
        executor.call(op, timeout, &|| space.stop(token))
    }

    /// Runs one of the shared page scripts and keeps the refs it issued within this space.
    fn probe(
        &mut self,
        script: ProbeScript,
        body: &str,
        mut args: Value,
        timeout: Duration,
    ) -> Result<Value, CommandError> {
        let floor = self.with(|surface| surface.refs.floor());
        args["refFloor"] = json!(floor);
        let reply = self
            .call(
                ExecutorRequest::Probe {
                    script,
                    args,
                    expression: probe_expression(body, floor),
                },
                timeout,
            )
            .map_err(|error| match error.code.as_str() {
                // The page was replaced or refused the script: like a probe that failed.
                "ENGINE_WORKER_ERROR" => CommandError::probe_failed(error.message),
                _ => error,
            })?;
        let text = reply
            .result
            .as_str()
            .ok_or_else(|| CommandError::probe_failed("the engine returned no text"))?;
        let mut value: Value = serde_json::from_str(text)
            .map_err(|error| CommandError::probe_failed(format!("invalid probe JSON: {error}")))?;
        if let Some(next) = value
            .as_object_mut()
            .and_then(|object| object.remove("__refNext"))
            .and_then(|next| next.as_u64())
        {
            let possible = self.with(|surface| {
                let gone = surface.document != reply.document;
                surface.refs.observe_next(next, gone)
            });
            if !possible {
                return Err(CommandError::probe_failed("impossible refs from the page"));
            }
        }
        match probe_error(&value) {
            Some(error) => Err(error),
            None => Ok(value),
        }
    }

    fn execute(&mut self, command: Command) -> Result<Value, CommandError> {
        // A new page brings a crashed one back.
        match &command {
            Command::Navigate { .. } => self.check_engine("start")?,
            _ => self.check("start")?,
        }
        for operation in nautaz_protocol::check_engine_command(
            self.with(|surface| surface.identity.name),
            &command,
        )? {
            if !self.operations.contains(operation) {
                return Err(nautaz_protocol::capability_unsupported(
                    self.with(|surface| surface.identity.name),
                    &format!("{operation:?}").to_lowercase(),
                ));
            }
        }
        if command.requires_lease() {
            self.with(|surface| {
                surface
                    .state
                    .check_lease(command.lease_token(), unix_time_ms())
            })?;
        }
        match command {
            Command::Navigate { url, .. } => {
                self.with(|surface| surface.state.begin_navigation(url.clone()));
                match self.call(
                    ExecutorRequest::Navigate { url: url.clone() },
                    NAVIGATE_TIMEOUT,
                ) {
                    Ok(_) => Ok(json!({"accepted": true, "requestedUrl": url})),
                    Err(error) => {
                        self.with(|surface| {
                            if surface.lost.is_none() && surface.state.phase == Phase::Loading {
                                surface.state.observe_load_failure(&url, &error.message);
                            }
                        });
                        Err(error)
                    }
                }
            }
            Command::Resize { viewport, .. } => {
                self.call(
                    ExecutorRequest::Resize {
                        width: viewport.width,
                        height: viewport.height,
                    },
                    CALL_TIMEOUT,
                )?;
                self.with(|surface| surface.state.viewport = viewport);
                Ok(json!({"accepted": true}))
            }
            Command::Click {
                x,
                y,
                reference,
                revision,
                button,
                click_count,
                modifiers,
                locator,
                ..
            } => {
                let reference = match locator {
                    Some(locator) => Some(self.locate(&locator)?),
                    None => reference,
                };
                let target = match reference {
                    Some(reference) => self.resolve(&reference, revision)?,
                    None => self.hit(x, y)?,
                };
                self.click(target, button, click_count, modifiers)
            }
            Command::Type {
                text,
                reference,
                revision,
                ..
            } => self.write(Some(&text), false, reference.as_deref(), revision),
            Command::Fill {
                text,
                reference,
                revision,
                ..
            } => self.write(
                Some(text.as_deref().unwrap_or_default()),
                true,
                reference.as_deref(),
                revision,
            ),
            Command::Clear {
                reference,
                revision,
                ..
            } => self.write(None, true, reference.as_deref(), revision),
            Command::Press { key, .. } => {
                nautaz_protocol::KeyChord::parse(&key)?;
                let before = self.focus().ok().flatten();
                self.key(&key)?;
                let after = self.focus().ok().flatten();
                Ok(json!({"accepted": true, "focus": {"before": before, "after": after}}))
            }
            Command::Find(query) => self.find(&query),
            Command::Text(query) => self.text(&query),
            Command::Wait {
                condition,
                timeout_ms,
                poll_ms,
                ..
            } => self.wait(
                &condition,
                Duration::from_millis(timeout_ms),
                Duration::from_millis(poll_ms.unwrap_or(DEFAULT_POLL_MS)),
            ),
            Command::Expect(query) => match query.assertion {
                Assertion::Screenshot { .. } => expect_visual(
                    &mut Visual {
                        page: self,
                        query: &query,
                    },
                    &query,
                ),
                _ => self.expect(&query),
            },
            Command::Screenshot {
                mode,
                clip,
                min_generation,
                ..
            } => self.screenshot(mode, clip.as_ref(), min_generation),
            // `check_engine_command` lets nothing else through.
            _ => Err(CommandError::new(
                nautaz_protocol::ENGINE_CAPABILITY_UNSUPPORTED,
                "not available in this engine",
            )),
        }
    }

    // ---- elements -------------------------------------------------------------------------

    fn scan(&mut self, locator: &Locator) -> Result<(Vec<FindMatch>, bool, u64), CommandError> {
        let options = find_probe_options(locator, FIND_SCAN_CAP, true)?;
        let body = FIND_PROBE_BODY.replace("__OPTIONS__", &options.to_string());
        let value = self.probe(ProbeScript::Find, &body, options, CALL_TIMEOUT)?;
        parse_find_probe(&value)
    }

    fn find(&mut self, query: &FindElementsQuery) -> Result<Value, CommandError> {
        query.validate()?;
        let (matches, truncated, revision) = self.scan(&query.locator)?;
        let mut result = build_find_result(matches, query, truncated);
        result["revision"] = json!(revision);
        result["navigationId"] = json!(self.with(|surface| surface.state.navigation_id));
        if result["total"] == json!(0)
            && let Some(near) = near_locator(&query.locator)
            && let Ok((mut found, _, _)) = self.scan(&near)
        {
            found.retain(|found| query.include_hidden || found.visible);
            if !found.is_empty() {
                result["near"] = locator_candidates(&found);
                result["nearRule"] = json!(NEAR_RULE);
            }
        }
        Ok(result)
    }

    /// The ref of the one visible element `locator` matches.
    fn locate(&mut self, locator: &Locator) -> Result<String, CommandError> {
        let (matches, _, _) = self.scan(locator)?;
        let error = match choose_locator_target(matches, locator) {
            Ok(found) => return Ok(found.reference),
            Err(error) => error,
        };
        if error.code == "ELEMENT_NOT_FOUND"
            && let Some(near) = near_locator(locator)
            && let Ok((mut found, _, _)) = self.scan(&near)
        {
            found.retain(|found| found.visible);
            if !found.is_empty() {
                return Err(error.with_details(json!({
                    "near": locator_candidates(&found),
                    "nearRule": NEAR_RULE,
                })));
            }
        }
        Err(error)
    }

    /// The JS literals of a ref that belongs to the current document of this space.
    fn reference(
        &self,
        body: &str,
        reference: &str,
        revision: Option<u64>,
    ) -> Result<(String, Value), CommandError> {
        self.with(|surface| surface.refs.check(reference))?;
        let expect = ref_check(reference, revision, None)?.js_literal();
        let body = body
            .replace("__REF__", &json!(reference).to_string())
            .replace("__EXPECT__", &expect)
            .replace("__REVISION__", "ensureRegistry().revision");
        Ok((body, json!({"ref": reference, "revision": revision})))
    }

    fn resolve(&mut self, reference: &str, revision: Option<u64>) -> Result<Target, CommandError> {
        let (body, args) = self.reference(RESOLVE_REF_BODY, reference, revision)?;
        let point = |value: &Value| {
            let axis = |name: &str| {
                value["point"][name]
                    .as_i64()
                    .and_then(|at| i32::try_from(at).ok())
                    .ok_or_else(|| CommandError::probe_failed("ref probe missing point"))
            };
            Ok::<_, CommandError>((axis("x")?, axis("y")?))
        };
        let mut value = self.probe(ProbeScript::ResolveRef, &body, args.clone(), CALL_TIMEOUT)?;
        let scrolled = value["scrolledIntoView"] == true;
        let mut settled = !scrolled;
        // After a scroll the point must hold before it is clicked.
        for _ in 0..if scrolled { 10 } else { 0 } {
            std::thread::sleep(Duration::from_millis(50));
            let again = self.probe(ProbeScript::ResolveRef, &body, args.clone(), CALL_TIMEOUT)?;
            settled = point(&again)? == point(&value)?;
            value = again;
            if settled {
                break;
            }
        }
        let (target, focus) = parse_click_probe(&value)?;
        let mut target = target.ok_or_else(|| {
            CommandError::new("NO_TARGET", format!("ref {reference} is not actionable"))
        })?;
        if scrolled {
            target["scrolledIntoView"] = json!(true);
            target["scrollSettled"] = json!(settled);
        }
        if value["fragments"].as_u64().is_some_and(|count| count > 1) {
            target["fragment"] = json!({"index": value["fragment"], "count": value["fragments"]});
        }
        value["target"] = target.clone();
        check_ref_hit(reference, &value)?;
        let (x, y) = point(&value)?;
        self.with(|surface| surface.state.point(x, y))?;
        Ok((x, y, target, focus))
    }

    fn hit(&mut self, x: Option<i32>, y: Option<i32>) -> Result<Target, CommandError> {
        let (x, y) = x
            .zip(y)
            .ok_or_else(|| CommandError::invalid_argument("x and y are required"))?;
        self.with(|surface| surface.state.point(x, y))?;
        let body = CLICK_PROBE_BODY
            .replace("__X__", &x.to_string())
            .replace("__Y__", &y.to_string());
        let args = json!({"x": x, "y": y});
        let value = self.probe(ProbeScript::ClickPoint, &body, args, CALL_TIMEOUT)?;
        let (target, focus) = parse_click_probe(&value)?;
        let target = target.ok_or_else(|| CommandError::no_target(x, y))?;
        Ok((x, y, target, focus))
    }

    fn focus(&mut self) -> Result<Option<Value>, CommandError> {
        let value = self.probe(
            ProbeScript::Focus,
            FOCUS_PROBE_BODY,
            json!({}),
            CALL_TIMEOUT,
        )?;
        parse_focus_probe(&value)
    }

    // ---- input ----------------------------------------------------------------------------

    fn click(
        &mut self,
        (x, y, target, before): Target,
        button: MouseButton,
        click_count: u32,
        modifiers: KeyModifiers,
    ) -> Result<Value, CommandError> {
        self.call(
            ExecutorRequest::Click {
                x,
                y,
                button,
                click_count,
                modifiers,
            },
            CALL_TIMEOUT,
        )?;
        self.with(|surface| {
            surface.state.cursor = Some((x, y));
            surface.state.pointer = Some((x, y));
        });
        // The click may have replaced the document: then there is no focus to read.
        let after = self.focus().ok().flatten();
        Ok(json!({
            "accepted": true,
            "point": {"x": x, "y": y},
            "button": button,
            "clickCount": click_count,
            "target": target,
            "focus": {"before": before, "after": after},
        }))
    }

    fn key(&mut self, key: &str) -> Result<(), CommandError> {
        let key = key.to_owned();
        self.call(ExecutorRequest::Key { key }, CALL_TIMEOUT)
            .map(drop)
    }

    /// `type` (`replace:false`), `fill` and `clear` (`text:None`).
    fn write(
        &mut self,
        text: Option<&str>,
        replace: bool,
        reference: Option<&str>,
        revision: Option<u64>,
    ) -> Result<Value, CommandError> {
        let editable = |node: &Value| node["editable"] == true;
        let target = match reference {
            Some(reference) => {
                let (body, args) = self.reference(FOCUS_REF_BODY, reference, revision)?;
                let value = self.probe(ProbeScript::FocusRef, &body, args, CALL_TIMEOUT)?;
                let (target, focus) = parse_click_probe(&value)?;
                let focus = focus.filter(editable).ok_or_else(CommandError::no_focus)?;
                target.unwrap_or(focus)
            }
            None => self
                .focus()?
                .filter(editable)
                .ok_or_else(CommandError::no_focus)?,
        };
        // Before a key is sent, so what the page echoes is already redacted.
        if let Some(text) = text
            && target["sensitive"] == true
        {
            self.with(|surface| surface.state.secrets.remember(text));
        }
        if replace {
            self.key("Ctrl+A")?;
        }
        match text.filter(|text| !text.is_empty()) {
            Some(text) => {
                let text = text.to_owned();
                // Some engines press real keys, one after the other.
                let typing = Duration::from_millis(text.chars().count() as u64);
                self.call(ExecutorRequest::Text { text }, CALL_TIMEOUT + typing)?;
            }
            None if replace => self.key("Backspace")?,
            None => {}
        }
        let after = self.focus().ok().flatten();
        Ok(json!({
            "accepted": true,
            "target": target,
            "focus": {"before": target, "after": after},
        }))
    }

    // ---- reading --------------------------------------------------------------------------

    fn text(&mut self, query: &TextQuery) -> Result<Value, CommandError> {
        query.validate()?;
        let expect = match &query.reference {
            Some(reference) => {
                self.with(|surface| surface.refs.check(reference))?;
                serde_json::from_str(&ref_check(reference, query.revision, None)?.js_literal())
                    .unwrap_or(Value::Null)
            }
            None => Value::Null,
        };
        let options = json!({
            "scope": query.scope.as_deref().unwrap_or("body"),
            "ref": query.reference,
            "expect": expect,
            "exclude": query.exclude,
            "includeHidden": query.include_hidden,
            "frames": query.frames,
            "links": query.links,
            "maxSource": MAX_CONTENT_SOURCE_CHARS,
        });
        let body = format!("{CONTENT_HELPERS}{TEXT_PROBE_BODY}")
            .replace("__OPTIONS__", &options.to_string());
        let value = self.probe(ProbeScript::Text, &body, options, CALL_TIMEOUT)?;
        let blocks: Vec<TextBlock> = serde_json::from_value(value["blocks"].clone())
            .map_err(|error| CommandError::probe_failed(format!("invalid text blocks: {error}")))?;
        let (secrets, navigation) =
            self.with(|surface| (surface.state.secrets.clone(), surface.state.navigation_id));
        let truncated = value["sourceTruncated"].as_bool().unwrap_or(false);
        let mut result = build_text_result(&blocks, query, &secrets, truncated)?;
        result["navigationId"] = json!(navigation);
        result["revision"] = value["revision"].clone();
        Ok(result)
    }

    fn matches(&mut self, condition: &WaitCondition) -> Result<bool, CommandError> {
        match condition {
            WaitCondition::Load => Ok(self.with(|surface| surface.state.phase == Phase::Loaded)),
            WaitCondition::Url { .. } => {
                Ok(self.with(|surface| condition.url_matches(&surface.state.url)))
            }
            WaitCondition::All { conditions } => {
                for condition in conditions {
                    self.check("wait")?;
                    if !self.matches(condition)? {
                        return Ok(false);
                    }
                }
                Ok(true)
            }
            WaitCondition::DomReady
                if self.with(|surface| {
                    matches!(surface.state.phase, Phase::Loading | Phase::Failed)
                }) =>
            {
                Ok(false)
            }
            _ => {
                let body = wait_probe_body(condition)
                    .ok_or_else(|| CommandError::unsupported_condition("unsupported condition"))?;
                let args = serde_json::to_value(condition).unwrap_or_default();
                let value = self.probe(ProbeScript::Wait, &body, args, CALL_TIMEOUT)?;
                probe_matched(&value)
            }
        }
    }

    fn wait(
        &mut self,
        condition: &WaitCondition,
        timeout: Duration,
        poll: Duration,
    ) -> Result<Value, CommandError> {
        let started = Instant::now();
        let poll = poll.max(Duration::from_millis(10));
        let mut last = None;
        loop {
            self.check("wait")?;
            match self.matches(condition) {
                Ok(true) => {
                    return Ok(self.with(|surface| {
                        json!({
                            "matched": true,
                            "kind": condition.kind_name(),
                            "elapsedMs": started.elapsed().as_millis() as u64,
                            "navigationId": surface.state.navigation_id,
                            "url": redact_display_url(&surface.state.url),
                            "title": surface.state.title,
                        })
                    }));
                }
                Ok(false) => {}
                Err(error) if self.retryable(&error) => last = Some(error.message),
                Err(error) => return Err(error),
            }
            let elapsed = started.elapsed();
            if elapsed >= timeout {
                let mut error = CommandError::wait_timeout(
                    elapsed.as_millis() as u64,
                    timeout.as_millis() as u64,
                );
                if let Some(last) = last {
                    error.message.push_str(&format!("; last probe: {last}"));
                }
                return Err(error);
            }
            self.pause(poll.min(timeout.saturating_sub(elapsed)));
        }
    }

    /// A look at the page that failed without losing the engine: look again.
    fn retryable(&self, error: &CommandError) -> bool {
        error.code == "PROBE_FAILED"
            || error.code == ENGINE_WORKER_TIMEOUT && self.with(|surface| surface.lost.is_none())
    }

    /// Sleeps in short steps so a cancel is noticed.
    fn pause(&self, duration: Duration) {
        let started = Instant::now();
        while self.space.stop(self.token).is_none() {
            let left = duration.saturating_sub(started.elapsed());
            if left.is_zero() {
                break;
            }
            std::thread::sleep(left.min(Duration::from_millis(25)));
        }
    }

    // ---- expect and captures --------------------------------------------------------------

    fn observe(&mut self, query: &ExpectQuery) -> Result<ExpectObservation, CommandError> {
        let mut observation = self.with(|surface| ExpectObservation {
            url: surface.state.url.clone(),
            title: surface.state.title.clone(),
            ..Default::default()
        });
        let Some(mut options) = query.probe_options() else {
            return Ok(observation);
        };
        options["ref"] = Value::Null;
        options["expect"] = Value::Null;
        if let Some(Ok(LocatorStrategy::Ref {
            reference,
            revision,
        })) = query.locator().map(Locator::strategy)
        {
            match self.with(|surface| surface.refs.check(reference)) {
                Ok(()) => {}
                // Identity mode: a gone element is simply no match.
                Err(error) if error.code == "STALE_REFERENCE" && revision.is_none() => {
                    return Ok(observation);
                }
                Err(error) => return Err(error),
            }
            options["ref"] = json!(reference);
            options["expect"] =
                serde_json::from_str(&ref_check(reference, revision, None)?.js_literal())
                    .unwrap_or(Value::Null);
        }
        let body = format!("{CONTENT_HELPERS}{EXPECT_PROBE_BODY}")
            .replace("__OPTIONS__", &options.to_string());
        let value = self.probe(ProbeScript::Expect, &body, options, CALL_TIMEOUT)?;
        let elements = |key: &str| match &value[key] {
            Value::Null => Ok(Vec::new()),
            list => serde_json::from_value(list.clone()).map_err(|error| {
                CommandError::probe_failed(format!("invalid expect probe {key}: {error}"))
            }),
        };
        observation.page_text = value["pageText"].as_str().map(str::to_owned);
        observation.page_text_truncated = value["pageTextTruncated"].as_bool().unwrap_or(false);
        observation.total = value["total"].as_u64().unwrap_or(0).min(u32::MAX as u64) as u32;
        observation.matches = elements("matches")?;
        observation.near = elements("near")?;
        Ok(observation)
    }

    fn expect(&mut self, query: &ExpectQuery) -> Result<Value, CommandError> {
        let started = Instant::now();
        let timeout = Duration::from_millis(query.timeout_ms());
        let poll = Duration::from_millis(query.effective_poll_ms());
        let elapsed_ms = || started.elapsed().as_millis() as u64;
        let mut attempts = 0u32;
        let mut last: Option<ExpectOutcome> = None;
        let mut last_probe: Option<String> = None;
        loop {
            self.check("expect")?;
            attempts += 1;
            match self.observe(query) {
                Ok(observation) => {
                    let outcome = compare(query, &observation);
                    if outcome.passed {
                        let navigation = self.with(|surface| surface.state.navigation_id);
                        return Ok(expect_success(
                            query,
                            &outcome,
                            attempts,
                            elapsed_ms(),
                            navigation,
                        ));
                    }
                    last = Some(outcome);
                }
                Err(error) if self.retryable(&error) => last_probe = Some(error.message),
                Err(error) => return Err(error),
            }
            let elapsed = started.elapsed();
            if elapsed >= timeout {
                let navigation = self.with(|surface| surface.state.navigation_id);
                return Err(match last {
                    Some(outcome) => expect_failure(
                        query,
                        &outcome,
                        attempts,
                        elapsed_ms(),
                        navigation,
                        last_probe.as_deref(),
                    ),
                    None => CommandError::probe_failed(format!(
                        "expect could not observe the page in {attempts} attempts: {}",
                        last_probe.unwrap_or_default()
                    )),
                });
            }
            self.pause(poll.min(timeout.saturating_sub(elapsed)));
        }
    }

    /// Paints the viewport now and keeps it for the window.
    fn capture(&mut self) -> Result<(CaptureImage, u64), CommandError> {
        let reply = self.call(ExecutorRequest::Capture, CALL_TIMEOUT)?;
        let side = |name: &str| {
            reply.result[name]
                .as_u64()
                .and_then(|side| u32::try_from(side).ok())
                .unwrap_or(0)
        };
        let (width, height) = (side("width"), side("height"));
        let viewport = self.with(|surface| surface.state.viewport.clone());
        if (width, height) != (viewport.width, viewport.height)
            || reply.blob.len() != width as usize * height as usize * 4
        {
            return Err(CommandError::invalid_capture_image(format!(
                "the engine painted {width}x{height} in {} bytes for a {}x{} viewport",
                reply.blob.len(),
                viewport.width,
                viewport.height
            )));
        }
        let mut bgra = reply.blob.clone();
        for pixel in bgra.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
        let generation = self.with(|surface| {
            surface
                .frame
                .replace(width, height, &bgra)
                .map(|()| surface.frame.generation)
        })?;
        Ok((CaptureImage::new(width, height, reply.blob)?, generation))
    }

    fn screenshot(
        &mut self,
        mode: CaptureMode,
        clip: Option<&CaptureClip>,
        min_generation: Option<u64>,
    ) -> Result<Value, CommandError> {
        let (mut image, generation) = self.capture()?;
        if min_generation.is_some_and(|min| generation < min) {
            return Err(CommandError::new(
                "STALE_FRAME",
                format!("STALE_FRAME: generation {generation}"),
            ));
        }
        if let Some(clip) = clip {
            clip.validate()?;
            image = image.crop(clip)?;
        }
        let path = write_capture_png(&image)?;
        let mut response = json!({
            "path": path,
            "width": image.width,
            "height": image.height,
            "mode": mode.as_str(),
            "format": "png",
            "frameGeneration": generation,
            "cursorIncluded": false,
            "scope": if clip.is_some() { "painted-on-demand-clip" } else { "painted-on-demand" },
        });
        if let Some(clip) = clip {
            response["clip"] =
                json!({"x": clip.x, "y": clip.y, "width": clip.width, "height": clip.height});
        }
        Ok(response)
    }
}

struct Visual<'a> {
    page: &'a mut Page,
    query: &'a ExpectQuery,
}

impl VisualPage for Visual<'_> {
    fn environment(&self) -> VisualEnvironment {
        self.page.with(|surface| VisualEnvironment {
            dpr: 1.0,
            user_agent: None,
            url: redact_display_url(&surface.state.url),
            engine: surface.identity.clone(),
        })
    }
    fn navigation_id(&self) -> u64 {
        self.page.with(|surface| surface.state.navigation_id)
    }
    fn capture(&mut self) -> Result<(CaptureImage, (i32, i32)), CommandError> {
        let (image, _) = self.page.capture()?;
        match &self.query.assertion {
            Assertion::Screenshot {
                mode,
                reference,
                clip: Some(clip),
                ..
            } if screenshot_mode(*mode, reference.as_deref(), Some(clip)) == CaptureMode::Clip => {
                Ok((image.crop(clip)?, (clip.x, clip.y)))
            }
            _ => Ok((image, (0, 0))),
        }
    }
    fn masks(
        &mut self,
        masks: &[MaskArea],
        origin: (i32, i32),
        size: (u32, u32),
    ) -> Result<Vec<PixelRect>, CommandError> {
        // Masks by ref are refused before the command runs.
        Ok(masks
            .iter()
            .filter_map(|mask| {
                let rect = (
                    mask.x.unwrap_or(0),
                    mask.y.unwrap_or(0),
                    mask.width.unwrap_or(0),
                    mask.height.unwrap_or(0),
                );
                mask_in_image(rect, origin, size)
            })
            .collect())
    }
    fn check(&self) -> Result<(), CommandError> {
        self.page.check("expect")
    }
    fn pause(&self, duration: Duration) {
        self.page.pause(duration);
    }
}

/// Removes tracked secrets from an answer, whatever engine gave it.
pub fn scrub_result(
    secrets: &SecretValues,
    result: Result<Value, CommandError>,
) -> Result<Value, CommandError> {
    if secrets.is_empty() {
        return result;
    }
    match result {
        Ok(mut value) => {
            secrets.scrub_value(&mut value);
            Ok(value)
        }
        Err(mut error) => {
            error.message = secrets.scrub(&error.message);
            if let Some(details) = error.details.as_mut() {
                secrets.scrub_value(details);
            }
            Err(error)
        }
    }
}
