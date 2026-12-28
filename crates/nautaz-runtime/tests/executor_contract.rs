//! Spec 056 (M01–M06, M16): spaces of an engine in another process, against a real process
//! (`nautaz-test-executor`) that also misbehaves in every way the contract foresees.
#![cfg(all(unix, debug_assertions))]

use nautaz_protocol::{
    ActivitySource, ClientTag, Command, CommandError, EngineDefaults, EngineIdentity, EngineName,
};
use nautaz_runtime::cancel::CancelRegistry;
use nautaz_runtime::engine::BrowserEngine;
use nautaz_runtime::executor::{ExecutorSource, Launch};
use nautaz_runtime::host::HostEngine;
use nautaz_runtime::no_engine::NoEngine;
use nautaz_runtime::retention::QuotaPolicy;
use nautaz_runtime::router::EngineRouter;
use nautaz_runtime::window::WindowEngine;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Starts the test executor in the mode a test sets.
struct Source {
    mode: Mutex<&'static str>,
    env: Vec<(String, String)>,
}

impl ExecutorSource for Source {
    fn list(&self) -> Vec<EngineIdentity> {
        vec![EngineIdentity {
            name: EngineName::Test,
            version: "1.0".into(),
            build: "test-1".into(),
        }]
    }
    fn launch(&self, engine: EngineName, _: Option<&str>) -> Result<Launch, CommandError> {
        Ok(Launch {
            engine,
            program: PathBuf::from(env!("CARGO_BIN_EXE_nautaz-test-executor")),
            args: vec![(*self.mode.lock().unwrap()).into()],
            library_dir: None,
            env: self.env.clone(),
            identity: self.list().pop(),
            keep: None,
        })
    }
}

struct World {
    host: HostEngine<EngineRouter>,
    source: Arc<Source>,
    cancel: Arc<CancelRegistry>,
    /// Marks the processes of this test, whatever happens to their parents.
    marker: String,
    dir: PathBuf,
}

fn world() -> World {
    let marker = uuid::Uuid::new_v4().to_string();
    let dir = std::env::temp_dir().join(format!("nautaz-contract-{marker}"));
    let source = Arc::new(Source {
        mode: Mutex::new(""),
        env: vec![("NAUTAZ_TEST_MARKER".into(), marker.clone())],
    });
    let cancel = Arc::new(CancelRegistry::default());
    let engine: Box<dyn WindowEngine> = Box::new(NoEngine::new(cancel.clone()));
    let defaults = EngineDefaults {
        serve: Some(EngineName::Test),
        ..Default::default()
    };
    let router = EngineRouter::new(engine, None, defaults, vec![source.clone()], cancel.clone());
    let host = HostEngine::new(router, QuotaPolicy::default(), dir.clone())
        .with_presets_file(dir.join("viewports.json"));
    World {
        host,
        source,
        cancel,
        marker,
        dir,
    }
}

impl Drop for World {
    fn drop(&mut self) {
        self.host.close_all();
        self.until("every process ended", |world| world.host.closing_done());
        assert_eq!(self.processes(), Vec::<u32>::new(), "processes left behind");
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl World {
    fn command(&self, method: &str, params: Value) -> Command {
        let mut command = json!({"method": method});
        if !["space.list", "capabilities"].contains(&method) {
            command["params"] = params;
        }
        serde_json::from_value(command).expect(method)
    }

    /// As the daemon does it: parked when it runs apart, executed otherwise.
    fn start(&mut self, method: &str, params: Value) -> u64 {
        let command = self.command(method, params);
        self.host
            .try_park(&command, ActivitySource::Socket, None::<&ClientTag>)
            .expect("runs apart")
            .expect(method)
    }

    fn finish(&mut self, ticket: u64) -> Result<Value, CommandError> {
        let started = Instant::now();
        loop {
            if let Some(result) = self.host.poll_parked(ticket) {
                return result;
            }
            assert!(started.elapsed() < Duration::from_secs(40), "no answer");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn run(&mut self, method: &str, params: Value) -> Result<Value, CommandError> {
        let command = self.command(method, params);
        match self
            .host
            .try_park(&command, ActivitySource::Socket, None::<&ClientTag>)
        {
            Some(ticket) => {
                let ticket = ticket?;
                self.finish(ticket)
            }
            None => self.host.execute(command),
        }
    }

    fn ok(&mut self, method: &str, params: Value) -> Value {
        self.run(method, params)
            .unwrap_or_else(|error| panic!("{method}: {error:?}"))
    }

    fn code(&mut self, method: &str, params: Value) -> String {
        match self.run(method, params) {
            Ok(value) => panic!("{method} worked: {value}"),
            Err(error) => error.code,
        }
    }

    fn space(&mut self) -> String {
        let created = self.ok("space.create", json!({}));
        let space = created["space"].as_str().unwrap().to_owned();
        self.ok(
            "navigate",
            json!({"space": space, "url": "http://site.test/home"}),
        );
        let loaded = json!({"space": space, "condition": {"kind": "load"}, "timeoutMs": 5000});
        self.ok("wait", loaded);
        space
    }

    fn press(&mut self, space: &str, button: &str) -> Result<Value, CommandError> {
        let locator = json!({"role": "button", "name": button});
        self.run("click", json!({"space": space, "locator": locator}))
    }

    fn until(&mut self, what: &str, done: impl Fn(&mut Self) -> bool) {
        let started = Instant::now();
        while !done(self) {
            assert!(started.elapsed() < Duration::from_secs(10), "{what}");
            self.host.tick();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Live processes this test started, executors and their helpers.
    fn processes(&self) -> Vec<u32> {
        if !cfg!(target_os = "linux") {
            return Vec::new();
        }
        let marked = |pid: &u32| {
            std::fs::read(format!("/proc/{pid}/environ"))
                .is_ok_and(|env| String::from_utf8_lossy(&env).contains(&self.marker))
        };
        std::fs::read_dir("/proc")
            .unwrap()
            .flatten()
            .filter_map(|entry| entry.file_name().to_str()?.parse().ok())
            .filter(marked)
            .collect()
    }
}

#[test]
fn m01_the_minimum_commands_work_in_an_engine_of_its_own_process() {
    let mut world = world();
    let created = world.ok("space.create", json!({"name": "shop"}));
    assert_eq!(created["engine"], "test");
    assert_eq!(created["engineVersion"], "1.0");
    assert_eq!(created["engineBuild"], "test-1");
    assert_eq!(created["engineSource"], "serve");
    assert_eq!(created["name"], "shop");
    let space = json!("@shop");
    world.ok(
        "navigate",
        json!({"space": space, "url": "http://site.test/home"}),
    );
    world.ok(
        "wait",
        json!({"space": space, "condition": {"kind": "text", "text": "Page home"}, "timeoutMs": 5000}),
    );
    let status = world.ok("status", json!({"space": space}));
    assert_eq!(status["phase"], "loaded");
    assert_eq!(status["title"], "Test Page home");
    assert_eq!(status["engine"], "test");
    let found = world.ok(
        "find",
        json!({"space": space, "locator": {"role": "textbox", "name": "Name"}}),
    );
    let reference = found["matches"][0]["ref"].clone();
    world.ok(
        "fill",
        json!({"space": space, "ref": reference, "text": "old"}),
    );
    let filled = world.ok(
        "fill",
        json!({"space": space, "ref": reference, "text": "Ada"}),
    );
    assert_eq!(filled["accepted"], true);
    world.press("@shop", "Greet").unwrap();
    let hello = json!({"kind": "text", "text": "Hello, Ada", "locator": {"role": "heading"}});
    world.ok("expect", json!({"space": space, "assert": hello}));
    let wrong = json!({"kind": "text", "text": "Bye", "locator": {"role": "heading"}});
    let failed = world.code(
        "expect",
        json!({"space": space, "assert": wrong, "timeoutMs": 100}),
    );
    assert_eq!(failed, "EXPECT_FAILED");
    let text = world.ok("text", json!({"space": space}));
    assert!(
        text["text"].as_str().unwrap().contains("Hello, Ada"),
        "{text}"
    );
    let list = world.ok("space.list", json!({}));
    assert_eq!(list[0]["engine"], "test");
    // The host's own log, whatever the engine.
    let activity = world.ok("activity", json!({"space": space}));
    assert!(activity.to_string().contains("navigate"), "{activity}");
    assert_eq!(
        world.code("space.create", json!({"name": "shop"})),
        "SPACE_NAME_TAKEN"
    );
    let reused = json!({"name": "shop", "reuse": true, "engine": "test"});
    assert_eq!(world.ok("space.create", reused)["reused"], true);
    let mismatch = json!({"name": "shop", "reuse": true, "engine": "chromium"});
    assert_eq!(world.code("space.create", mismatch), "ENGINE_MISMATCH");
}

#[test]
fn m02_an_engine_that_is_not_installed_is_never_replaced() {
    let mut world = world();
    assert_eq!(
        world.code("space.create", json!({"engine": "firefox"})),
        "ENGINE_NOT_INSTALLED"
    );
    assert_eq!(
        world.code("space.create", json!({"engine": "chromium"})),
        "ENGINE_NOT_INSTALLED"
    );
    assert_eq!(
        world.code("space.create", json!({"engine": "netscape"})),
        "ENGINE_UNKNOWN"
    );
    let build = json!({"engine": "test", "engineBuild": "other"});
    assert_eq!(world.code("space.create", build), "ENGINE_NOT_INSTALLED");
    assert_eq!(world.ok("space.list", json!({})), json!([]));
}

#[test]
fn m04_what_the_engine_lacks_is_refused_before_acting() {
    let mut world = world();
    let capabilities = world.ok("capabilities", json!({}));
    assert_eq!(capabilities["browserAvailable"], true);
    let engine = &capabilities["engines"][0];
    assert_eq!(engine["name"], "test");
    assert_eq!(engine["commands"]["pdf"], "unsupported");
    let space = world.space();
    let before = world.ok("status", json!({"space": space}));
    for (method, params) in [
        ("pdf", json!({})),
        ("snapshot", json!({})),
        ("screenshot", json!({"mode": "fullPage"})),
        ("evaluate", json!({"expression": "1"})),
    ] {
        let mut params = params;
        params["space"] = json!(space);
        let code = world.code(method, params);
        assert_eq!(code, "ENGINE_CAPABILITY_UNSUPPORTED", "{method}");
    }
    assert_eq!(world.ok("status", json!({"space": space})), before);
}

#[test]
fn m06_sensitive_data_is_refused_by_default() {
    let mut world = world();
    let space = world.space();
    for (method, params) in [
        ("login", json!({"space": space, "credential": "shop"})),
        (
            "fill",
            json!({"space": space, "credential": "shop", "field": "password"}),
        ),
        (
            "cookies",
            json!({"action": "import", "space": space, "domains": ["site.test"]}),
        ),
        (
            "state",
            json!({"action": "load", "space": space, "name": "shop", "domains": ["site.test"]}),
        ),
        ("space.create", json!({"profile": "shop"})),
    ] {
        let error = world.run(method, params.clone()).expect_err(method);
        assert_eq!(
            error.code, "ENGINE_CAPABILITY_UNSUPPORTED",
            "{method}: {error:?}"
        );
        assert_eq!(error.details.unwrap()["sensitiveData"], true, "{method}");
    }
}

#[test]
fn m06_what_is_typed_in_a_password_is_redacted_everywhere() {
    let mut world = world();
    let (space, other) = (world.space(), world.space());
    let password = json!({"role": "textbox", "name": "Password"});
    let found = world.ok("find", json!({"space": space, "locator": password}));
    let reference = found["matches"][0]["ref"].clone();
    world.ok(
        "fill",
        json!({"space": space, "ref": reference, "text": "hunter2-secret"}),
    );
    world.press(&space, "Reveal").unwrap();
    for space in [&space, &other] {
        for (method, params) in [
            ("text", json!({"space": space})),
            ("status", json!({"space": space})),
            (
                "find",
                json!({"space": space, "locator": {"role": "heading"}}),
            ),
        ] {
            let answer = world.ok(method, params).to_string();
            assert!(!answer.contains("hunter2"), "{method}: {answer}");
        }
    }
}

#[test]
fn m16_a_ref_only_works_in_the_document_that_issued_it() {
    let mut world = world();
    let (one, two) = (world.space(), world.space());
    let greet = json!({"role": "button", "name": "Greet"});
    let reference = |world: &mut World, space: &str| {
        world.ok("find", json!({"space": space, "locator": greet}))["matches"][0]["ref"].clone()
    };
    let (of_one, of_two) = (reference(&mut world, &one), reference(&mut world, &two));
    assert_ne!(of_one, of_two);
    let click = |space: &str, reference: &Value| json!({"space": space, "ref": reference});
    world.ok("click", click(&one, &of_one));
    assert_eq!(world.code("click", click(&two, &of_one)), "STALE_REFERENCE");
    // A Chromium space counts from r1.
    assert_eq!(
        world.code("click", click(&one, &json!("r1"))),
        "STALE_REFERENCE"
    );
    world.ok(
        "navigate",
        json!({"space": one, "url": "http://site.test/other"}),
    );
    let other = json!({"kind": "text", "text": "Page other"});
    world.ok(
        "wait",
        json!({"space": one, "condition": other, "timeoutMs": 5000}),
    );
    assert_eq!(world.code("click", click(&one, &of_one)), "STALE_REFERENCE");
    let again = reference(&mut world, &one);
    assert_ne!(again, of_one);
    world.ok("click", click(&one, &again));
}

#[test]
fn m16_an_engine_that_breaks_the_contract_at_the_start_opens_nothing() {
    let mut world = world();
    for (mode, code) in [
        ("contract", "ENGINE_IPC_INCOMPATIBLE"),
        ("impostor", "ENGINE_IPC_INCOMPATIBLE"),
        ("build", "ENGINE_IPC_INCOMPATIBLE"),
        ("oversized", "ENGINE_WORKER_EXITED"),
        ("exit", "ENGINE_WORKER_EXITED"),
    ] {
        *world.source.mode.lock().unwrap() = mode;
        let name = json!({"name": "again"});
        assert_eq!(world.code("space.create", name), code, "{mode}");
        assert_eq!(world.ok("space.list", json!({})), json!([]), "{mode}");
    }
    *world.source.mode.lock().unwrap() = "";
    world.ok("space.create", json!({"name": "again"}));
}

#[test]
fn m16_a_start_that_never_ends_can_be_cancelled_and_holds_nobody() {
    let mut world = world();
    let space = world.space();
    *world.source.mode.lock().unwrap() = "silent";
    let opening = world.start("space.create", json!({"name": "slow"}));
    let named = json!({"name": "slow", "reuse": true});
    assert_eq!(world.code("space.create", named), "SPACE_NAME_TAKEN");
    world.ok("text", json!({"space": space}));
    assert!(world.host.poll_parked(opening).is_none());
    world.cancel.cancel(None);
    assert_eq!(world.finish(opening).unwrap_err().code, "CANCELLED");
}

#[test]
fn m16_a_hung_engine_loses_its_space_and_no_other() {
    let mut world = world();
    let (hung, well) = (world.space(), world.space());
    let hang = json!({"space": hung, "locator": {"role": "button", "name": "Hang"}});
    let ticket = world.start("click", hang);
    // The other space answers while this one hangs.
    world.press(&well, "Greet").unwrap();
    assert!(world.host.poll_parked(ticket).is_none());
    world.until("the click reached the page", |world| {
        // Queued behind the click, so it is not answered either.
        world.host.poll_parked(ticket).is_none()
    });
    std::thread::sleep(Duration::from_millis(100));
    world.cancel.cancel(Some(&hung));
    let error = world.finish(ticket).unwrap_err();
    assert_eq!(error.code, "CANCELLED");
    let details = error.details.unwrap();
    assert_eq!(details["effectsMayHaveApplied"], true);
    assert_eq!(details["spaceLost"], true);
    assert_eq!(
        world.code("text", json!({"space": hung})),
        "ENGINE_WORKER_EXITED"
    );
    let status = world.ok("status", json!({"space": hung}));
    assert_eq!(status["phase"], "crashed");
    world.press(&well, "Greet").unwrap();
    world.ok("space.close", json!({"space": hung}));
    world.press(&well, "Greet").unwrap();
}

#[test]
fn m16_an_action_that_stops_when_told_keeps_the_space() {
    let mut world = world();
    let space = world.space();
    let slow = json!({"space": space, "locator": {"role": "button", "name": "Slow"}});
    let ticket = world.start("click", slow);
    std::thread::sleep(Duration::from_millis(100));
    world.cancel.cancel(Some(&space));
    let error = world.finish(ticket).unwrap_err();
    assert_eq!(error.code, "CANCELLED");
    assert_eq!(error.details.unwrap()["spaceLost"], false);
    world.press(&space, "Greet").unwrap();
}

#[test]
fn m16_a_death_or_a_broken_message_ends_the_space_and_nothing_is_repeated() {
    let mut world = world();
    let well = world.space();
    for button in ["Exit", "Oversize", "Unknown", "Garbage"] {
        let space = world.space();
        let error = world.press(&space, button).unwrap_err();
        assert_eq!(error.code, "ENGINE_WORKER_EXITED", "{button}: {error:?}");
        let details = error.details.unwrap();
        assert_eq!(details["effectsMayHaveApplied"], true, "{button}");
        assert_eq!(
            world.code("text", json!({"space": space})),
            "ENGINE_WORKER_EXITED"
        );
        world.press(&well, "Greet").unwrap();
        world.ok("space.close", json!({"space": space}));
    }
    // Two answers to one request: the second goes to nobody.
    let space = world.space();
    world.press(&space, "Duplicate").unwrap();
    let text = world.ok("text", json!({"space": space}));
    assert!(text["text"].as_str().unwrap().contains("Page home"));
    // The page dies, the engine does not: another page brings the space back.
    let _ = world.press(&space, "Crash");
    assert_eq!(
        world.code("text", json!({"space": space})),
        "RENDERER_CRASHED"
    );
    world.ok(
        "navigate",
        json!({"space": space, "url": "http://site.test/back"}),
    );
    let back = json!({"kind": "text", "text": "Page back"});
    world.ok(
        "wait",
        json!({"space": space, "condition": back, "timeoutMs": 5000}),
    );
}

#[test]
fn m16_the_limit_of_spaces_counts_the_ones_opening_and_closing() {
    let mut world = world();
    let opening: Vec<u64> = (0..8)
        .map(|_| world.start("space.create", json!({})))
        .collect();
    let command = world.command("space.create", json!({}));
    let ninth = world.host.try_park(&command, ActivitySource::Socket, None);
    assert!(ninth.unwrap().unwrap_err().message.contains("Maximum 8"));
    for ticket in opening {
        world.finish(ticket).unwrap();
    }
}

#[test]
fn m05_leases_hold_in_every_engine() {
    let mut world = world();
    let space = world.space();
    let lease = world.ok("space.claim", json!({"space": space, "owner": "one"}));
    assert_eq!(
        world.press(&space, "Greet").unwrap_err().code,
        "LEASE_REQUIRED"
    );
    assert_eq!(
        world.code("space.close", json!({"space": space})),
        "LEASE_REQUIRED"
    );
    let greet = json!({"role": "button", "name": "Greet"});
    let click = json!({"space": space, "locator": greet, "lease": lease["lease"]});
    world.ok("click", click);
    let status = world.ok("status", json!({"space": space}));
    assert!(
        !status
            .to_string()
            .contains(lease["lease"].as_str().unwrap())
    );
}

#[test]
fn m07_a_baseline_of_another_engine_is_its_own_error() {
    let mut world = world();
    let space = world.space();
    // SAFETY: no other test of this process reads these variables.
    unsafe { std::env::set_var("NAUTAZ_ARTIFACTS", &world.dir) };
    let shot = world.ok("screenshot", json!({"space": space}));
    assert_eq!(
        (shot["width"].as_u64(), shot["height"].as_u64()),
        (Some(1280), Some(800))
    );
    let expect = |update: bool| {
        json!({"space": space, "timeoutMs": 200, "assert": {
        "kind": "screenshot", "baseline": "home", "updateBaseline": update}})
    };
    world.ok("expect", expect(true));
    world.ok("expect", expect(false));
    let sidecar = std::fs::read_dir(world.dir.join("screenshots/baselines"))
        .or_else(|_| std::fs::read_dir(world.dir.join("baselines")))
        .unwrap()
        .flatten()
        .map(|entry| entry.path())
        .find(|path| path.extension().is_some_and(|ext| ext == "json"))
        .unwrap();
    let mut meta: Value = serde_json::from_slice(&std::fs::read(&sidecar).unwrap()).unwrap();
    assert_eq!(meta["engine"], "test");
    meta.as_object_mut().unwrap().remove("engine");
    std::fs::write(&sidecar, meta.to_string()).unwrap();
    // Without an engine it is an old one: Chromium.
    assert_eq!(
        world.code("expect", expect(false)),
        "EXPECT_BASELINE_ENGINE_MISMATCH"
    );
}
