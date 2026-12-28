//! The executor of the contract's own tests (spec 056, M16): a real process with a simulated
//! page, and every way of misbehaving the host has to survive. Not an engine: only debug
//! builds of Nautaz look for it, and it does nothing in a release build.

#[cfg(all(unix, debug_assertions))]
fn main() {
    executor::main();
}

#[cfg(not(all(unix, debug_assertions)))]
fn main() {
    eprintln!("nautaz-test-executor only exists for the tests");
    std::process::exit(1);
}

#[cfg(all(unix, debug_assertions))]
mod executor {
    use nautaz_protocol::{
        ENV_EXECUTOR_FD, EXECUTOR_CONTRACT, ElementObservation, ExecutorEvent, ExecutorMessage,
        ExecutorOp, ExecutorRequest, HostMessage, MAX_EXECUTOR_JSON, ProbeScript, read_frame,
        write_frame,
    };
    use serde_json::{Value, json};
    use std::io::Write;
    use std::os::fd::FromRawFd;
    use std::os::unix::net::UnixStream;
    #[cfg(target_os = "linux")]
    use std::os::unix::process::CommandExt;
    use std::process::Command;
    use std::time::Duration;

    /// Role, name and position; the page is a column of these.
    const ELEMENTS: [(&str, &str); 15] = [
        ("heading", ""),
        ("textbox", "Name"),
        ("textbox", "Password"),
        ("button", "Greet"),
        ("button", "Reveal"),
        ("link", "Next"),
        ("button", "Hang"),
        ("button", "Slow"),
        ("button", "Exit"),
        ("button", "Duplicate"),
        ("button", "Oversize"),
        ("button", "Unknown"),
        ("button", "Garbage"),
        ("button", "Crash"),
        // The page of the health check of a package.
        ("button", "Check"),
    ];
    const NAME: usize = 1;
    const PASSWORD: usize = 2;
    const ROW: i32 = 24;

    pub fn main() {
        let mode = std::env::args().nth(1).unwrap_or_default();
        if mode == "helper" {
            loop {
                std::thread::sleep(Duration::from_secs(60));
            }
        }
        let fd = std::env::var(ENV_EXECUTOR_FD)
            .ok()
            .and_then(|fd| fd.parse().ok())
            .expect("started by Nautaz");
        // SAFETY: the host leaves this descriptor to us and nobody else uses it.
        let stream = unsafe { UnixStream::from_raw_fd(fd) };
        if mode == "exit" {
            return;
        }
        // Like the content processes of an engine: they die with their parent.
        helper(true);
        Page::new(stream).run(&mode);
    }

    fn helper(dies_with_us: bool) {
        let mut command = Command::new(std::env::current_exe().expect("own path"));
        command.arg("helper");
        #[cfg(target_os = "linux")]
        if dies_with_us {
            // SAFETY: prctl is async-signal-safe.
            unsafe {
                command.pre_exec(|| {
                    libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
                    Ok(())
                });
            }
        }
        let _ = dies_with_us;
        let _ = command.spawn();
    }

    struct Page {
        stream: UnixStream,
        size: (u32, u32),
        url: String,
        heading: String,
        values: [String; 2],
        focus: Option<usize>,
        selected: bool,
        revision: u64,
        /// Ref number of each element of this document.
        refs: [Option<u64>; ELEMENTS.len()],
        next: u64,
    }

    impl Page {
        fn new(stream: UnixStream) -> Self {
            Self {
                stream,
                size: (0, 0),
                url: "about:blank".into(),
                heading: String::new(),
                values: Default::default(),
                focus: None,
                selected: false,
                revision: 0,
                refs: [None; ELEMENTS.len()],
                next: 0,
            }
        }

        fn send(&mut self, message: ExecutorMessage, blob: &[u8]) {
            if write_frame(&mut self.stream, &message, blob).is_err() {
                std::process::exit(0);
            }
        }

        fn event(&mut self, event: ExecutorEvent) {
            self.send(ExecutorMessage::Event { event }, &[]);
        }

        fn reply(&mut self, id: u64, result: Value) {
            let error = None;
            self.send(ExecutorMessage::Reply { id, result, error }, &[]);
        }

        /// The end of the stream is the end of Nautaz.
        fn read(&mut self) -> HostMessage {
            match read_frame::<HostMessage>(&mut self.stream) {
                Ok(Some((message, _))) => message,
                _ => std::process::exit(0),
            }
        }

        fn run(mut self, mode: &str) {
            let HostMessage::Hello { width, height, .. } = self.read() else {
                return;
            };
            self.size = (width, height);
            match mode {
                "silent" => loop {
                    self.read();
                },
                "oversized" => self.oversize(),
                _ => {}
            }
            let hello = ExecutorMessage::Hello {
                contract: EXECUTOR_CONTRACT + u32::from(mode == "contract"),
                engine: if mode == "impostor" {
                    "firefox"
                } else {
                    "test"
                }
                .into(),
                version: "1.0".into(),
                build: if mode == "build" { "other" } else { "test-1" }.into(),
                operations: vec![
                    ExecutorOp::Navigate,
                    ExecutorOp::Resize,
                    ExecutorOp::Probe,
                    ExecutorOp::Input,
                    ExecutorOp::Capture,
                ],
            };
            self.send(hello, &[]);
            loop {
                match self.read() {
                    HostMessage::Request { id, op } => self.request(id, op),
                    HostMessage::Shutdown => return,
                    HostMessage::Cancel { .. } | HostMessage::Hello { .. } => {}
                }
            }
        }

        /// A header that announces more than the limit.
        fn oversize(&mut self) {
            let mut header = ((MAX_EXECUTOR_JSON + 1) as u32).to_le_bytes().to_vec();
            header.extend([0; 4]);
            let _ = self.stream.write_all(&header);
            loop {
                self.read();
            }
        }

        fn request(&mut self, id: u64, op: ExecutorRequest) {
            match op {
                ExecutorRequest::Navigate { url } => {
                    self.event(ExecutorEvent::Started { url: url.clone() });
                    self.reply(id, Value::Null);
                    if url.contains("/unreachable") {
                        let error = "ERR_CONNECTION_REFUSED".into();
                        self.event(ExecutorEvent::Failed { url, error });
                    } else {
                        self.load(url);
                    }
                }
                ExecutorRequest::Resize { width, height } => {
                    self.size = (width, height);
                    self.reply(id, Value::Null);
                }
                ExecutorRequest::Probe { script, args, .. } => {
                    self.next = self.next.max(args["refFloor"].as_u64().unwrap_or(0));
                    let mut answer = self.probe(script, &args);
                    answer["__refNext"] = json!(self.next);
                    self.reply(id, json!(answer.to_string()));
                }
                ExecutorRequest::Click { y, .. } => self.click(id, (y / ROW) as usize),
                ExecutorRequest::Text { text } => {
                    if let Some(value) = self.focused_value() {
                        value.push_str(&text);
                    }
                    self.selected = false;
                    self.revision += 1;
                    self.reply(id, Value::Null);
                }
                ExecutorRequest::Key { key } => {
                    match key.as_str() {
                        "Ctrl+A" => self.selected = true,
                        "Backspace" => {
                            self.focused_value();
                            self.selected = false;
                        }
                        _ => {}
                    }
                    self.reply(id, Value::Null);
                }
                ExecutorRequest::Capture => {
                    let (width, height) = self.size;
                    let (result, error) = (json!({"width": width, "height": height}), None);
                    let pixels = self.paint();
                    self.send(ExecutorMessage::Reply { id, result, error }, &pixels);
                }
            }
        }

        fn load(&mut self, url: String) {
            self.url = url.clone();
            self.heading = format!("Page {}", url.rsplit('/').next().unwrap_or_default());
            self.values = Default::default();
            self.focus = None;
            self.refs = [None; ELEMENTS.len()];
            self.event(ExecutorEvent::Committed { url: url.clone() });
            let title = format!("Test {}", self.heading);
            self.event(ExecutorEvent::Title { title });
            self.event(ExecutorEvent::Loaded { url });
        }

        fn click(&mut self, id: u64, at: usize) {
            self.focus = (at < ELEMENTS.len()).then_some(at);
            self.revision += 1;
            match ELEMENTS.get(at).map_or("", |(_, name)| name) {
                "Check" => self.heading = "engine-works".into(),
                "Greet" => self.heading = format!("Hello, {}", self.values[0]),
                "Reveal" => self.heading = format!("Secret {}", self.values[1]),
                "Next" => {
                    self.reply(id, Value::Null);
                    let url = format!("{}/next", self.url.trim_end_matches("/next"));
                    self.event(ExecutorEvent::Started { url: url.clone() });
                    return self.load(url);
                }
                "Hang" => loop {
                    std::thread::sleep(Duration::from_secs(60));
                },
                // Answers, but only once it is told to stop.
                "Slow" => while !matches!(self.read(), HostMessage::Cancel { .. }) {},
                "Exit" => {
                    helper(false);
                    std::process::exit(7);
                }
                "Duplicate" => self.reply(id, Value::Null),
                "Oversize" => self.oversize(),
                "Unknown" => self.reply(id + 1000, Value::Null),
                "Garbage" => {
                    let _ = self
                        .stream
                        .write_all(&[4, 0, 0, 0, 0, 0, 0, 0, b'{', 0, 1, 2]);
                }
                "Crash" => {
                    let reason = "the page process died".into();
                    self.event(ExecutorEvent::Crashed { reason });
                }
                _ => {}
            }
            self.reply(id, Value::Null);
        }

        /// The value being edited, emptied first when it is selected.
        fn focused_value(&mut self) -> Option<&mut String> {
            let selected = self.selected;
            let at = self.focus.filter(|at| [NAME, PASSWORD].contains(at))?;
            let value = &mut self.values[at - NAME];
            if selected {
                value.clear();
            }
            Some(value)
        }

        fn name(&self, at: usize) -> String {
            match ELEMENTS[at].1 {
                "" => self.heading.clone(),
                name => name.to_owned(),
            }
        }

        fn reference(&mut self, at: usize) -> String {
            let number = *self.refs[at].get_or_insert_with(|| {
                self.next += 1;
                self.next - 1
            });
            format!("r{number}")
        }

        fn node(&mut self, at: usize) -> Value {
            let (role, _) = ELEMENTS[at];
            json!({
                "ref": self.reference(at),
                "tag": if role == "textbox" { "INPUT" } else { "BUTTON" },
                "role": role,
                "name": self.name(at),
                "rect": {"x": 0, "y": at as i32 * ROW, "width": 200, "height": ROW},
                "visible": true,
                "inViewport": true,
                "editable": role == "textbox",
                "sensitive": at == PASSWORD,
            })
        }

        /// Elements a locator of `find` or `expect` matches.
        fn matching(&mut self, options: &Value) -> Vec<usize> {
            let text = |key: &str| options[key].as_str().map(str::to_owned);
            let (role, name) = (text("role"), text("name").or(text("text")));
            let exact = options["exact"] == true;
            (0..ELEMENTS.len())
                .filter(|at| role.as_deref().is_none_or(|role| role == ELEMENTS[*at].0))
                .filter(|at| {
                    let own = self.name(*at);
                    name.as_deref().is_none_or(|name| {
                        own == name || !exact && own.to_lowercase().contains(&name.to_lowercase())
                    })
                })
                .collect()
        }

        fn by_reference(&self, options: &Value) -> Option<usize> {
            let number = options["ref"].as_str()?.strip_prefix('r')?.parse().ok()?;
            self.refs.iter().position(|own| *own == Some(number))
        }

        fn probe(&mut self, script: ProbeScript, args: &Value) -> Value {
            let revision = self.revision;
            match script {
                ProbeScript::Find => {
                    let found = self.matching(args);
                    let nodes: Vec<Value> = found.into_iter().map(|at| self.node(at)).collect();
                    json!({"matches": nodes, "scanTruncated": false, "revision": revision})
                }
                ProbeScript::Expect if args["mode"] == "pageText" => {
                    json!({"pageText": self.text(), "pageTextTruncated": false})
                }
                ProbeScript::Expect => {
                    let found = match self.by_reference(args) {
                        Some(at) => vec![at],
                        None => self.matching(&args["locator"]),
                    };
                    let nodes: Vec<Value> = found.into_iter().map(|at| self.observe(at)).collect();
                    json!({"total": nodes.len(), "matches": nodes, "near": []})
                }
                ProbeScript::Text => {
                    let block = json!({"kind": "pre", "text": self.text()});
                    json!({"blocks": [block], "sourceTruncated": false, "revision": revision})
                }
                ProbeScript::Wait => {
                    let matched = match args["kind"].as_str() {
                        Some("text") => self
                            .text()
                            .contains(args["text"].as_str().unwrap_or_default()),
                        Some("role") => !self.matching(args).is_empty(),
                        kind => kind == Some("domReady"),
                    };
                    json!({"matched": matched})
                }
                ProbeScript::ResolveRef | ProbeScript::FocusRef => {
                    let Some(at) = self.by_reference(args) else {
                        return json!({"error": "STALE_REFERENCE"});
                    };
                    if script == ProbeScript::FocusRef {
                        self.focus = Some(at);
                    }
                    let target = self.node(at);
                    let focus = self.focus.map(|at| self.node(at));
                    let point = json!({"x": 10, "y": at as i32 * ROW + 10});
                    json!({"target": target, "focus": focus, "point": point, "hitOk": true})
                }
                ProbeScript::Focus => json!({"focus": self.focus.map(|at| self.node(at))}),
                ProbeScript::ClickPoint => {
                    let at = (args["y"].as_i64().unwrap_or(0) / i64::from(ROW)) as usize;
                    let target = (at < ELEMENTS.len()).then(|| self.node(at));
                    json!({"target": target, "focus": self.focus.map(|at| self.node(at))})
                }
            }
        }

        fn observe(&mut self, at: usize) -> Value {
            let (role, _) = ELEMENTS[at];
            json!(ElementObservation {
                reference: self.reference(at),
                tag: "INPUT".into(),
                role: role.into(),
                name: self.name(at),
                visible: true,
                enabled: true,
                focused: self.focus == Some(at),
                editable: role == "textbox",
                sensitive: at == PASSWORD,
                value: (role == "textbox").then(|| self.values[at - NAME].clone()),
                text: Some(self.name(at)),
                ..Default::default()
            })
        }

        fn text(&self) -> String {
            let names: Vec<String> = (0..ELEMENTS.len()).map(|at| self.name(at)).collect();
            names.join("\n")
        }

        /// White, with a bar as long as the heading.
        fn paint(&self) -> Vec<u8> {
            let (width, height) = (self.size.0 as usize, self.size.1 as usize);
            let mut pixels = vec![255; width * height * 4];
            for y in 0..height.min(ROW as usize) {
                for x in 0..width.min(self.heading.len() * 10) {
                    pixels[(y * width + x) * 4..][..3].copy_from_slice(&[10, 60, 120]);
                }
            }
            pixels
        }
    }
}
