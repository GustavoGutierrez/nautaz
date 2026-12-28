use super::*;

fn build(id: &str, active: bool, previous: bool, in_use: bool) -> Value {
    json!({"engine": "chromium", "buildId": id, "version": "154.0.34+g1+chromium-154.0.8037.98",
        "modes": ["headless", "desktop"], "active": active, "previous": previous,
        "state": "ready", "reason": null, "inUse": in_use, "sizeBytes": 10})
}

fn list(builds: &[Value], next: Option<&str>, running: Option<&str>) -> Engines {
    Engines::parse(&json!({
        "manage": "managed",
        "dir": "/e",
        "engines": builds,
        "defaults": {"headless": null, "desktop": "chromium"},
        "selected": {
            "headless": null,
            "desktop": next.map(|id| json!({"engine": "chromium", "buildId": id})),
        },
        "running": running.map(|id| json!({"engine": "chromium", "buildId": id, "version": "1"})),
    }))
}

#[test]
fn m18_nothing_installed_offers_only_to_install() {
    let engines = list(&[], None, None);
    let actions = engines.actions(CHROMIUM, false);
    assert_eq!(actions.install, Availability::Enabled);
    assert_eq!(
        actions.set_default,
        Availability::Disabled(K::WhyNotInstalled)
    );
    for hidden in [actions.verify, actions.rollback, actions.remove] {
        assert_eq!(hidden, Availability::Hidden);
    }
    assert_eq!(engines.restart(), None);
    assert_eq!(engines.missing(), K::NeedsEngine);
}

#[test]
fn e17_a_person_who_had_chromium_inside_is_told_where_it_went_until_it_is_installed() {
    let mut engines = list(&[], None, None);
    assert!(engines.isolates && !engines.from_full);
    assert_eq!(engines.before_installing(), K::EmptyBody);
    engines.from_full = true;
    assert_eq!(engines.before_installing(), K::FromFull);
    let mut engines = list(&[build("a", true, false, false)], Some("a"), None);
    engines.from_full = true;
    assert!(!engines.lost_chromium());
}

#[test]
fn e18_without_isolation_chromium_is_explained_and_no_restart_is_offered() {
    let mut engines = list(&[build("a", true, false, false)], Some("a"), None);
    engines.isolates = false;
    assert_eq!(engines.restart(), None);
    assert_eq!(engines.missing(), K::NeedsRepair);
    assert_eq!(engines.before_installing(), K::FailSandbox);
    let line = "ENGINE_SANDBOX_UNAVAILABLE: this system";
    assert_eq!(Failure::from_line(line).key(), K::FailSandbox);
}

#[test]
fn n02_a_restart_is_offered_only_when_the_next_start_differs() {
    let one = [build("a", true, false, false)];
    assert_eq!(list(&one, Some("a"), None).restart(), Some(Restart::First));
    assert_eq!(list(&one, Some("a"), None).missing(), K::NeedsRestart);
    assert_eq!(list(&one, Some("a"), Some("a")).restart(), None);
    let two = [
        build("a", false, true, true),
        build("b", true, false, false),
    ];
    assert_eq!(
        list(&two, Some("b"), Some("a")).restart(),
        Some(Restart::Switch)
    );
    // An engine that would not start is not a reason to restart.
    assert_eq!(list(&one, None, None).restart(), None);
    assert_eq!(list(&one, None, None).missing(), K::NeedsRepair);
}

#[test]
fn m12_an_engine_in_use_is_not_removed_and_says_by_whom() {
    let remove = |engines: &Engines| engines.actions(CHROMIUM, false).remove;
    let used = [build("a", true, false, true)];
    assert_eq!(
        remove(&list(&used, Some("a"), Some("a"))),
        Availability::Disabled(K::WhyUsedHere)
    );
    assert_eq!(
        remove(&list(&used, Some("a"), None)),
        Availability::Disabled(K::WhyUsedElsewhere)
    );
    assert_eq!(
        remove(&list(&[build("a", true, false, false)], Some("a"), None)),
        Availability::Enabled
    );
    // Removing the engine takes both builds; the free previous one can go on its own.
    let two = [
        build("a", false, true, false),
        build("b", true, false, true),
    ];
    let engines = list(&two, Some("b"), Some("b"));
    assert_eq!(remove(&engines), Availability::Disabled(K::WhyUsedHere));
    assert_eq!(
        engines.actions(CHROMIUM, false).remove_previous,
        Availability::Enabled
    );
    assert_eq!(
        engines.actions(CHROMIUM, false).rollback,
        Availability::Enabled
    );
}

#[test]
fn m09_one_operation_at_a_time() {
    let engines = list(&[build("a", true, false, false)], Some("a"), None);
    let actions = engines.actions(CHROMIUM, true);
    for action in [
        actions.install,
        actions.verify,
        actions.remove,
        actions.set_default,
    ] {
        assert_eq!(action, Availability::Disabled(K::WhyBusy));
    }
}

#[test]
fn m15_the_full_package_shows_chromium_and_changes_nothing() {
    let engines = Engines::parse(&json!({
        "manage": "included", "engines": [],
        "running": {"engine": "chromium", "version": "154.0.34+g1+chromium-154.0.8037.98"},
    }));
    assert_eq!(engines.manage, Manage::Included);
    assert_eq!(engines.actions(CHROMIUM, false), Actions::hidden());
    assert_eq!(engines.restart(), None);
    assert_eq!(
        short_version(&engines.running.unwrap().version),
        "154.0.8037.98"
    );
}

#[test]
fn m15_a_damaged_engine_cannot_be_the_default() {
    let mut damaged = build("a", true, false, false);
    damaged["state"] = json!("incomplete");
    let engines = list(&[damaged], None, None);
    let actions = engines.actions(CHROMIUM, false);
    assert_eq!(actions.set_default, Availability::Disabled(K::WhyNotReady));
    assert_eq!(actions.install, Availability::Enabled);
    assert_eq!(actions.remove, Availability::Enabled);
}

#[test]
fn m15_the_preview_shows_parts_space_and_key() {
    let shown = json!({
        "preview": 7, "engine": "chromium", "version": "154.0.34+g1+chromium-154.0.8037.98", "buildId": "b",
        "keyId": "ed25519:abc", "modes": ["headless", "desktop"],
        "components": [
            {"role": "runtime", "sizeBytes": 300_000_000u64, "reused": true},
            {"role": "adapter", "sizeBytes": 50_000_000u64, "reused": false},
        ],
        "neededBytes": 50_000_000u64, "freeBytes": 40_000_000u64, "active": "a",
    });
    let preview = Preview::parse(&shown).unwrap();
    assert!(!preview.fits());
    let lines = preview.lines(Locale::Es);
    let value = |label: &str| {
        let found = lines.iter().find(|(name, _)| name == label);
        found.unwrap_or_else(|| panic!("{label}")).1.clone()
    };
    assert_eq!(value("Versión"), "154.0.8037.98");
    assert_eq!(value("Navegador Chromium"), "ya instalado, se reutiliza");
    assert!(value("Adaptador de Nautaz").ends_with("en disco"));
    assert_eq!(value("Firmado con la clave"), "ed25519:abc");
    // An answer without the review's number cannot be installed.
    let mut incomplete = shown;
    incomplete["preview"] = Value::Null;
    assert_eq!(Preview::parse(&incomplete), None);
}

#[test]
fn m15_every_code_has_words_and_in_use_names_this_window() {
    let failure =
        |code: &str, here| Failure::parse(&json!({"code": code, "message": "m"}), CHROMIUM, here);
    assert_eq!(failure("ENGINE_IN_USE", false).key(), K::FailInUse);
    assert_eq!(failure("ENGINE_IN_USE", true).key(), K::FailInUseHere);
    assert_eq!(
        failure("ENGINE_SIGNATURE_INVALID", false).key(),
        K::FailSignature
    );
    assert_eq!(failure("ANYTHING_NEW", false).key(), K::FailOther);
    let started = Failure::from_line("ENGINE_VERSION_MISMATCH: the engine is for 1: 2");
    assert_eq!(started.key(), K::FailVersion);
    assert_eq!(
        started.detail(),
        "ENGINE_VERSION_MISMATCH: the engine is for 1: 2"
    );
}

#[test]
fn m15_phases_of_the_manager_are_shown_in_order() {
    let phases = [
        "waiting",
        "verifying",
        "extracting",
        "testing",
        "activating",
    ];
    let keys: Vec<K> = phases
        .iter()
        .filter_map(|name| Work::Install.phase(name))
        .collect();
    assert_eq!(
        keys,
        [
            K::PhaseWaiting,
            K::PhaseVerifying,
            K::PhaseExtracting,
            K::PhaseTesting,
            K::PhaseActivating
        ]
    );
    assert_eq!(Work::Install.phase("unknown"), None);
}

fn firefox(in_use: bool) -> Value {
    json!({"engine": "firefox", "buildId": "f", "version": "162.0.2", "modes": ["headless"],
        "active": true, "previous": false, "state": "ready", "reason": null, "inUse": in_use,
        "sizeBytes": 10})
}

#[test]
fn m15_each_engine_has_its_own_state_and_actions() {
    let engines = list(
        &[build("a", true, false, true), firefox(false)],
        Some("a"),
        Some("a"),
    );
    assert_eq!(engines.active(FIREFOX).unwrap().id, "f");
    let actions = engines.actions(FIREFOX, false);
    assert_eq!(actions.remove, Availability::Enabled);
    assert_eq!(actions.verify, Availability::Enabled);
    // Installing Firefox never asks for a restart: it runs in a process of its own.
    assert_eq!(engines.restart(), None);
    let used = list(
        &[build("a", true, false, true), firefox(true)],
        Some("a"),
        Some("a"),
    );
    assert_eq!(
        used.actions(FIREFOX, false).remove,
        Availability::Disabled(K::WhyUsedSpace)
    );
    assert_eq!(
        used.actions(CHROMIUM, false).remove,
        Availability::Disabled(K::WhyUsedHere)
    );
}

#[test]
fn m12_an_engine_is_a_default_only_where_it_works() {
    let both = list(
        &[build("a", true, false, false), firefox(false)],
        Some("a"),
        None,
    );
    assert_eq!(both.choices("headless"), [CHROMIUM, FIREFOX]);
    assert_eq!(both.choices("desktop"), [CHROMIUM]);
    let only = list(&[firefox(false)], None, None);
    assert_eq!(only.choices("headless"), [FIREFOX]);
    // The saved choice stays visible although it is not installed.
    assert_eq!(only.choices("desktop"), [CHROMIUM]);
    assert_eq!(only.missing(), K::NeedsChromium);
}

#[test]
fn m15_the_review_of_firefox_says_who_serves_it() {
    let shown = json!({
        "preview": 7, "engine": "firefox", "version": "162.0.2", "buildId": null,
        "keyId": "ed25519:abc", "modes": ["headless"], "licenseUrl": "https://l",
        "components": [{"role": "runtime", "sizeBytes": 300_000_000u64, "reused": false}],
        "origins": [{"host": "archive.mozilla.org", "bytes": 93_000_000u64}],
        "neededBytes": 300_000_000u64, "downloadBytes": 93_000_000u64, "active": null,
    });
    let lines = Preview::parse(&shown).unwrap().lines(Locale::Es);
    let all = format!("{lines:?}");
    for part in [
        "Navegador Firefox",
        "archive.mozilla.org",
        "https://l",
        "pruebas y servidor",
    ] {
        assert!(all.contains(part), "{part}: {all}");
    }
    assert!(
        !all.contains("Chromium") && !all.contains("ventana"),
        "{all}"
    );
    let mut unknown = shown;
    unknown["engine"] = json!("gecko");
    assert_eq!(Preview::parse(&unknown), None);
}

#[test]
fn m15_every_sentence_names_the_engine_it_is_about() {
    for locale in [Locale::Es, Locale::En] {
        let result = json!({"outcome": "installed", "freedBytes": 1});
        for work in [
            Work::Install,
            Work::Remove,
            Work::RemovePrevious,
            Work::Default,
        ] {
            for engine in ENGINES {
                let text = work.done(locale, engine, &result).unwrap();
                assert!(!text.contains('{'), "{text}");
                let other = ENGINES.into_iter().find(|it| *it != engine).unwrap();
                assert!(!text.contains(title(other)), "{text}");
            }
        }
        let error = json!({"code": "UPDATE_NOT_PUBLISHED", "message": "m"});
        let text = Failure::parse(&error, FIREFOX, false).text(locale);
        assert!(
            text.contains("Firefox") && !text.contains("Chromium"),
            "{text}"
        );
    }
    let error = json!({"code": "ENGINE_IN_USE", "message": "m"});
    let failure = Failure::parse(&error, FIREFOX, false);
    assert_eq!(failure.key(), K::WhyUsedSpace);
}
