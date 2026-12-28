use super::*;
use EngineName::{Chromium, Firefox, Servo, Test, Webkit};

fn defaults(
    serve: Option<EngineName>,
    env: Option<EngineName>,
    preference: Option<EngineName>,
) -> EngineDefaults {
    EngineDefaults {
        serve,
        env,
        preference: preference.map(Ok),
    }
}

fn command(method: &str, params: Value) -> Command {
    serde_json::from_value(json!({"method": method, "params": params})).unwrap()
}

#[test]
fn m01_precedence_table() {
    let installed = [Chromium, Firefox, Webkit, Servo];
    let all = defaults(Some(Webkit), Some(Servo), Some(Chromium));
    let pick =
        |request, defaults: &EngineDefaults| select_engine(request, defaults, &installed).unwrap();
    assert_eq!(pick(Some(Firefox), &all), (Firefox, EngineSource::Request));
    assert_eq!(pick(None, &all), (Webkit, EngineSource::Serve));
    let no_serve = defaults(None, Some(Servo), Some(Firefox));
    assert_eq!(pick(None, &no_serve), (Servo, EngineSource::Env));
    let only_preference = defaults(None, None, Some(Firefox));
    assert_eq!(
        pick(None, &only_preference),
        (Firefox, EngineSource::Preference)
    );
    assert_eq!(
        pick(None, &EngineDefaults::default()),
        (Chromium, EngineSource::Recommended)
    );
}

#[test]
fn m18_without_a_choice_only_chromium_is_implicit() {
    let none = EngineDefaults::default();
    assert_eq!(
        select_engine(None, &none, &[]).unwrap_err().code,
        ENGINE_NOT_INSTALLED
    );
    let error = select_engine(None, &none, &[Firefox, Servo]).unwrap_err();
    assert_eq!(error.code, ENGINE_NOT_SELECTED);
    assert!(error.message.contains("firefox, servo"), "{error}");
    assert_eq!(error.details.unwrap()["installed"][1], "servo");
}

#[test]
fn m03_a_missing_engine_is_never_replaced() {
    for (request, defaults) in [
        (Some(Firefox), EngineDefaults::default()),
        (None, defaults(Some(Firefox), None, None)),
        (None, defaults(None, Some(Firefox), None)),
        (None, defaults(None, None, Some(Firefox))),
    ] {
        let error = select_engine(request, &defaults, &[Chromium]).unwrap_err();
        assert_eq!(error.code, ENGINE_NOT_INSTALLED);
        assert!(error.message.contains("firefox"), "{error}");
    }
    let error = select_engine(Some(Chromium), &EngineDefaults::default(), &[Servo]).unwrap_err();
    assert_eq!(error.code, ENGINE_NOT_INSTALLED);
    assert_eq!(parse_engine("gecko").unwrap_err().code, ENGINE_UNKNOWN);
}

#[test]
fn m01_a_damaged_preference_only_matters_when_it_decides() {
    let damaged = EngineDefaults {
        preference: Some(Err(CommandError::new("ENGINE_PREFERENCES_INVALID", "x"))),
        ..Default::default()
    };
    assert_eq!(
        select_engine(Some(Chromium), &damaged, &[Chromium]).unwrap(),
        (Chromium, EngineSource::Request)
    );
    assert_eq!(
        select_engine(None, &damaged, &[Chromium]).unwrap_err().code,
        "ENGINE_PREFERENCES_INVALID"
    );
}

#[test]
fn m02_reusing_a_space_of_another_engine_or_build_is_a_mismatch() {
    let status = json!({"engine": "test", "engineBuild": "b1"});
    check_engine_reuse(&status, None, None).unwrap();
    check_engine_reuse(&status, Some(Test), None).unwrap();
    check_engine_reuse(&status, Some(Test), Some("b1")).unwrap();
    for (engine, build) in [(Chromium, None), (Test, Some("b2"))] {
        let error = check_engine_reuse(&status, Some(engine), build).unwrap_err();
        assert_eq!(error.code, ENGINE_MISMATCH);
    }
    check_engine_reuse(&json!({}), Some(Chromium), None).unwrap();
}

/// The wire names come from serde itself, so a new command cannot be forgotten.
#[test]
fn m04_every_command_is_classified() {
    let error = serde_json::from_value::<Command>(json!({"method": "?", "params": {}}))
        .unwrap_err()
        .to_string();
    let mut wire: Vec<&str> = error
        .split("expected one of ")
        .nth(1)
        .unwrap()
        .split(", ")
        .map(|name| name.trim_matches('`'))
        .collect();
    let mut table: Vec<&str> = COMMANDS.iter().map(|(name, _)| *name).collect();
    wire.sort_unstable();
    table.sort_unstable();
    assert_eq!(table, wire, "classify the new command in COMMANDS");
}

#[test]
fn m04_support_by_engine() {
    let of = |engine| {
        let identity = EngineIdentity {
            name: engine,
            version: "1".into(),
            build: "b".into(),
        };
        engine_capability(&identity, "executor", &["headless"], &["record"])
    };
    let chromium = of(Chromium);
    assert_eq!(chromium["commands"]["pdf"], "verified");
    assert_eq!(chromium["commands"]["record"], "unsupported");
    assert_eq!(chromium["commands"].as_object().unwrap().len(), 73);
    let test = of(Test);
    assert_eq!(test["commands"]["navigate"], "verified");
    assert_eq!(test["commands"]["pdf"], "unsupported");
    assert_eq!(test["commands"]["login"], "unsupported");
    assert_eq!(test["sensitiveData"], false);
    // Known but not certified: said, not promised.
    assert_eq!(of(Webkit)["commands"]["navigate"], "unknown");
    // Spec 047: `examples/e2e_s3_firefox047.py` runs each of these in a real Firefox.
    let firefox = of(Firefox);
    for command in [
        "navigate",
        "viewport",
        "click",
        "type",
        "press",
        "fill",
        "clear",
        "screenshot",
        "find",
        "text",
        "expect",
        "wait",
    ] {
        assert_eq!(firefox["commands"][command], "verified", "{command}");
    }
    assert_eq!(firefox["commands"]["reload"], "unsupported");
    assert_eq!(firefox["sensitiveData"], false);
}

#[test]
fn m04_what_an_engine_lacks_is_refused_by_name() {
    for (command, what) in [
        (command("pdf", json!({"space": "s"})), "pdf"),
        (
            command("screenshot", json!({"space": "s", "mode": "fullPage"})),
            "fullPage",
        ),
        (
            command(
                "wait",
                json!({"space": "s", "condition": {"kind": "all", "conditions": [{"kind": "networkQuiet"}]}}),
            ),
            "networkQuiet",
        ),
        (
            command(
                "find",
                json!({"space": "s", "locator": {"role": "button"}, "mode": "ax"}),
            ),
            "ax",
        ),
        (
            command("click", json!({"space": "s", "ref": "f2:r3"})),
            "frame",
        ),
    ] {
        let error = check_engine_command(Test, &command).unwrap_err();
        assert_eq!(error.code, ENGINE_CAPABILITY_UNSUPPORTED);
        assert!(error.message.contains(what), "{error}");
        check_engine_command(Chromium, &command).unwrap();
    }
    let click = command("click", json!({"space": "s", "ref": "r3"}));
    assert_eq!(
        check_engine_command(Test, &click).unwrap(),
        [ExecutorOp::Probe, ExecutorOp::Input]
    );
}

#[test]
fn m06_sensitive_data_is_refused_in_every_uncertified_engine() {
    for engine in [Firefox, Webkit, Servo, Test] {
        for command in [
            command("login", json!({"space": "s", "credential": "shop"})),
            command(
                "fill",
                json!({"space": "s", "credential": "shop", "field": "password"}),
            ),
            command(
                "cookies",
                json!({"action": "import", "space": "s", "domains": ["a.com"]}),
            ),
            command("state", json!({"action": "load", "path": "/tmp/s.json"})),
            command("storage", json!({"space": "s", "action": "list"})),
            command("space.create", json!({"profile": "qa"})),
        ] {
            let error = check_engine_command(engine, &command).unwrap_err();
            assert_eq!(error.code, ENGINE_CAPABILITY_UNSUPPORTED, "{command:?}");
            assert_eq!(error.details.unwrap()["sensitiveData"], true);
        }
    }
}

#[test]
fn m01_create_validates_the_engine_name() {
    command("space.create", json!({"engine": "firefox"}))
        .validate()
        .unwrap();
    let code = |params| command("space.create", params).validate().unwrap_err().code;
    assert_eq!(code(json!({"engine": "gecko"})), ENGINE_UNKNOWN);
    assert_eq!(code(json!({"engineBuild": "b"})), "INVALID_ARGUMENT");
    // A request without engine keeps its old wire form (evidence, logs).
    let wire = serde_json::to_value(command("space.create", json!({}))).unwrap();
    assert!(wire["params"].get("engine").is_none());
}

#[test]
fn m04_nobody_is_asked_to_take_over_a_page_that_is_not_shown() {
    let ask = |extra: bool| {
        let params = json!({"space": "s", "reason": "CAPTCHA", "allowHeadless": extra});
        check_engine_command(Test, &command("handoff", params))
    };
    assert_eq!(ask(false).unwrap_err().code, ENGINE_CAPABILITY_UNSUPPORTED);
    ask(true).unwrap();
    let status = command("handoff", json!({"space": "s", "action": "status"}));
    check_engine_command(Test, &status).unwrap();
}
