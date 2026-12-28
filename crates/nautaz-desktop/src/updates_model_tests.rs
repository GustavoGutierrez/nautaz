use super::*;
use serde_json::json;

fn found(extra: Value) -> Value {
    let mut result = json!({
        "current": "0.11.0", "latest": "0.12.0", "available": true, "skipped": false,
        "notes": {"en": "https://n/en"}, "page": "https://n/d",
        "install": {"ready": true}, "downloadBytes": 1048576,
    });
    for (name, value) in extra.as_object().unwrap() {
        result[name] = value.clone();
    }
    json!({"ok": true, "result": result})
}

fn offer(extra: Value) -> Offer {
    Offer::parse(&found(extra)["result"]).unwrap()
}

fn refused(code: &str) -> Value {
    json!({"ok": false, "error": {"code": code, "message": "m"}})
}

#[test]
fn a02_a_failed_automatic_check_says_nothing_and_a_manual_one_does() {
    let offline = refused("UPDATE_OFFLINE");
    assert_eq!(checked(false, State::Idle, &offline), (State::Idle, false));
    let (state, opens) = checked(true, State::Idle, &offline);
    assert!(!opens);
    let State::CheckFailed(failure) = state else {
        panic!("{state:?}")
    };
    assert_eq!(failure.key(), K::FailOffline);
    // Turned off is neither up to date nor a failure.
    let off = json!({"ok": true, "result": {"off": "setting"}});
    assert_eq!(checked(false, State::Idle, &off), (State::Idle, false));
}

#[test]
fn a05_the_card_opens_once_for_each_version_and_never_for_a_skipped_one() {
    let (state, opens) = checked(false, State::Idle, &found(json!({})));
    assert!(opens);
    // The next day: closed with «Ahora no», it stays closed.
    let (state, opens) = checked(false, state, &found(json!({})));
    assert!(!opens);
    let (_, opens) = checked(false, state.clone(), &found(json!({"latest": "0.13.0"})));
    assert!(opens);
    let skipped = found(json!({"skipped": true}));
    assert!(!checked(false, State::Idle, &skipped).1);
    assert!(checked(true, State::Idle, &skipped).1, "asked for");
    let none = json!({"ok": true, "result": {"available": false}});
    assert_eq!(checked(true, state, &none), (State::UpToDate, false));
}

#[test]
fn a05_a_check_never_takes_away_an_install_or_its_result() {
    let offer = offer(json!({}));
    let failure = Failure::parse(&json!({"code": "X"}));
    assert!(!State::Ready(offer.clone()).may_check(true));
    assert!(!State::Checking { manual: false }.may_check(true));
    assert!(!State::Failed(offer.clone(), failure.clone()).may_check(false));
    assert!(State::Failed(offer.clone(), failure).may_check(true));
    assert!(State::Available(offer).may_check(false));
}

#[test]
fn a05_cancelling_goes_back_to_the_offer_and_a_refused_permission_says_so() {
    let offer = offer(json!({}));
    let cancelled = refused("CANCELLED");
    assert_eq!(
        installed(offer.clone(), true, &cancelled),
        State::Available(offer.clone())
    );
    let State::Failed(_, failure) = installed(offer.clone(), false, &cancelled) else {
        panic!()
    };
    assert_eq!(failure.key(), K::FailPermission);
    // The cancellation came too late: what was installed is not hidden.
    let done = json!({"ok": true, "result": {}});
    assert_eq!(installed(offer.clone(), true, &done), State::Ready(offer));
}

#[test]
fn a03_the_size_and_the_engine_are_said_before_approving() {
    let lines = |extra| offer(extra).lines(Locale::Es);
    assert_eq!(lines(json!({}))[0], "Descarga 1,0 MB.");
    let whole =
        lines(json!({"engines": [{"name": "chromium", "download": ["runtime", "adapter"]}]}));
    assert!(whole[0].contains("Incluye el Chromium"), "{whole:?}");
    let adapter = lines(json!({"engines": [{"name": "firefox", "download": ["adapter"]}]}));
    assert!(adapter[0].contains("se reutiliza"), "{adapter:?}");
    let asks = lines(json!({"install": {"ready": true, "asksPassword": true}}));
    assert!(asks[1].contains("permiso"), "{asks:?}");
}

#[test]
fn a07_a_copy_that_cannot_update_itself_says_why_and_how() {
    let key = |install: Value| {
        let blocked = offer(json!({"install": install})).blocked.unwrap();
        (blocked.key(), blocked.command.is_some())
    };
    let install = |code: &str, command: Value| json!({"ready": false, "code": code, "reason": "r", "command": command});
    let by_hand = "UPDATE_BY_HAND";
    assert_eq!(key(install(by_hand, Value::Null)), (K::ByHand, false));
    assert_eq!(key(install(by_hand, json!("x"))), (K::ByHandUnpacked, true));
    assert_eq!(
        key(install("UPDATE_NEEDS_ROOT", json!("sudo x"))),
        (K::NeedsRoot, true)
    );
    assert_eq!(
        key(install("UPDATE_TOO_OLD", Value::Null)),
        (K::TooOld, false)
    );
}

#[test]
fn a05_the_notes_open_in_the_language_of_the_window_or_in_the_other() {
    let mut offer = offer(json!({}));
    assert_eq!(offer.notes(Locale::Es), Some("https://n/en"));
    offer.notes[0] = Some("https://n/es".into());
    assert_eq!(offer.notes(Locale::Es), Some("https://n/es"));
    assert_eq!(offer.notes(Locale::En), Some("https://n/en"));
}

#[test]
fn a05_progress_has_a_fraction_only_while_downloading() {
    let half = Step::parse("downloading", 512, 1024).unwrap();
    assert_eq!(half.fraction(), Some(0.5));
    assert_eq!(Step::parse("downloading", 0, 0).unwrap().fraction(), None);
    assert_eq!(Step::parse("testing", 0, 0).unwrap().fraction(), None);
    assert_eq!(Step::parse("other", 0, 0), None);
}
