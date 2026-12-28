use super::preview as cli_preview;
use super::*;
use crate::testkit::{ADAPTER_BYTES, Make, Package, RUNTIME_BYTES, Temp, host, package};
use std::cell::RefCell;

struct Fixture {
    temp: Temp,
    answer: Option<bool>,
    questions: RefCell<Vec<String>>,
    progress: RefCell<Vec<String>>,
}

impl Fixture {
    fn new() -> Self {
        Self {
            temp: Temp::new("cli"),
            answer: None,
            questions: RefCell::default(),
            progress: RefCell::default(),
        }
    }

    fn run(&self, args: &[&str]) -> Outcome {
        let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
        self.with(|context| execute(&args, context))
    }

    fn with<T>(&self, run: impl FnOnce(&mut Context<'_>) -> T) -> T {
        let home = self.temp.0.join("home").display().to_string();
        run(&mut Context {
            host: host(),
            get: &|name| (name == "HOME").then(|| home.clone()),
            health: &|_| Ok(()),
            confirm: &mut |question| {
                self.questions.borrow_mut().push(question.into());
                self.answer
            },
            progress: &mut |_, line| self.progress.borrow_mut().push(line.into()),
            now: 9,
        })
    }

    fn ok(&self, args: &[&str]) -> Value {
        self.run(args)
            .unwrap_or_else(|error| panic!("{args:?}: {error:?}"))
    }

    fn code(&self, args: &[&str]) -> &'static str {
        match self.run(args) {
            Err(Failure::Error(error)) => error.code,
            other => panic!("{args:?}: {other:?}"),
        }
    }

    fn usage(&self, args: &[&str]) {
        assert!(matches!(self.run(args), Err(Failure::Usage(_))), "{args:?}");
    }

    /// The package with its public key written to a file, as arguments.
    fn install_args(&self, package: &Package) -> Vec<String> {
        let (public, _) =
            keys::write_keypair(&package.envelope.with_file_name("key"), &package.key).unwrap();
        vec![
            "install".into(),
            "--from".into(),
            package.envelope.display().to_string(),
            "--pubkey".into(),
            public.display().to_string(),
        ]
    }

    fn install(&self, build: &str) -> Value {
        let args = self.install_args(&package(&self.temp.0, build));
        let mut args: Vec<&str> = args.iter().map(String::as_str).collect();
        args.push("--yes");
        self.ok(&args)
    }

    fn preferences(&self) -> PathBuf {
        self.temp.0.join("home/.config/nautaz/engines.json")
    }
}

#[test]
fn e02_reading_commands_work_before_anything_is_installed_and_create_nothing() {
    let fixture = Fixture::new();
    let list = fixture.ok(&["list"]);
    assert_eq!(list["engines"], json!([]));
    assert_eq!(list["selected"], json!({"headless": null, "desktop": null}));
    assert!(
        list["dir"]
            .as_str()
            .unwrap()
            .ends_with(".local/share/nautaz/engines")
    );
    assert_eq!(fixture.ok(&["path"])["dir"], list["dir"]);
    assert_eq!(
        fixture.ok(&["default"])["defaults"],
        json!({"headless": null, "desktop": null})
    );
    for args in [
        &["path", "chromium"][..],
        &["verify"],
        &["remove", "chromium", "--yes"],
        &["default", "chromium"],
    ] {
        assert_eq!(fixture.code(args), "ENGINE_NOT_INSTALLED", "{args:?}");
    }
    assert!(!fixture.temp.0.join("home").exists());
}

#[test]
fn m09_install_list_verify_path_and_remove() {
    let fixture = Fixture::new();
    let installed = fixture.install("a");
    assert_eq!(installed["outcome"], "installed");
    assert_eq!(installed["buildId"], "a");
    assert!(
        !fixture.progress.borrow().is_empty(),
        "progress is reported apart"
    );
    let list = fixture.ok(&["list"]);
    let build = &list["engines"][0];
    assert_eq!(
        (
            &build["engine"],
            &build["state"],
            &build["active"],
            &build["inUse"]
        ),
        (
            &json!("chromium"),
            &json!("ready"),
            &json!(true),
            &json!(false)
        )
    );
    assert_eq!(build["sizeBytes"], RUNTIME_BYTES + ADAPTER_BYTES);
    assert_eq!(build["components"].as_array().unwrap().len(), 2);
    assert_eq!(installed["components"][0]["role"], "runtime");
    assert_eq!(installed["components"][0]["reused"], false);
    assert_eq!(list["selected"]["headless"]["source"], "recommended");
    let path = fixture.ok(&["path", "chromium"]);
    let dir = PathBuf::from(path["dir"].as_str().unwrap());
    assert!(dir.join("engine.json").is_file());
    assert_eq!(fixture.ok(&["verify"])["verified"][0]["buildId"], "a");
    assert_eq!(
        fixture.ok(&["verify", "chromium", "--build", "a"])["verified"][0]["files"],
        4
    );
    let lease = store::lock_shared(&dir.join("engine.json"))
        .unwrap()
        .unwrap();
    assert_eq!(fixture.ok(&["list"])["engines"][0]["inUse"], true);
    assert_eq!(
        fixture.code(&["remove", "chromium", "--yes"]),
        "ENGINE_IN_USE"
    );
    drop(lease);
    let removed = fixture.ok(&["remove", "chromium", "--yes"]);
    assert_eq!(removed["removed"], json!(["a"]));
    assert_eq!(fixture.ok(&["list"])["engines"], json!([]));
}

#[test]
fn m08_verify_can_check_the_signature_again() {
    let fixture = Fixture::new();
    let mine = fixture.install("a");
    assert_eq!(mine["buildId"], "a");
    let key = fixture.temp.0.join("package-a/key.pub.json");
    let key = key.to_str().unwrap();
    assert!(Path::new(key).is_file(), "{key}");
    assert_eq!(
        fixture.ok(&["verify", "--pubkey", key])["verified"][0]["signature"],
        true
    );
    let other = nautaz_update::keys::generate().unwrap();
    let (other, _) = keys::write_keypair(&fixture.temp.0.join("other"), &other).unwrap();
    assert_eq!(
        fixture.code(&["verify", "--pubkey", other.to_str().unwrap()]),
        "ENGINE_SIGNATURE_INVALID"
    );
}

#[test]
fn m10_changes_need_consent_and_the_question_says_the_size() {
    let mut fixture = Fixture::new();
    let args = fixture.install_args(&package(&fixture.temp.0, "a"));
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    assert_eq!(fixture.code(&args), "CONFIRMATION_REQUIRED");
    fixture.answer = Some(false);
    assert_eq!(fixture.code(&args), "CANCELLED");
    assert_eq!(fixture.ok(&["list"])["engines"], json!([]));
    fixture.answer = Some(true);
    fixture.ok(&args);
    let question = fixture.questions.borrow().last().unwrap().clone();
    assert!(
        ["chromium", "14 B on disk", "12 B on disk"]
            .iter()
            .all(|part| question.contains(part)),
        "{question}"
    );
    // The next one only brings its adapter, and says so.
    let next = package(&fixture.temp.0, "b");
    std::fs::remove_file(&next.runtime).unwrap();
    let args = fixture.install_args(&next);
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    fixture.ok(&args);
    let question = fixture.questions.borrow().last().unwrap().clone();
    assert!(
        question.contains("runtime already installed") && !question.contains("14 B"),
        "{question}"
    );
    fixture.answer = None;
    for command in ["remove", "rollback"] {
        assert_eq!(
            fixture.code(&[command, "chromium"]),
            "CONFIRMATION_REQUIRED"
        );
    }
}

#[test]
fn e08_a_missing_runtime_is_known_before_asking_and_creates_nothing() {
    let fixture = Fixture::new();
    let package = package(&fixture.temp.0, "a");
    std::fs::remove_file(&package.runtime).unwrap();
    let args = fixture.install_args(&package);
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    assert_eq!(fixture.code(&args), "ENGINE_RUNTIME_MISSING");
    assert!(fixture.questions.borrow().is_empty());
    assert!(!fixture.temp.0.join("home").exists());
}

#[test]
fn e08_rollback_swaps_the_two_builds() {
    let fixture = Fixture::new();
    fixture.usage(&["rollback"]);
    let back = ["rollback", "chromium", "--yes"];
    assert_eq!(fixture.code(&back), "ENGINE_NOT_INSTALLED");
    fixture.install("a");
    assert_eq!(fixture.code(&back), "ENGINE_NO_PREVIOUS");
    fixture.install("b");
    let report = fixture.ok(&back);
    assert_eq!(
        (&report["outcome"], &report["buildId"], &report["previous"]),
        (&json!("rolledBack"), &json!("a"), &json!("b"))
    );
    assert_eq!(fixture.ok(&["path", "chromium"])["buildId"], "a");
}

#[test]
fn m08_without_a_key_only_a_release_of_nautaz_and_there_is_no_bypass() {
    let fixture = Fixture::new();
    let package = package(&fixture.temp.0, "a");
    let envelope = package.envelope.to_str().unwrap();
    // Spec 059: without `--pubkey`, only the release keys inside Nautaz.
    let args = ["install", "--from", envelope, "--yes"];
    assert_eq!(fixture.code(&args), "ENGINE_SIGNATURE_INVALID");
    fixture.usage(&["install", "--from", envelope, "--yes", "--allow-unsigned"]);
    fixture.usage(&["install", "chromium", "--yes"]);
    fixture.usage(&["install"]);
    fixture.usage(&[]);
    fixture.usage(&["download"]);
    fixture.usage(&["remove"]);
    fixture.usage(&["remove", "gecko", "--yes"]);
    fixture.usage(&["default", "chromium", "--unset"]);
    fixture.usage(&["default", "chromium", "--mode", "kiosk"]);
    // The archive alone says nothing about who made it.
    let mut args = fixture.install_args(&package);
    args[2] = package.adapter.display().to_string();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let Err(Failure::Usage(message)) = fixture.run(&args) else {
        panic!("an archive was accepted");
    };
    assert!(message.contains(".signed.json"), "{message}");
}

#[test]
fn m12_default_is_per_mode_and_removal_clears_it() {
    let fixture = Fixture::new();
    fixture.install("a");
    let set = fixture.ok(&["default", "chromium", "--mode", "headless"]);
    assert_eq!(
        set["defaults"],
        json!({"headless": "chromium", "desktop": null})
    );
    assert_eq!(
        fixture.ok(&["list"])["selected"]["headless"]["source"],
        "preference"
    );
    let set = fixture.ok(&["default", "chromium"]);
    assert_eq!(set["defaults"]["desktop"], "chromium");
    let set = fixture.ok(&["default", "--unset", "--mode", "desktop"]);
    assert_eq!(
        set["defaults"],
        json!({"headless": "chromium", "desktop": null})
    );
    // An engine that cannot be used is not a valid choice.
    assert_eq!(
        fixture.code(&["default", "firefox"]),
        "ENGINE_NOT_INSTALLED"
    );
    let removed = fixture.ok(&["remove", "chromium", "--yes"]);
    assert_eq!(removed["clearedDefaults"], json!(["headless"]));
    assert_eq!(
        fixture.ok(&["default"])["defaults"]["headless"],
        Value::Null
    );
}

#[test]
fn m12_removing_one_of_two_builds_keeps_the_default() {
    let fixture = Fixture::new();
    fixture.install("a");
    fixture.install("b");
    fixture.ok(&["default", "chromium"]);
    let removed = fixture.ok(&["remove", "chromium", "--build", "b", "--yes"]);
    assert_eq!(
        (&removed["active"], &removed["clearedDefaults"]),
        (&json!("a"), &json!([]))
    );
    assert_eq!(fixture.ok(&["default"])["defaults"]["headless"], "chromium");
}

#[test]
fn m03_corrupt_preferences_are_reported_and_choosing_again_keeps_a_copy() {
    let fixture = Fixture::new();
    fixture.install("a");
    let path = fixture.preferences();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, "{broken").unwrap();
    assert_eq!(fixture.code(&["default"]), "ENGINE_PREFERENCES_INVALID");
    assert_eq!(fixture.code(&["list"]), "ENGINE_PREFERENCES_INVALID");
    fixture.ok(&["default", "chromium"]);
    let copy = path.with_file_name("engines.json.invalid");
    assert_eq!(std::fs::read_to_string(copy).unwrap(), "{broken");
    // Removing must be possible whatever the preferences say.
    std::fs::write(&path, "{broken").unwrap();
    fixture.ok(&["remove", "chromium", "--yes"]);
}

#[test]
fn e05_list_explains_why_a_build_cannot_run() {
    let fixture = Fixture::new();
    fixture.install("a");
    let args = ["list".to_string()];
    let home = fixture.temp.0.join("home").display().to_string();
    let newer = Host {
        nautaz_version: "0.11.0".into(),
        ..host()
    };
    let list = execute(
        &args,
        &mut Context {
            host: newer,
            get: &|name| (name == "HOME").then(|| home.clone()),
            health: &|_| Ok(()),
            confirm: &mut |_| None,
            progress: &mut |_, _| {},
            now: 0,
        },
    )
    .unwrap();
    assert_eq!(list["engines"][0]["state"], "versionMismatch");
    let reason = list["engines"][0]["reason"].as_str().unwrap();
    assert!(
        [
            "0.10.0",
            "0.11.0",
            "nautaz engines install chromium (it downloads only the small adapter"
        ]
        .iter()
        .all(|part| reason.contains(part)),
        "{reason}"
    );
    assert_eq!(
        list["selected"]["headless"]["error"]["code"],
        "ENGINE_VERSION_MISMATCH"
    );
}

#[test]
fn e05_sign_writes_an_envelope_install_accepts() {
    let fixture = Fixture::new();
    let made = package(&fixture.temp.0, "a");
    let trusted = [made.key.verifying_key()];
    let verified = descriptor::verify(&std::fs::read(&made.envelope).unwrap(), &trusted).unwrap();
    let plain = fixture.temp.0.join("plain.json");
    std::fs::write(&plain, verified.payload).unwrap();
    let (public, secret) = keys::write_keypair(&fixture.temp.0.join("k"), &made.key).unwrap();
    std::fs::remove_file(&made.envelope).unwrap();
    let text = |path: &Path| path.to_str().unwrap().to_string();
    let out = text(&made.envelope);
    fixture.ok(&[
        "sign",
        &text(&plain),
        "--key",
        &text(&secret),
        "--out",
        &out,
    ]);
    fixture.ok(&[
        "install",
        "--from",
        &out,
        "--pubkey",
        &text(&public),
        "--yes",
    ]);
}

#[test]
fn m15_the_preview_says_what_will_be_installed_and_writes_nothing() {
    let fixture = Fixture::new();
    let first = package(&fixture.temp.0, "a");
    let args = fixture.install_args(&first);
    let (envelope, key) = (Path::new(&args[2]), Path::new(&args[4]));
    let preview = |envelope: &Path, key: &Path| {
        fixture.with(|context| cli_preview(envelope, Some(key), context))
    };
    let (kept, shown) = preview(envelope, key).unwrap();
    assert_eq!(shown["buildId"], "a");
    assert_eq!(shown["keyId"], json!(kept.verified.key_id));
    assert_eq!(shown["active"], Value::Null);
    let parts = shown["components"].as_array().unwrap();
    assert!(parts.iter().all(|part| part["reused"] == false));
    let sizes: u64 = parts.iter().map(|p| p["sizeBytes"].as_u64().unwrap()).sum();
    assert_eq!(shown["neededBytes"], sizes);
    assert!(shown["freeBytes"].as_u64().unwrap() > 0);
    assert!(!fixture.temp.0.join("home").exists(), "nothing written");

    // What was shown is what gets installed, even if the file is replaced meanwhile.
    std::fs::write(envelope, b"{}").unwrap();
    let report = fixture
        .with(|context| install_previewed(&kept, context))
        .unwrap();
    assert_eq!(report["buildId"], "a");

    let second = package(&fixture.temp.0, "b");
    let args = fixture.install_args(&second);
    let (_, shown) = preview(Path::new(&args[2]), Path::new(&args[4])).unwrap();
    assert_eq!(shown["active"], "a");
    assert_eq!(shown["components"][0]["reused"], true);
    assert_eq!(shown["components"][1]["reused"], false);
}

#[test]
fn m15_the_preview_refuses_other_keys_and_missing_files() {
    let fixture = Fixture::new();
    let package = package(&fixture.temp.0, "a");
    let args = fixture.install_args(&package);
    let other = fixture.temp.0.join("other");
    std::fs::create_dir(&other).unwrap();
    let (stranger, _) =
        keys::write_keypair(&other.join("key"), &keys::generate().unwrap()).unwrap();
    for (envelope, key, code) in [
        (
            Path::new(&args[2]),
            stranger.as_path(),
            "ENGINE_SIGNATURE_INVALID",
        ),
        (
            Path::new(&args[2]),
            Path::new("/none"),
            "ENGINE_KEY_INVALID",
        ),
        (
            Path::new(&args[2]),
            Path::new(&args[2]),
            "ENGINE_KEY_INVALID",
        ),
        (
            Path::new("/none"),
            Path::new(&args[4]),
            "ENGINE_SIGNATURE_INVALID",
        ),
    ] {
        match fixture.with(|context| cli_preview(envelope, Some(key), context)) {
            Err(Failure::Error(error)) => assert_eq!(error.code, code, "{error}"),
            other => panic!("{envelope:?} {key:?}: {other:?}"),
        }
    }
}

fn install_firefox(fixture: &Fixture, build: &str) -> Value {
    let args = fixture.install_args(&Make::firefox(build).write(&fixture.temp.0));
    let mut args: Vec<&str> = args.iter().map(String::as_str).collect();
    args.push("--yes");
    fixture.ok(&args)
}

#[test]
fn m12_a_default_without_a_mode_takes_the_modes_the_engine_has() {
    let fixture = Fixture::new();
    install_firefox(&fixture, "f");
    // Without an engine for the window, Firefox does not become it.
    let changed = fixture.ok(&["default", "firefox"]);
    assert_eq!(
        changed["defaults"],
        json!({"headless": "firefox", "desktop": null})
    );
    assert_eq!(changed["unchanged"], json!(["desktop"]));
    for args in [
        &["default", "firefox", "--mode", "desktop"][..],
        &["default", "firefox", "--mode=desktop"],
    ] {
        assert_eq!(fixture.code(args), "ENGINE_MODE_UNSUPPORTED");
    }
    fixture.install("c");
    let changed = fixture.ok(&["default", "chromium"]);
    assert_eq!(
        changed["defaults"],
        json!({"headless": "chromium", "desktop": "chromium"})
    );
    assert_eq!(changed["unchanged"], json!([]));
    let changed = fixture.ok(&["default", "firefox"]);
    assert_eq!(
        changed["defaults"],
        json!({"headless": "firefox", "desktop": "chromium"})
    );
    let removed = fixture.ok(&["remove", "firefox", "--yes"]);
    assert_eq!(removed["clearedDefaults"], json!(["headless"]));
    assert_eq!(fixture.ok(&["list"])["engines"][0]["engine"], "chromium");
}

#[test]
fn m15_both_engines_live_together_and_the_question_says_whose_files_they_are() {
    let fixture = Fixture::new();
    fixture.install("c");
    let signed = Make::firefox("f").write(&fixture.temp.0);
    let args = fixture.install_args(&signed);
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    assert_eq!(fixture.code(&args), "CONFIRMATION_REQUIRED");
    let question = fixture.questions.borrow().last().unwrap().clone();
    for part in ["firefox 162.0.2", "https://www.mozilla.org/MPL/2.0/"] {
        assert!(question.contains(part), "{question}");
    }
    fixture.ok(&[&args[..], &["--yes"]].concat());
    let list = fixture.ok(&["list"]);
    let names: Vec<_> = list["engines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| &e["engine"])
        .collect();
    assert_eq!(names, ["chromium", "firefox"]);
    assert_eq!(list["engines"][1]["state"], "ready");
    assert_eq!(list["selected"]["headless"]["engine"], "chromium");
    assert_eq!(
        fixture.ok(&["verify"])["verified"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(fixture.ok(&["path", "firefox"])["buildId"], "f");
    // The archives are named by the descriptor, whatever they are compressed with.
    let archive = signed.runtime.display().to_string();
    fixture.usage(&["install", "--from", &archive]);
}

#[test]
fn m15_engines_to_download_are_named_and_nothing_else_reaches_the_network() {
    let read = |line: &str| {
        let args: Vec<String> = line.split_whitespace().map(str::to_owned).collect();
        published(&args)
    };
    let (chromium, firefox) = (EngineName::Chromium, EngineName::Firefox);
    assert_eq!(read("install firefox"), Some((vec![firefox], false)));
    assert_eq!(
        read("install chromium --yes firefox chromium"),
        Some((vec![chromium, firefox], true))
    );
    for line in [
        "",
        "install",
        "install --yes",
        "install gecko",
        "install firefox gecko",
        "install --from x firefox",
        "verify firefox",
    ] {
        assert_eq!(read(line), None, "{line}");
    }
}
