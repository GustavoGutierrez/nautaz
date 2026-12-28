//! Between the two streams: requests of Nautaz on one side, WebDriver BiDi on the other.
//! One thread and one `poll`, so what Firefox says reaches Nautaz in the order it was said and
//! a `cancel` is answered whatever Firefox is doing.

use crate::bidi::{self, Incoming, SANDBOX};
use crate::firefox::{Firefox, Link, ready, wait};
use crate::page::{CHANNEL, Output, Page, Place, WATCHER};
use crate::{capture, input};
use nautaz_protocol::{
    ENV_EXECUTOR_FD, EXECUTOR_CONTRACT, EngineName, ExecutorEvent, ExecutorMessage, ExecutorOp,
    ExecutorRequest, HostMessage, read_frame, write_frame,
};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::collections::VecDeque;
use std::os::fd::{AsRawFd, FromRawFd, RawFd};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// Nautaz waits 30 seconds for the greeting.
const START_TIMEOUT: Duration = Duration::from_secs(25);
/// Nautaz waits 2 seconds for the end.
const CLOSE_TIMEOUT: Duration = Duration::from_millis(1200);

/// Where Nautaz says the files of the engine are: `Launch::library_dir`, the only path of the
/// runtime in the contract. The folder holds `firefox/` and no library, so the loader finds
/// nothing in it, and the variable is not passed on to Firefox.
const ENV_RUNTIME: &str = "LD_LIBRARY_PATH";

/// Whether the page has the focus of the window. A `Tab` past its last element takes it to the
/// toolbar, where input would not reach the page any more.
const HAS_FOCUS: &str = "document.hasFocus() ? 'yes' : 'no'";
const TAKE_FOCUS: &str = "(() => {
  const active = document.activeElement;
  window.focus();
  if (active && active !== document.body && active.focus) active.focus({ preventScroll: true });
  return 'done';
})()";

/// Why the executor stops.
enum End {
    /// Nautaz asked for it, or is gone.
    Closed,
    Failed(String),
}

impl From<String> for End {
    fn from(error: String) -> Self {
        Self::Failed(error)
    }
}

fn host_error(error: std::io::Error) -> End {
    End::Failed(format!("Nautaz connection: {error}"))
}

/// What the answer to a command of ours is for.
#[derive(Clone, Copy, PartialEq)]
enum Purpose {
    /// Nobody waits for it.
    Nothing,
    /// A step of the start, taken by [`Driver::call`].
    Setup,
    /// `browsingContext.navigate`, of the request with this id.
    Navigate(u64),
    Resize(u64, (u32, u32)),
    Probe(u64),
    HasFocus(u64),
    TakeFocus(u64),
    Input(u64),
    Capture(u64),
}

/// The request of Nautaz that has no answer yet.
struct Job {
    id: u64,
    navigates: bool,
    /// Input still to send, group by group.
    input: VecDeque<Value>,
    /// Answer of a document Nautaz does not know yet: its realm and text.
    held: Option<(String, String)>,
}

struct Driver {
    host: UnixStream,
    firefox: Firefox,
    link: Link,
    page: Page,
    commands: u64,
    sent: HashMap<u64, Purpose>,
    /// Command of the last navigation Nautaz asked for.
    navigation: Option<u64>,
    /// Answer [`Self::call`] waits for.
    setup: Option<Result<Value, String>>,
    job: Option<Job>,
    size: (u32, u32),
}

pub fn run() -> Result<(), String> {
    let fd: RawFd = std::env::var(ENV_EXECUTOR_FD)
        .ok()
        .and_then(|fd| fd.parse().ok())
        .filter(|fd| *fd > 2)
        .ok_or("this program is started by Nautaz")?;
    // SAFETY: Nautaz leaves this descriptor to us and nobody else uses it. Firefox must not
    // get it: that would keep the connection open after us.
    let mut host = unsafe {
        if libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) < 0 {
            return Err(std::io::Error::last_os_error().to_string());
        }
        UnixStream::from_raw_fd(fd)
    };
    let firefox = EngineName::Firefox.as_str();
    let hello = read_frame(&mut host).map_err(|error| error.to_string())?;
    let size = match hello {
        Some((
            HostMessage::Hello {
                contract: EXECUTOR_CONTRACT,
                engine,
                width,
                height,
            },
            _,
        )) if engine == firefox => (width, height),
        Some((message, _)) => return Err(format!("unexpected greeting {message:?}")),
        None => return Ok(()),
    };
    let ended = Driver::open(host, size).and_then(|mut driver| {
        let ended = driver.serve();
        if matches!(ended, Err(End::Closed)) {
            driver.close();
        }
        ended
    });
    match ended {
        Ok(()) | Err(End::Closed) => Ok(()),
        Err(End::Failed(error)) => Err(error),
    }
}

/// `Closed` if Nautaz gave up while Firefox was starting.
fn still_wanted(host: &mut UnixStream) -> Result<(), End> {
    if !ready(host.as_raw_fd()) {
        return Ok(());
    }
    match read_frame::<HostMessage>(host).map_err(host_error)? {
        None | Some((HostMessage::Shutdown, _)) => Err(End::Closed),
        Some((message, _)) => Err(End::Failed(format!("too early for {message:?}"))),
    }
}

impl Driver {
    fn open(mut host: UnixStream, size: (u32, u32)) -> Result<Self, End> {
        let deadline = Instant::now() + START_TIMEOUT;
        let runtime = std::env::var_os(ENV_RUNTIME)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .ok_or_else(|| "Nautaz did not say where Firefox is".to_owned())?;
        let work = std::env::current_dir().map_err(|error| format!("work folder: {error}"))?;
        let mut firefox = Firefox::start(&runtime, &work)?;
        let port = loop {
            if let Some(port) = firefox.read() {
                break port;
            }
            if let Some(why) = firefox.ended() {
                return Err(End::Failed(why));
            }
            let fds: Vec<RawFd> = [Some(host.as_raw_fd()), firefox.stderr()]
                .into_iter()
                .flatten()
                .collect();
            // Without its standard error there is no event for its end.
            let step = deadline.min(Instant::now() + Duration::from_millis(100));
            wait(&fds, false, Some(step)).map_err(host_error)?;
            still_wanted(&mut host)?;
            if Instant::now() >= deadline {
                return Err(End::Failed("Firefox did not open its BiDi port".into()));
            }
        };
        let link = Link::open(port)?;
        let mut driver = Self {
            host,
            firefox,
            link,
            page: Page::default(),
            commands: 0,
            sent: HashMap::new(),
            navigation: None,
            setup: None,
            job: None,
            size,
        };
        let identity = driver.prepare(deadline)?;
        driver.tell(ExecutorMessage::Hello {
            contract: EXECUTOR_CONTRACT,
            engine: EngineName::Firefox.as_str().into(),
            version: identity.0,
            build: identity.1,
            operations: vec![
                ExecutorOp::Navigate,
                ExecutorOp::Resize,
                ExecutorOp::Probe,
                ExecutorOp::Input,
                ExecutorOp::Capture,
            ],
        })?;
        Ok(driver)
    }

    /// The session, its rules and the page of the space. Version and build of the browser.
    fn prepare(&mut self, deadline: Instant) -> Result<(String, String), End> {
        // A second client is refused, so from here on Firefox only listens to us.
        let session = self.call(
            "session.new",
            json!({"capabilities": {"alwaysMatch": {
                "unhandledPromptBehavior": {"default": "dismiss", "beforeUnload": "accept"},
            }}}),
            deadline,
        )?;
        let identity = bidi::identity(&session)?;
        self.call(
            "session.subscribe",
            json!({"events": ["browsingContext", "script", "network.authRequired"]}),
            deadline,
        )?;
        // Only the question for a password stops a request; nothing else is looked at.
        self.call(
            "network.addIntercept",
            json!({"phases": ["authRequired"]}),
            deadline,
        )?;
        self.call(
            "browser.setDownloadBehavior",
            json!({"downloadBehavior": {"type": "denied"}}),
            deadline,
        )?;
        let first = self.call("browsingContext.getTree", json!({"maxDepth": 0}), deadline)?;
        // The page of a window of its own has the focus; the one of the first window never does.
        let made = self.call(
            "browsingContext.create",
            json!({"type": "window"}),
            deadline,
        )?;
        let context = made["context"]
            .as_str()
            .ok_or_else(|| "Firefox opened no page".to_owned())?
            .to_owned();
        self.page.opened(&context);
        for tab in first["contexts"].as_array().into_iter().flatten() {
            self.call(
                "browsingContext.close",
                json!({"context": tab["context"]}),
                deadline,
            )?;
        }
        self.call(
            "script.addPreloadScript",
            json!({
                "functionDeclaration": WATCHER,
                "arguments": [{"type": "channel", "value": {"channel": CHANNEL}}],
                "contexts": [context],
                "sandbox": SANDBOX,
            }),
            deadline,
        )?;
        let size = self.size;
        self.call(
            "browsingContext.setViewport",
            viewport(&context, size),
            deadline,
        )?;
        Ok(identity)
    }

    /// One command of the start and its answer.
    fn call(&mut self, method: &str, params: Value, deadline: Instant) -> Result<Value, End> {
        self.send(Purpose::Setup, method, params)?;
        loop {
            self.hear()?;
            if let Some(answer) = self.setup.take() {
                return answer.map_err(|error| End::Failed(format!("{method}: {error}")));
            }
            if !self.wait(Some(deadline))? {
                return Err(End::Failed(format!("{method}: Firefox did not answer")));
            }
            still_wanted(&mut self.host)?;
        }
    }

    fn serve(&mut self) -> Result<(), End> {
        loop {
            self.hear()?;
            self.wait(None)?;
            if ready(self.host.as_raw_fd()) {
                match read_frame(&mut self.host).map_err(host_error)? {
                    Some((message, _)) => self.asked(message)?,
                    None => return Err(End::Closed),
                }
            }
        }
    }

    /// Until something can be read, or written if there is something left to write.
    fn wait(&mut self, deadline: Option<Instant>) -> Result<bool, End> {
        let fds: Vec<RawFd> = [
            Some(self.link.fd()),
            Some(self.host.as_raw_fd()),
            self.firefox.stderr(),
        ]
        .into_iter()
        .flatten()
        .collect();
        let some = wait(&fds, self.link.unsent(), deadline).map_err(host_error)?;
        self.firefox.read();
        if self.link.unsent() {
            self.link.flush()?;
        }
        Ok(some)
    }

    fn tell(&mut self, message: ExecutorMessage) -> Result<(), End> {
        write_frame(&mut self.host, &message, &[]).map_err(host_error)
    }

    fn send(&mut self, purpose: Purpose, method: &str, params: Value) -> Result<u64, End> {
        self.commands += 1;
        self.sent.insert(self.commands, purpose);
        self.link
            .send(bidi::request(self.commands, method, params))?;
        Ok(self.commands)
    }

    fn evaluate(&mut self, purpose: Purpose, script: &str, activates: bool) -> Result<(), End> {
        let params = json!({
            "expression": script,
            "target": {"context": self.page.context(), "sandbox": SANDBOX},
            "awaitPromise": false,
            "resultOwnership": "none",
            "userActivation": activates,
        });
        self.send(purpose, "script.evaluate", params).map(|_| ())
    }

    /// Ends the request of Nautaz with this id, if it still waits.
    fn answer(&mut self, id: u64, result: Result<Value, String>, blob: &[u8]) -> Result<(), End> {
        if self.job.take_if(|job| job.id == id).is_none() {
            return Ok(());
        }
        let (result, error) = match result {
            Ok(value) => (value, None),
            Err(error) => (Value::Null, Some(error)),
        };
        let reply = ExecutorMessage::Reply { id, result, error };
        match write_frame(&mut self.host, &reply, blob) {
            // Nothing was written: only its size was looked at.
            Err(error) if error.kind() == std::io::ErrorKind::InvalidData => {
                self.tell(ExecutorMessage::Reply {
                    id,
                    result: Value::Null,
                    error: Some(format!("the answer of the page is too large: {error}")),
                })
            }
            written => written.map_err(host_error),
        }
    }

    fn asked(&mut self, message: HostMessage) -> Result<(), End> {
        match message {
            HostMessage::Shutdown => Err(End::Closed),
            // Firefox has no way to stop a command: its answer will find nobody waiting.
            HostMessage::Cancel { id } => {
                self.page.navigate_answered();
                self.answer(id, Err("cancelled".into()), &[])
            }
            HostMessage::Request { id, op } => self.start(id, op),
            HostMessage::Hello { .. } => Err(End::Failed("a second greeting".into())),
        }
    }

    fn start(&mut self, id: u64, op: ExecutorRequest) -> Result<(), End> {
        if self.job.is_some() {
            return Err(End::Failed("two requests at once".into()));
        }
        self.job = Some(Job {
            id,
            navigates: false,
            input: VecDeque::new(),
            held: None,
        });
        let navigates = matches!(op, ExecutorRequest::Navigate { .. });
        if self.page.crashed() && !navigates {
            let gone = "the page process ended; navigate to open it again";
            return self.answer(id, Err(gone.into()), &[]);
        }
        let context = self.page.context().unwrap_or_default().to_owned();
        match op {
            ExecutorRequest::Navigate { url } => {
                if let Some(job) = &mut self.job {
                    job.navigates = true;
                }
                self.page.navigate(&url);
                let params = json!({"context": context, "url": url, "wait": "none"});
                let command =
                    self.send(Purpose::Navigate(id), "browsingContext.navigate", params)?;
                self.navigation = Some(command);
                Ok(())
            }
            ExecutorRequest::Resize { width, height } => {
                let size = (width, height);
                let params = viewport(&context, size);
                self.send(
                    Purpose::Resize(id, size),
                    "browsingContext.setViewport",
                    params,
                )?;
                Ok(())
            }
            ExecutorRequest::Probe { expression, .. } => {
                self.evaluate(Purpose::Probe(id), &expression, false)
            }
            ExecutorRequest::Click {
                x,
                y,
                button,
                click_count,
                modifiers,
            } => self.input(
                id,
                Ok(vec![input::click(x, y, button, click_count, modifiers)]),
            ),
            ExecutorRequest::Text { text } => self.input(id, input::text(&text)),
            ExecutorRequest::Key { key } => {
                self.input(id, input::chord(&key).map(|actions| vec![actions]))
            }
            ExecutorRequest::Capture => {
                let params = json!({
                    "context": context,
                    "origin": "viewport",
                    "format": {"type": "image/png"},
                });
                self.send(
                    Purpose::Capture(id),
                    "browsingContext.captureScreenshot",
                    params,
                )?;
                Ok(())
            }
        }
    }

    fn input(&mut self, id: u64, actions: Result<Vec<Value>, String>) -> Result<(), End> {
        match actions {
            Ok(actions) => {
                if let Some(job) = &mut self.job {
                    job.input = actions.into();
                }
                self.evaluate(Purpose::HasFocus(id), HAS_FOCUS, false)
            }
            Err(error) => self.answer(id, Err(error), &[]),
        }
    }

    /// The next group of input, or the answer after the last one.
    fn act(&mut self, id: u64) -> Result<(), End> {
        let Some(job) = self.job.as_mut().filter(|job| job.id == id) else {
            return Ok(());
        };
        match job.input.pop_front() {
            Some(actions) => {
                let params = json!({"context": self.page.context(), "actions": actions});
                self.send(Purpose::Input(id), "input.performActions", params)?;
                Ok(())
            }
            None => self.answer(id, Ok(json!({})), &[]),
        }
    }

    /// Everything Firefox said so far.
    fn hear(&mut self) -> Result<(), End> {
        while let Some(text) = self.link.next()? {
            match bidi::parse(&text)? {
                Incoming::Reply { id, result } => {
                    // Every id is ours: an answer to something else is not for us.
                    if let Some(purpose) = self.sent.remove(&id) {
                        self.answered(id, purpose, result)?;
                    }
                }
                Incoming::Event { method, params } => {
                    let outputs = self.page.event(&method, &params);
                    self.report(outputs)?;
                }
            }
        }
        Ok(())
    }

    fn report(&mut self, outputs: Vec<Output>) -> Result<(), End> {
        for output in outputs {
            match output {
                Output::Close(context) => {
                    let params = json!({"context": context});
                    self.send(Purpose::Nothing, "browsingContext.close", params)?;
                }
                Output::Decline(request) => {
                    let params = json!({"request": request, "action": "cancel"});
                    self.send(Purpose::Nothing, "network.continueWithAuth", params)?;
                }
                Output::Tell(event) => {
                    let event = event.bounded();
                    let crash = match &event {
                        ExecutorEvent::Crashed { reason } => Some(reason.clone()),
                        _ => None,
                    };
                    self.tell(ExecutorMessage::Event { event })?;
                    if let Some(reason) = crash {
                        if let Some(id) = self.job.as_ref().map(|job| job.id) {
                            self.answer(id, Err(reason.clone()), &[])?;
                        }
                        if self.page.context().is_none() {
                            // It was the only one: Firefox leaves with it.
                            return Err(End::Failed(reason));
                        }
                    }
                }
            }
        }
        let Some(job) = &mut self.job else {
            return Ok(());
        };
        let id = job.id;
        if job.navigates && self.page.progressed() {
            self.page.navigate_answered();
            return self.answer(id, Ok(json!({})), &[]);
        }
        match job.held.take() {
            Some((realm, text)) => self.deliver(id, realm, text),
            None => Ok(()),
        }
    }

    /// The answer of a probe, once Nautaz knows the document that gave it.
    fn deliver(&mut self, id: u64, realm: String, text: String) -> Result<(), End> {
        match self.page.place(&realm) {
            Place::Current => self.answer(id, Ok(Value::String(text)), &[]),
            Place::Gone => self.answer(id, Err("the page was replaced".into()), &[]),
            Place::Ahead => {
                if let Some(job) = self.job.as_mut().filter(|job| job.id == id) {
                    job.held = Some((realm, text));
                }
                Ok(())
            }
        }
    }

    fn answered(
        &mut self,
        command: u64,
        purpose: Purpose,
        result: Result<Value, String>,
    ) -> Result<(), End> {
        match purpose {
            Purpose::Nothing => Ok(()),
            Purpose::Setup => {
                self.setup = Some(result);
                Ok(())
            }
            Purpose::Navigate(id) => {
                if self.navigation != Some(command) {
                    return Ok(());
                }
                match result {
                    Ok(_) => self.answer(id, Ok(json!({})), &[]),
                    Err(error) => {
                        let outputs = self.page.navigate_failed(&error);
                        self.report(outputs)?;
                        self.answer(id, Err(error), &[])
                    }
                }
            }
            Purpose::Resize(id, size) => {
                if result.is_ok() {
                    self.size = size;
                }
                self.answer(id, result.map(|_| json!({})), &[])
            }
            Purpose::Probe(id) => match result.and_then(|said| bidi::probe_answer(&said)) {
                Ok((realm, text)) => self.deliver(id, realm, text),
                Err(error) => self.answer(id, Err(error), &[]),
            },
            Purpose::HasFocus(id) => match result.and_then(|said| bidi::probe_answer(&said)) {
                Ok((_, has)) if has == "yes" => self.act(id),
                Ok(_) if self.job.as_ref().is_some_and(|job| job.id == id) => {
                    self.evaluate(Purpose::TakeFocus(id), TAKE_FOCUS, true)
                }
                Ok(_) => Ok(()),
                Err(error) => self.answer(id, Err(error), &[]),
            },
            Purpose::TakeFocus(id) => self.act(id),
            Purpose::Input(id) => match result {
                Ok(_) => self.act(id),
                Err(error) => self.answer(id, Err(error), &[]),
            },
            Purpose::Capture(id) => {
                if self.job.as_ref().is_none_or(|job| job.id != id) {
                    return Ok(());
                }
                let size = self.size;
                let picture = result.and_then(|said| {
                    let data = said["data"].as_str().ok_or("Firefox sent no picture")?;
                    capture::rgba(data, size)
                });
                match picture {
                    Ok(pixels) => {
                        let result = json!({"width": size.0, "height": size.1});
                        self.answer(id, Ok(result), &pixels)
                    }
                    Err(error) => self.answer(id, Err(error), &[]),
                }
            }
        }
    }

    /// Firefox leaves by itself if it can.
    fn close(&mut self) {
        let deadline = Instant::now() + CLOSE_TIMEOUT;
        let _ = self.send(Purpose::Nothing, "browser.close", json!({}));
        self.firefox.end(deadline);
    }
}

fn viewport(context: &str, size: (u32, u32)) -> Value {
    json!({
        "context": context,
        "viewport": {"width": size.0, "height": size.1},
        "devicePixelRatio": 1,
    })
}
