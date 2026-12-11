use super::*;

use crate::diagnostic::diagnostic;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::time::Instant;
#[test]
fn validates_url_and_viewport() {
    for u in [
        "file:///etc/passwd",
        "javascript:alert(1)",
        "https://a:b@host/",
    ] {
        assert!(
            Command::Navigate {
                space: "x".into(),
                url: u.into(),
                lease: None
            }
            .validate()
            .is_err()
        );
    }
    assert!(
        Viewport {
            width: 0,
            height: 800
        }
        .validate()
        .is_err()
    );
    assert!(
        Command::Navigate {
            space: "x".into(),
            url: "http://localhost:3000".into(),
            lease: None
        }
        .validate()
        .is_ok()
    );
}
#[test]
fn frame_replaces_and_converts_bgra() {
    let mut f = Frame::default();
    f.replace(1, 1, &[1, 2, 3, 255]).unwrap();
    assert_eq!(f.rgba(), [3, 2, 1, 255]);
    f.replace(1, 1, &[4, 5, 6, 255]).unwrap();
    assert_eq!(f.bgra.len(), 4);
    assert_eq!(f.generation, 2);
    assert!(f.replace(3841, 1, &[]).is_err());
    assert!(f.replace(1, 1, &[1, 2, 3]).is_err());
}
#[test]
fn navigation_resets_error_and_cursor() {
    let mut s = SpaceState::new(Viewport::default());
    s.error = Some("old".into());
    s.cursor = Some((1, 1));
    s.begin_navigation("https://example.com".into());
    assert_eq!(s.phase, Phase::Loading);
    assert!(s.error.is_none());
    assert!(s.cursor.is_none());
    assert!(s.point(1280, 0).is_err());
}
#[test]
fn protocol_and_honest_unavailable_backend() {
    let r: Request = serde_json::from_str(
        r#"{"id":"1","method":"space.create","params":{"viewport":{"width":800,"height":600}}}"#,
    )
    .unwrap();
    assert!(diagnostic(r.command).is_err());
    assert_eq!(
        diagnostic(Command::Capabilities).unwrap()["browserAvailable"],
        false
    );
    assert!(serde_json::from_str::<Request>(r#"{"id":"1","method":"eval","params":{}}"#).is_err());
}
#[test]
fn screenshot_min_generation_is_optional() {
    let r: Request =
        serde_json::from_str(r#"{"id":"1","method":"screenshot","params":{"space":"s"}}"#).unwrap();
    assert!(matches!(
        r.command,
        Command::Screenshot {
            min_generation: None,
            ..
        }
    ));
    let r: Request = serde_json::from_str(
        r#"{"id":"1","method":"screenshot","params":{"space":"s","min_generation":7}}"#,
    )
    .unwrap();
    assert!(matches!(
        r.command,
        Command::Screenshot {
            min_generation: Some(7),
            ..
        }
    ));
}
#[test]
fn frame_requires_minimum_generation() {
    let mut f = Frame::default();
    // No frame yet: even an unconstrained capture has nothing to return.
    assert!(
        f.require_generation(None)
            .unwrap_err()
            .starts_with("NO_FRAME")
    );
    f.replace(1, 1, &[0, 0, 0, 255]).unwrap();
    f.replace(1, 1, &[0, 0, 0, 255]).unwrap();
    assert!(f.require_generation(None).is_ok());
    assert!(f.require_generation(Some(2)).is_ok());
    let e = f.require_generation(Some(3)).unwrap_err();
    assert_eq!(e, "STALE_FRAME: frame generation 2 < required 3");
}
#[test]
fn status_json_reports_frame_generation() {
    let s = SpaceState::new(Viewport::default());
    let v = s.to_json(0);
    assert_eq!(v["frameGeneration"], 0);
    assert_eq!(v["phase"], "created");
    assert_eq!(s.to_json(42)["frameGeneration"], 42);
    assert_eq!(v["id"], s.id);
}

fn command(json: &str) -> Request {
    serde_json::from_str(json).unwrap()
}

#[test]
fn f23_type_rejects_ascii_controls_with_use_press() {
    for control in ["\r", "\t", "\n", "\u{0}", "\u{1}", "\u{1b}", "\u{7f}"] {
        let command = Command::Type {
            space: "s".into(),
            text: format!("a{control}b"),
            reference: None,
            revision: None,
            lease: None,
        };
        let error = command.validate().unwrap_err();
        assert_eq!(error.code, "USE_PRESS", "control {control:?}");
    }
    for printable in ["hola", "español", "line one", "emoji 🙂"] {
        Command::Type {
            space: "s".into(),
            text: printable.into(),
            reference: None,
            revision: None,
            lease: None,
        }
        .validate()
        .unwrap();
    }
}

#[test]
fn f23_press_parses_named_keys_and_chords() {
    let enter = KeyChord::parse("Enter").unwrap();
    assert_eq!(enter.key, NamedKey::Enter);
    assert_eq!(enter.modifiers, KeyModifiers::default());
    assert_eq!(enter.key.virtual_key(), 0x0D);

    let select_all = KeyChord::parse("Ctrl+A").unwrap();
    assert_eq!(select_all.key, NamedKey::Character('A'));
    assert!(select_all.modifiers.control);
    assert!(!select_all.modifiers.shift);
    assert_eq!(select_all.key.virtual_key(), 0x41);

    let back_tab = KeyChord::parse("Shift+Tab").unwrap();
    assert_eq!(back_tab.key, NamedKey::Tab);
    assert!(back_tab.modifiers.shift);
    assert_eq!(back_tab.key.virtual_key(), 0x09);

    let chord = KeyChord::parse("Ctrl+Shift+A").unwrap();
    assert!(chord.modifiers.control && chord.modifiers.shift);

    for (name, key) in [
        ("Return", NamedKey::Enter),
        ("Esc", NamedKey::Escape),
        ("Backspace", NamedKey::Backspace),
        ("Del", NamedKey::Delete),
        ("Left", NamedKey::ArrowLeft),
        ("Up", NamedKey::ArrowUp),
        ("Right", NamedKey::ArrowRight),
        ("Down", NamedKey::ArrowDown),
        ("Home", NamedKey::Home),
        ("End", NamedKey::End),
        ("PageUp", NamedKey::PageUp),
        ("PageDown", NamedKey::PageDown),
        ("Insert", NamedKey::Insert),
        ("Space", NamedKey::Space),
        ("F1", NamedKey::Function(1)),
        ("F12", NamedKey::Function(12)),
        ("0", NamedKey::Character('0')),
        ("z", NamedKey::Character('z')),
    ] {
        assert_eq!(KeyChord::parse(name).unwrap().key, key, "{name}");
    }
    assert!(KeyChord::parse("Meta+A").unwrap().modifiers.meta);
    assert!(KeyChord::parse("Cmd+A").unwrap().modifiers.meta);
    assert_eq!(
        KeyChord::parse("Control+Alt+Delete").unwrap().key,
        NamedKey::Delete
    );

    for invalid in [
        "", "Banana", "F13", "Ctrl+", "Ctrl++", "+A", "AB", "Hyper+A", "Ctrl+ ",
    ] {
        let error = KeyChord::parse(invalid).unwrap_err();
        assert_eq!(error.code, "INVALID_KEY", "{invalid:?}");
    }
    let error = Command::Press {
        space: "s".into(),
        key: "Banana".into(),
        lease: None,
    }
    .validate()
    .unwrap_err();
    assert_eq!(error.code, "INVALID_KEY");
}

#[test]
fn press_sends_expected_virtual_keys_and_characters() {
    assert_eq!(NamedKey::Enter.virtual_key(), 0x0D);
    assert_eq!(NamedKey::Tab.virtual_key(), 0x09);
    assert_eq!(NamedKey::Escape.virtual_key(), 0x1B);
    assert_eq!(NamedKey::Backspace.virtual_key(), 0x08);
    assert_eq!(NamedKey::Delete.virtual_key(), 0x2E);
    assert_eq!(NamedKey::ArrowLeft.virtual_key(), 0x25);
    assert_eq!(NamedKey::ArrowUp.virtual_key(), 0x26);
    assert_eq!(NamedKey::ArrowRight.virtual_key(), 0x27);
    assert_eq!(NamedKey::ArrowDown.virtual_key(), 0x28);
    assert_eq!(NamedKey::Home.virtual_key(), 0x24);
    assert_eq!(NamedKey::End.virtual_key(), 0x23);
    assert_eq!(NamedKey::PageUp.virtual_key(), 0x21);
    assert_eq!(NamedKey::PageDown.virtual_key(), 0x22);
    assert_eq!(NamedKey::Insert.virtual_key(), 0x2D);
    assert_eq!(NamedKey::Space.virtual_key(), 0x20);
    assert_eq!(NamedKey::Function(12).virtual_key(), 0x7B);
    assert_eq!(NamedKey::Character('a').virtual_key(), 0x41);
    assert_eq!(NamedKey::Character('7').virtual_key(), 0x37);
    assert_eq!(NamedKey::Enter.character(), Some('\r'));
    assert_eq!(NamedKey::Space.character(), Some(' '));
    assert_eq!(NamedKey::Character('a').character(), Some('a'));
    assert_eq!(NamedKey::Tab.character(), None);
    assert_eq!(
        KeyChord::parse("Shift+A").unwrap().text_character(),
        Some('A')
    );
    // Control chords are shortcuts, not text: never emit a CHAR event for them.
    assert_eq!(KeyChord::parse("Ctrl+A").unwrap().text_character(), None);
}

#[test]
fn f23_fill_and_clear_serde_and_validation() {
    let fill = command(r#"{"id":"1","method":"fill","params":{"space":"s","text":"hola"}}"#);
    assert!(
        matches!(&fill.command, Command::Fill { space, text, .. } if space == "s" && text.as_deref() == Some("hola"))
    );
    fill.command.validate().unwrap();

    let clear = command(r#"{"id":"1","method":"clear","params":{"space":"s"}}"#);
    assert!(matches!(&clear.command, Command::Clear { space, .. } if space == "s"));
    clear.command.validate().unwrap();

    let with_control =
        command(r#"{"id":"1","method":"fill","params":{"space":"s","text":"a\tb"}}"#);
    assert_eq!(
        with_control.command.validate().unwrap_err().code,
        "USE_PRESS"
    );

    let limit = "a".repeat(10_000);
    Command::Fill {
        space: "s".into(),
        text: Some(limit),
        credential: None,
        field: None,
        reference: None,
        revision: None,
        lease: None,
    }
    .validate()
    .unwrap();
    let error = Command::Fill {
        space: "s".into(),
        text: Some(format!("{}b", "a".repeat(10_000))),
        credential: None,
        field: None,
        reference: None,
        revision: None,
        lease: None,
    }
    .validate()
    .unwrap_err();
    assert_eq!(error.code, "COMMAND_ERROR");
    assert_eq!(error.message, "Text exceeds 10000 bytes");
    assert_eq!(
        Command::Type {
            space: "s".into(),
            text: "a".repeat(10_001),
            reference: None,
            revision: None,
            lease: None,
        }
        .validate()
        .unwrap_err()
        .message,
        "Text exceeds 10000 bytes"
    );

    assert!(
        serde_json::from_str::<Request>(
            r#"{"id":"1","method":"clear","params":{"space":"s","text":"x"}}"#
        )
        .is_err()
    );
}

#[test]
fn respond_serializes_typed_error_codes_and_keeps_command_error() {
    let start = Instant::now();
    let typed = serde_json::to_value(respond(
        "1".into(),
        start,
        Err(CommandError::new("USE_PRESS", "control character")),
    ))
    .unwrap();
    assert_eq!(typed["ok"], false);
    assert_eq!(typed["error"]["code"], "USE_PRESS");
    assert_eq!(typed["error"]["message"], "control character");

    let legacy = serde_json::to_value(respond("2".into(), start, Err("boom".to_string()))).unwrap();
    assert_eq!(legacy["ok"], false);
    assert_eq!(legacy["error"]["code"], "COMMAND_ERROR");
    assert_eq!(legacy["error"]["message"], "boom");
}

#[test]
fn f50_command_navigation_allocates_one_id_and_records_events() {
    let mut s = SpaceState::new(Viewport::default());
    s.begin_navigation("http://example.test/one".into());
    // The command records intent; the CEF callback owns the allocation.
    assert_eq!(s.navigation_id, 0);
    assert_eq!(s.requested_url, "http://example.test/one");
    assert_eq!(s.phase, Phase::Loading);

    s.mark_navigation_requested();
    s.observe_navigation_start("http://example.test/one");
    assert_eq!(s.navigation_id, 1);
    // A repeated start callback for the same navigation must not increment.
    s.observe_navigation_start("http://example.test/one");
    assert_eq!(s.navigation_id, 1);

    s.observe_address_change("http://example.test/one");
    s.observe_title("One");
    s.observe_load_end("http://example.test/one");

    assert_eq!(s.url, "http://example.test/one");
    assert_eq!(s.title, "One");
    assert_eq!(s.phase, Phase::Loaded);
    assert_eq!(
        s.navigation_events
            .iter()
            .map(|e| e.event_type)
            .collect::<Vec<_>>(),
        vec![
            NavigationEventType::Start,
            NavigationEventType::Commit,
            NavigationEventType::Finish
        ]
    );
    assert!(s.navigation_events.iter().all(|e| e.navigation_id == 1));
    assert_eq!(
        s.navigation_events.last().unwrap().title.as_deref(),
        Some("One")
    );
    assert_eq!(s.requested_url, "http://example.test/one");
}

#[test]
fn f50_loading_state_and_load_start_never_double_increment() {
    // Order A: loading-state callback arrives before on_load_start.
    let mut a = SpaceState::new(Viewport::default());
    a.begin_navigation("http://example.test/a".into());
    a.observe_loading_state(true, false, false);
    assert_eq!(a.navigation_id, 0);
    a.observe_navigation_start("http://example.test/a");
    assert_eq!(a.navigation_id, 1);
    a.observe_loading_state(true, false, false);
    assert_eq!(a.navigation_id, 1);
    a.observe_loading_state(false, false, false);
    assert_eq!(a.phase, Phase::Loaded);
    assert_eq!(
        a.navigation_events.last().unwrap().event_type,
        NavigationEventType::Finish
    );

    // Order B: on_load_start arrives first.
    let mut b = SpaceState::new(Viewport::default());
    b.begin_navigation("http://example.test/b".into());
    b.observe_navigation_start("http://example.test/b");
    assert_eq!(b.navigation_id, 1);
    b.observe_loading_state(true, false, false);
    assert_eq!(b.navigation_id, 1);

    // A new user navigation while the previous one is still active gets a new id.
    b.mark_navigation_requested();
    b.observe_navigation_start("http://example.test/c");
    assert_eq!(b.navigation_id, 2);
}

#[test]
fn f50_click_and_same_document_navigation_increment_ids() {
    let mut s = SpaceState::new(Viewport::default());
    s.observe_navigation_start("http://example.test/one");
    s.observe_address_change("http://example.test/one");
    s.observe_title("One");
    s.observe_load_end("http://example.test/one");
    assert_eq!(s.navigation_id, 1);
    assert_eq!(s.phase, Phase::Loaded);

    // Click/link navigation: requestedUrl is not rewritten by a click.
    s.mark_navigation_requested();
    s.observe_navigation_start("http://example.test/two");
    assert_eq!(s.navigation_id, 2);
    s.observe_address_change("http://example.test/two");
    s.observe_title("Two");
    s.observe_load_end("http://example.test/two");
    assert_eq!(s.url, "http://example.test/two");
    assert_eq!(s.requested_url, "");

    // Same-document navigation (fragment/history): no load callbacks, still one id.
    let before = s.navigation_id;
    s.observe_address_change("http://example.test/two#section");
    assert_eq!(s.navigation_id, before + 1);
    assert_eq!(s.url, "http://example.test/two#section");
    assert_eq!(s.phase, Phase::Loaded);
    let last_three = &s.navigation_events[s.navigation_events.len() - 3..];
    assert_eq!(
        last_three.iter().map(|e| e.event_type).collect::<Vec<_>>(),
        vec![
            NavigationEventType::Start,
            NavigationEventType::Commit,
            NavigationEventType::Finish
        ]
    );
    assert!(last_three.iter().all(|e| e.navigation_id == before + 1));
}

#[test]
fn f50_back_forward_reload_serde_and_can_flags() {
    let back = command(r#"{"id":"1","method":"back","params":{"space":"s"}}"#);
    assert!(matches!(&back.command, Command::Back { space, .. } if space == "s"));
    let forward = command(r#"{"id":"1","method":"forward","params":{"space":"s"}}"#);
    assert!(matches!(&forward.command, Command::Forward { space, .. } if space == "s"));
    let reload = command(r#"{"id":"1","method":"reload","params":{"space":"s"}}"#);
    assert!(matches!(&reload.command, Command::Reload { space, .. } if space == "s"));

    let mut s = SpaceState::new(Viewport::default());
    s.observe_loading_state(true, false, false);
    assert_eq!(s.navigation_id, 0);
    s.observe_navigation_start("http://example.test/one");
    assert_eq!(s.navigation_id, 1);
    s.observe_loading_state(false, true, false);
    assert!(s.can_go_back);
    assert!(!s.can_go_forward);

    // Back/forward/reload also arrive through loading state + on_load_start.
    s.observe_loading_state(true, true, true);
    assert_eq!(s.navigation_id, 1);
    s.observe_navigation_start("http://example.test/two");
    assert_eq!(s.navigation_id, 2);
    s.observe_loading_state(false, true, false);
    assert_eq!(s.navigation_id, 2);
}

#[test]
fn f50_redirects_are_bounded_and_keep_the_navigation_id() {
    let mut pending = SpaceState::new(Viewport::default());
    pending.begin_navigation("http://example.test/redirect".into());
    pending.mark_navigation_requested();
    pending.observe_redirect("http://example.test/two");
    assert!(pending.redirects.is_empty());
    pending.observe_navigation_start("http://example.test/two");
    assert_eq!(pending.redirects, vec!["http://example.test/two"]);
    assert_eq!(pending.navigation_id, 1);

    let mut s = SpaceState::new(Viewport::default());
    s.observe_navigation_start("http://example.test/start");
    let id = s.navigation_id;
    for index in 0..(MAX_REDIRECTS + 5) {
        s.observe_redirect(&format!("http://example.test/r{index}"));
    }
    assert_eq!(s.navigation_id, id);
    assert_eq!(s.redirects.len(), MAX_REDIRECTS);
    assert_eq!(
        s.redirects.last().unwrap(),
        &format!("http://example.test/r{}", MAX_REDIRECTS + 4)
    );

    // A new navigation clears the redirect chain.
    s.observe_load_end("http://example.test/start");
    s.observe_navigation_start("http://example.test/next");
    assert!(s.redirects.is_empty());
}

#[test]
fn f50_failure_records_fail_and_ignores_error_page_reload() {
    let mut s = SpaceState::new(Viewport::default());
    s.begin_navigation("http://example.test/fail".into());
    s.observe_navigation_start("http://example.test/fail");
    let id = s.navigation_id;
    s.observe_load_failure("http://example.test/fail", "ERR_FAILED: boom");
    assert_eq!(s.phase, Phase::Failed);
    assert_eq!(s.error.as_deref(), Some("ERR_FAILED: boom"));
    assert_eq!(
        s.navigation_events.last().unwrap().event_type,
        NavigationEventType::Fail
    );
    assert_eq!(s.navigation_events.last().unwrap().navigation_id, id);

    // Chromium's internal error page triggers loading=true; it is not a new navigation.
    s.observe_loading_state(true, false, false);
    assert_eq!(s.navigation_id, id);
    assert_eq!(s.phase, Phase::Failed);
    s.observe_loading_state(false, false, false);
    assert_eq!(s.navigation_id, id);
    assert_eq!(s.phase, Phase::Failed);
}

#[test]
fn f50_navigation_events_are_bounded_and_json_uses_contract_names() {
    let mut s = SpaceState::new(Viewport::default());
    for index in 0..20 {
        let url = format!("http://example.test/{index}");
        s.observe_navigation_start(&url);
        s.observe_address_change(&url);
        s.observe_title(&format!("Page {index}"));
        s.observe_load_end(&url);
    }
    assert_eq!(s.navigation_id, 20);
    assert_eq!(s.navigation_events.len(), MAX_NAVIGATION_EVENTS);
    assert!(
        s.navigation_events
            .windows(2)
            .all(|pair| pair[0].navigation_id <= pair[1].navigation_id)
    );
    assert_eq!(
        s.navigation_events.last().unwrap().event_type,
        NavigationEventType::Finish
    );

    let json = s.to_json(7);
    for field in [
        "navigationId",
        "requestedUrl",
        "url",
        "title",
        "canGoBack",
        "canGoForward",
        "navigationEvents",
        "redirects",
        "phase",
    ] {
        assert!(json.get(field).is_some(), "missing {field}: {json}");
    }
    assert_eq!(json["navigationId"], 20);
    assert_eq!(json["url"], "http://example.test/19");
    assert_eq!(json["title"], "Page 19");
    assert_eq!(
        json["navigationEvents"].as_array().unwrap().len(),
        MAX_NAVIGATION_EVENTS
    );
    let event = &json["navigationEvents"].as_array().unwrap()[0];
    assert!(event.get("navigationId").is_some());
    assert!(event.get("type").is_some());
    assert!(event.get("url").is_some());
}

#[test]
fn f50_late_title_fills_navigation_events() {
    let mut s = SpaceState::new(Viewport::default());
    s.observe_navigation_start("http://example.test/late");
    s.observe_address_change("http://example.test/late");
    s.observe_load_end("http://example.test/late");
    assert!(
        s.navigation_events
            .iter()
            .filter(|event| event.event_type != NavigationEventType::Fail)
            .all(|event| event.title.is_none())
    );
    // CEF can deliver the title after loading=false; the events still learn it.
    s.observe_title("Late title");
    assert!(
        s.navigation_events
            .iter()
            .filter(|event| event.event_type != NavigationEventType::Fail)
            .all(|event| event.title.as_deref() == Some("Late title"))
    );
    assert_eq!(s.title, "Late title");
}

#[test]
fn f49_typed_target_and_focus_errors() {
    let target = CommandError::no_target(12, 34);
    assert_eq!(target.code, "NO_TARGET");
    assert!(target.message.contains("12") && target.message.contains("34"));

    let focus = CommandError::no_focus();
    assert_eq!(focus.code, "NO_FOCUS");
    assert!(focus.message.to_lowercase().contains("focus"));

    let probe = CommandError::probe_failed("timeout");
    assert_eq!(probe.code, "PROBE_FAILED");
    assert!(probe.message.contains("timeout"));
}

#[test]
fn f49_probe_payloads_are_validated() {
    let node = json!({
        "tag": "input",
        "role": "textbox",
        "name": "Value",
        "ref": "input#n",
        "rect": {"x": 20, "y": 20, "width": 300, "height": 40},
        "editable": true
    });

    let failed = json!({"error": "boom"});
    assert_eq!(parse_focus_probe(&failed).unwrap_err().code, "PROBE_FAILED");
    assert_eq!(parse_focus_probe(&json!({"focus": null})).unwrap(), None);
    assert_eq!(
        parse_focus_probe(&json!({"focus": node.clone()}))
            .unwrap()
            .unwrap()["tag"],
        "input"
    );
    let malformed = json!({"focus": {"tag": 1}});
    assert_eq!(
        parse_focus_probe(&malformed).unwrap_err().code,
        "PROBE_FAILED"
    );
    assert_eq!(
        parse_focus_probe(&json!({"unexpected": true}))
            .unwrap_err()
            .code,
        "PROBE_FAILED"
    );

    let (target, focus) =
        parse_click_probe(&json!({"target": node.clone(), "focus": null})).unwrap();
    assert_eq!(target.unwrap()["tag"], "input");
    assert!(focus.is_none());

    let (target, focus) =
        parse_click_probe(&json!({"target": null, "focus": node.clone()})).unwrap();
    assert!(target.is_none());
    assert_eq!(focus.unwrap()["ref"], "input#n");

    let error = parse_click_probe(&json!({"target": {"tag": "input"}, "focus": null})).unwrap_err();
    assert_eq!(error.code, "PROBE_FAILED");
}

#[test]
fn f21_snapshot_command_serde_and_validation() {
    let request = command(r#"{"id":"1","method":"snapshot","params":{"space":"s"}}"#);
    match &request.command {
        Command::Snapshot {
            scope,
            role,
            text,
            limit,
            max_depth,
            include_values,
            cursor,
            ..
        } => {
            assert!(scope.is_none() && role.is_none() && text.is_none());
            assert_eq!(*limit, DEFAULT_SNAPSHOT_LIMIT);
            assert_eq!(*max_depth, DEFAULT_SNAPSHOT_DEPTH);
            assert!(!include_values);
            assert_eq!(*cursor, 0);
        }
        other => panic!("unexpected command: {other:?}"),
    }
    request.command.validate().unwrap();

    for (limit, depth) in [(0, 8), (501, 8), (100, 0), (100, 33)] {
        let error = Command::Snapshot {
            space: "s".into(),
            scope: None,
            role: None,
            text: None,
            limit,
            max_depth: depth,
            include_values: false,
            cursor: 0,
            cross_origin_frames: false,
            value_max_chars: DEFAULT_SNAPSHOT_VALUE_CHARS,
            mode: SnapshotMode::Dom,
            interactive_only: false,
            scope_ref: None,
            delta: false,
            since: None,
        }
        .validate()
        .unwrap_err();
        assert_eq!(
            error.code, "INVALID_ARGUMENT",
            "limit={limit} depth={depth}"
        );
    }
    assert!(
        serde_json::from_str::<Request>(
            r#"{"id":"1","method":"snapshot","params":{"space":"s","bogus":1}}"#
        )
        .is_err()
    );
}

fn snapshot_node(
    reference: &str,
    tag: &str,
    role: &str,
    name: &str,
    value: Option<&str>,
    sensitive: bool,
) -> SnapshotNode {
    SnapshotNode {
        reference: reference.into(),
        path: reference.into(),
        tag: tag.into(),
        role: role.into(),
        name: name.into(),
        value: value.map(str::to_string),
        rect: SnapshotRect {
            x: 1,
            y: 2,
            width: 30,
            height: 40,
        },
        editable: tag == "input",
        visible: true,
        depth: 0,
        child_count: 0,
        frame: None,
        shadow: false,
        frame_id: None,
        cross_origin: false,
        name_truncated: false,
        value_truncated: false,
        value_length: None,
        states: None,
        derivation: None,
        sensitive,
        focusable: false,
    }
}

fn snapshot_fixture() -> Vec<SnapshotNode> {
    vec![
        snapshot_node(
            "input#pw",
            "input",
            "textbox",
            "Password",
            Some("hunter2"),
            true,
        ),
        snapshot_node(
            "input#token",
            "input",
            "textbox",
            "API token",
            Some("tok-123"),
            false,
        ),
        snapshot_node(
            "input#email",
            "input",
            "textbox",
            "Email",
            Some("a@b.test"),
            false,
        ),
        snapshot_node("button#save", "button", "button", "Save", None, false),
        snapshot_node("input#q", "input", "textbox", "Query", Some("hello"), false),
    ]
}

#[test]
fn f21_snapshot_filters_redaction_and_pagination() {
    let query = SnapshotQuery {
        limit: 3,
        include_values: true,
        ..Default::default()
    };
    let page = build_snapshot_page_with_budget(snapshot_fixture(), &query, false, 1_000_000);
    assert_eq!(page["derivation"], "dom-js");
    assert_eq!(page["count"], 3);
    assert_eq!(page["total"], 5);
    assert_eq!(page["truncated"], true);
    assert_eq!(page["nextCursor"], 3);
    let nodes = page["nodes"].as_array().unwrap();
    assert_eq!(nodes[0]["value"], "[redacted]");
    assert_eq!(nodes[1]["value"], "[redacted]");
    assert_eq!(nodes[2]["value"], "[redacted]");
    assert!(nodes[0].get("sensitive").is_none());

    // Page 2: cursor skips the first page; a normal query value survives.
    let query = SnapshotQuery {
        limit: 2,
        cursor: 3,
        include_values: true,
        ..Default::default()
    };
    let page = build_snapshot_page_with_budget(snapshot_fixture(), &query, false, 1_000_000);
    assert_eq!(page["count"], 2);
    assert_eq!(page["nextCursor"], serde_json::Value::Null);
    assert_eq!(page["nodes"][0]["role"], "button");
    assert_eq!(page["nodes"][1]["value"], "hello");

    // Values are omitted unless requested.
    let query = SnapshotQuery::default();
    let page = build_snapshot_page_with_budget(snapshot_fixture(), &query, false, 1_000_000);
    assert!(
        page["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .all(|node| node.get("value").is_none())
    );

    // Pure filters still apply after the page-derived probe.
    let query = SnapshotQuery {
        role: Some("button".into()),
        ..Default::default()
    };
    let page = build_snapshot_page_with_budget(snapshot_fixture(), &query, false, 1_000_000);
    assert_eq!(page["total"], 1);
    assert_eq!(page["nodes"][0]["name"], "Save");

    let query = SnapshotQuery {
        text: Some("api TOKEN".into()),
        ..Default::default()
    };
    let page = build_snapshot_page_with_budget(snapshot_fixture(), &query, false, 1_000_000);
    assert_eq!(page["total"], 1);
    assert_eq!(page["nodes"][0]["ref"], "input#token");

    // Output budget trims a page and reports the next cursor.
    let query = SnapshotQuery {
        limit: 5,
        include_values: true,
        ..Default::default()
    };
    let page = build_snapshot_page_with_budget(snapshot_fixture(), &query, false, 260);
    let count = page["count"].as_u64().unwrap();
    assert!(count < 5);
    assert_eq!(page["truncated"], true);
    assert_eq!(page["nextCursor"], count);
    assert!(serde_json::to_vec(&page).unwrap().len() <= 260);

    // A probe scan cut-off also marks the snapshot truncated.
    let page = build_snapshot_page_with_budget(
        snapshot_fixture(),
        &SnapshotQuery::default(),
        true,
        1_000_000,
    );
    assert_eq!(page["truncated"], true);
}

/// Real-site regression (DuckDuckGo, 2026-11-14): the search box sat at depth 13 and the
/// result headings/links at 12-14, but the default `maxDepth` was 8 and the cut was silent.
#[test]
fn f21_snapshot_default_depth_reaches_real_site_nesting() {
    assert_eq!(DEFAULT_SNAPSHOT_DEPTH, MAX_SNAPSHOT_DEPTH);
    assert_eq!(SnapshotQuery::default().max_depth, MAX_SNAPSHOT_DEPTH);
    const _: () = assert!(DEFAULT_SNAPSHOT_DEPTH >= 24);
}

#[test]
fn f21_snapshot_probe_window_follows_cursor_unless_cross_origin() {
    let query = SnapshotQuery {
        limit: 50,
        cursor: 300,
        ..Default::default()
    };
    assert_eq!(query.probe_window(), (300, 50));
    // F24 merges frames host-side, so the main probe returns its first nodes unpaged.
    let query = SnapshotQuery {
        cross_origin_frames: true,
        ..query
    };
    assert_eq!(query.probe_window(), (0, MAX_SNAPSHOT_LIMIT));
}

#[test]
fn f21_snapshot_scan_parses_probe_window_fields() {
    let scan = SnapshotScan::from_probe(&json!({
        "nodes": [], "offset": 300, "matched": 612, "scanTruncated": false, "depthTruncated": true
    }));
    assert_eq!(
        scan,
        SnapshotScan {
            offset: 300,
            matched: Some(612),
            scan_truncated: false,
            depth_truncated: true,
        }
    );
    // Older probes without window fields fall back to host-side pagination.
    let scan = SnapshotScan::from_probe(&json!({"nodes": [], "scanTruncated": true}));
    assert_eq!(
        scan,
        SnapshotScan {
            offset: 0,
            matched: None,
            scan_truncated: true,
            depth_truncated: false,
        }
    );
}

#[test]
fn f21_snapshot_window_pages_past_the_probe_collection_cap() {
    // The probe already skipped `cursor` matches; the host must not skip them again and
    // must report the probe's full match count, so every node stays reachable.
    let query = SnapshotQuery {
        limit: 2,
        cursor: 3,
        ..Default::default()
    };
    let nodes: Vec<SnapshotNode> = snapshot_fixture().into_iter().skip(3).collect();
    let scan = SnapshotScan {
        offset: 3,
        matched: Some(612),
        ..Default::default()
    };
    let page = build_snapshot_window(nodes, &query, scan, 1_000_000);
    assert_eq!(page["count"], 2);
    assert_eq!(page["total"], 612);
    assert_eq!(page["nextCursor"], 5);
    assert_eq!(page["truncated"], true);
    assert_eq!(page["nodes"][0]["name"], "Save");
    assert_eq!(page["depthTruncated"], false);

    // Last window: no next cursor.
    let nodes: Vec<SnapshotNode> = snapshot_fixture().into_iter().skip(3).collect();
    let scan = SnapshotScan {
        offset: 3,
        matched: Some(5),
        ..Default::default()
    };
    let page = build_snapshot_window(nodes, &query, scan, 1_000_000);
    assert_eq!(page["total"], 5);
    assert_eq!(page["nextCursor"], Value::Null);
    assert_eq!(page["truncated"], false);

    // A payload-trimmed window still advances from the probe offset.
    let nodes: Vec<SnapshotNode> = snapshot_fixture().into_iter().skip(3).take(1).collect();
    let scan = SnapshotScan {
        offset: 3,
        matched: Some(5),
        scan_truncated: true,
        ..Default::default()
    };
    let page = build_snapshot_window(nodes, &query, scan, 1_000_000);
    assert_eq!(page["count"], 1);
    assert_eq!(page["nextCursor"], 4);
}

#[test]
fn f21_snapshot_scan_unpaged_reports_matches_beyond_returned_nodes() {
    // Merged (F24) probes are unpaged: matches the probe did not return are a cut.
    let scan = SnapshotScan {
        matched: Some(612),
        ..Default::default()
    };
    let unpaged = scan.unpaged(500);
    assert_eq!(unpaged.matched, None);
    assert!(unpaged.scan_truncated);
    let scan = SnapshotScan {
        matched: Some(40),
        depth_truncated: true,
        ..Default::default()
    };
    let unpaged = scan.unpaged(40);
    assert!(!unpaged.scan_truncated);
    assert!(unpaged.depth_truncated);
}

#[test]
fn f21_snapshot_depth_cut_is_reported_not_silent() {
    let scan = SnapshotScan {
        depth_truncated: true,
        ..Default::default()
    };
    let page = build_snapshot_window(
        snapshot_fixture(),
        &SnapshotQuery::default(),
        scan,
        1_000_000,
    );
    assert_eq!(page["total"], 5);
    assert_eq!(page["nextCursor"], Value::Null);
    assert_eq!(page["truncated"], true);
    assert_eq!(page["depthTruncated"], true);
}

#[test]
fn f24_snapshot_nodes_carry_frame_and_shadow_context() {
    let nodes: Vec<SnapshotNode> = serde_json::from_value(json!([
        {
            "ref": "r1",
            "path": "button#inner-save",
            "tag": "button",
            "role": "button",
            "name": "Inner save",
            "rect": {"x": 60, "y": 80, "width": 140, "height": 40},
            "editable": false,
            "visible": true,
            "depth": 2,
            "childCount": 0,
            "frame": "iframe#same",
            "shadow": false
        },
        {
            "ref": "r2",
            "path": "button#shadow-btn",
            "tag": "button",
            "role": "button",
            "name": "Shadow",
            "rect": {"x": 520, "y": 60, "width": 100, "height": 40},
            "editable": false,
            "visible": true,
            "depth": 1,
            "childCount": 0,
            "shadow": true
        }
    ]))
    .unwrap();
    assert_eq!(nodes[0].frame.as_deref(), Some("iframe#same"));
    assert!(!nodes[0].shadow);
    assert!(nodes[1].frame.is_none());
    assert!(nodes[1].shadow);

    let page = build_snapshot_page(nodes, &SnapshotQuery::default(), false);
    assert_eq!(page["nodes"][0]["frame"], "iframe#same");
    assert!(page["nodes"][0].get("shadow").is_none(), "{page}");
    assert!(page["nodes"][1].get("frame").is_none(), "{page}");
    assert_eq!(page["nodes"][1]["shadow"], true);
}

#[test]
fn f25_wait_condition_serde_validation_and_url_modes() {
    let selector: WaitCondition =
        serde_json::from_str(r##"{"kind":"selector","selector":"#n"}"##).unwrap();
    assert_eq!(selector.kind_name(), "selector");
    selector.validate().unwrap();
    let text: WaitCondition = serde_json::from_str(r#"{"kind":"text","text":"hola"}"#).unwrap();
    assert_eq!(text.kind_name(), "text");
    let role: WaitCondition =
        serde_json::from_str(r#"{"kind":"role","role":"textbox","name":"Value"}"#).unwrap();
    role.validate().unwrap();
    let url: WaitCondition =
        serde_json::from_str(r#"{"kind":"url","url":"/two","mode":"equals"}"#).unwrap();
    assert!(matches!(
        url,
        WaitCondition::Url {
            mode: UrlMatchMode::Equals,
            ..
        }
    ));
    assert!(UrlMatchMode::Contains.matches("http://a/two?x=1", "/two"));
    assert!(!UrlMatchMode::Contains.matches("http://a/one", "/two"));
    assert!(UrlMatchMode::Equals.matches("http://a/two", "http://a/two"));
    assert!(!UrlMatchMode::Equals.matches("http://a/two?x=1", "http://a/two"));

    let all: WaitCondition = serde_json::from_str(
        r#"{"kind":"all","conditions":[{"kind":"load"},{"kind":"text","text":"x"}]}"#,
    )
    .unwrap();
    all.validate().unwrap();
    assert_eq!(all.kind_name(), "all");

    assert_eq!(
        WaitCondition::Selector {
            selector: "  ".into()
        }
        .validate()
        .unwrap_err()
        .code,
        "INVALID_ARGUMENT"
    );
    assert_eq!(
        WaitCondition::All { conditions: vec![] }
            .validate()
            .unwrap_err()
            .code,
        "INVALID_ARGUMENT"
    );
    assert_eq!(
        WaitCondition::Response { url: None }
            .validate()
            .unwrap_err()
            .code,
        "UNSUPPORTED_CONDITION"
    );

    let timeout = CommandError::wait_timeout(120, 100);
    assert_eq!(timeout.code, "WAIT_TIMEOUT");
    assert!(timeout.message.contains("120") && timeout.message.contains("100"));
}

#[test]
fn f54_act_command_serde_validation_and_timeouts() {
    let request = command(
        r#"{"id":"1","method":"act","params":{"space":"s","action":{"kind":"click","x":10,"y":20}}}"#,
    );
    match &request.command {
        Command::Act {
            action,
            wait,
            timeout_ms,
            include,
            ..
        } => {
            assert_eq!(action.kind_name(), "click");
            assert!(wait.is_none());
            assert_eq!(*timeout_ms, DEFAULT_TIMEOUT_MS);
            assert!(!include.snapshot && !include.screenshot);
        }
        other => panic!("unexpected command: {other:?}"),
    }
    request.command.validate().unwrap();

    assert!(
        serde_json::from_str::<Request>(
            r#"{"id":"1","method":"act","params":{"space":"s","action":{"kind":"typ","text":"x"}}}"#
        )
        .is_err()
    );

    let with_controls = Command::Act {
        space: "s".into(),
        action: ActAction::Type {
            text: "a\rb".into(),
        },
        wait: None,
        timeout_ms: DEFAULT_TIMEOUT_MS,
        include: ActInclude::default(),
        lease: None,
    };
    assert_eq!(with_controls.validate().unwrap_err().code, "USE_PRESS");
    let bad_key = Command::Act {
        space: "s".into(),
        action: ActAction::Press {
            key: "Banana".into(),
        },
        wait: None,
        timeout_ms: DEFAULT_TIMEOUT_MS,
        include: ActInclude::default(),
        lease: None,
    };
    assert_eq!(bad_key.validate().unwrap_err().code, "INVALID_KEY");
    let bad_url = Command::Act {
        space: "s".into(),
        action: ActAction::Navigate {
            url: "file:///etc/passwd".into(),
        },
        wait: None,
        timeout_ms: DEFAULT_TIMEOUT_MS,
        include: ActInclude::default(),
        lease: None,
    };
    assert_eq!(bad_url.validate().unwrap_err().code, "COMMAND_ERROR");

    let unsupported = Command::Act {
        space: "s".into(),
        action: ActAction::Clear,
        wait: Some(WaitCondition::Response { url: None }),
        timeout_ms: DEFAULT_TIMEOUT_MS,
        include: ActInclude::default(),
        lease: None,
    };
    assert_eq!(
        unsupported.validate().unwrap_err().code,
        "UNSUPPORTED_CONDITION"
    );
    let too_long = Command::Wait {
        space: "s".into(),
        condition: WaitCondition::Load,
        timeout_ms: MAX_TIMEOUT_MS + 1,
        poll_ms: None,
    };
    assert_eq!(too_long.validate().unwrap_err().code, "INVALID_ARGUMENT");

    let timeout = CommandError::act_timeout(700, 500);
    assert_eq!(timeout.code, "ACT_TIMEOUT");
    assert!(timeout.message.contains("700") && timeout.message.contains("500"));
}

#[test]
fn f54_act_click_accepts_ref_and_revision() {
    let request = command(
        r#"{"id":"1","method":"act","params":{"space":"s","action":{"kind":"click","ref":"r12","revision":3}}}"#,
    );
    match &request.command {
        Command::Act {
            action:
                ActAction::Click {
                    x,
                    y,
                    reference,
                    revision,
                    ..
                },
            ..
        } => {
            assert_eq!(*x, None);
            assert_eq!(*y, None);
            assert_eq!(reference.as_deref(), Some("r12"));
            assert_eq!(*revision, Some(3));
        }
        other => panic!("unexpected command: {other:?}"),
    }
    request.command.validate().unwrap();

    let request = command(
        r#"{"id":"2","method":"act","params":{"space":"s","action":{"kind":"click","x":10,"y":20}}}"#,
    );
    match &request.command {
        Command::Act {
            action:
                ActAction::Click {
                    x,
                    y,
                    reference,
                    revision,
                    ..
                },
            ..
        } => {
            assert_eq!(*x, Some(10));
            assert_eq!(*y, Some(20));
            assert!(reference.is_none());
            assert!(revision.is_none());
        }
        other => panic!("unexpected command: {other:?}"),
    }
    request.command.validate().unwrap();

    for (params, expected) in [
        (
            r#"{"space":"s","action":{"kind":"click","ref":"r1","x":1,"y":2}}"#,
            "use either ref or x/y",
        ),
        (
            r#"{"space":"s","action":{"kind":"click"}}"#,
            "x and y are required",
        ),
        (
            r#"{"space":"s","action":{"kind":"click","revision":3}}"#,
            "revision requires a ref",
        ),
        (
            r#"{"space":"s","action":{"kind":"click","ref":"nope"}}"#,
            "invalid ref",
        ),
    ] {
        let request = command(&format!(r#"{{"id":"1","method":"act","params":{params}}}"#));
        let error = request.command.validate().unwrap_err();
        assert_eq!(error.code, "INVALID_ARGUMENT", "{params}: {error:?}");
        assert!(
            error.message.contains(expected),
            "{params}: {}",
            error.message
        );
    }
}

#[test]
fn f22_reference_parsing_and_revision_validation() {
    for valid in ["r1", "r42", "r999999"] {
        validate_reference(valid).unwrap();
    }
    for invalid in ["", "r0", "r", "r-1", "1", "node", "R1", "r1x"] {
        assert_eq!(
            validate_reference(invalid).unwrap_err().code,
            "INVALID_ARGUMENT",
            "{invalid:?}"
        );
    }

    let mut state = SpaceState::new(Viewport::default());
    state.observe_navigation_start("http://example.test/one");
    state.record_snapshot(5);
    state.validate_ref_revision("r1", Some(5)).unwrap();
    assert_eq!(
        state.validate_ref_revision("r1", Some(4)).unwrap_err().code,
        "STALE_REFERENCE"
    );
    // A new document invalidates the previous snapshot revision.
    state.observe_load_end("http://example.test/one");
    state.mark_navigation_requested();
    state.observe_navigation_start("http://example.test/two");
    assert_eq!(
        state.validate_ref_revision("r1", Some(5)).unwrap_err().code,
        "STALE_REFERENCE"
    );

    let fresh = SpaceState::new(Viewport::default());
    assert_eq!(
        fresh.validate_ref_revision("r1", Some(0)).unwrap_err().code,
        "STALE_REFERENCE"
    );
    assert!(fresh.validate_ref_revision("r1", None).is_ok());

    let error = CommandError::stale_reference("r3", 4, 5);
    assert_eq!(error.code, "STALE_REFERENCE");
    assert!(error.message.contains("r3") && error.message.contains("4"));
}

#[test]
fn f22_click_type_fill_clear_accept_refs_and_validate_conflicts() {
    let request = command(
        r#"{"id":"1","method":"click","params":{"space":"s","ref":"r4","revision":7,"button":"right","clickCount":2,"modifiers":{"control":true}}}"#,
    );
    match &request.command {
        Command::Click {
            reference,
            revision,
            button,
            click_count,
            modifiers,
            x,
            y,
            ..
        } => {
            assert_eq!(reference.as_deref(), Some("r4"));
            assert_eq!(*revision, Some(7));
            assert_eq!(*button, MouseButton::Right);
            assert_eq!(*click_count, 2);
            assert!(modifiers.control);
            assert!(x.is_none() && y.is_none());
        }
        other => panic!("unexpected command: {other:?}"),
    }
    request.command.validate().unwrap();

    let default_click =
        command(r#"{"id":"1","method":"click","params":{"space":"s","x":10,"y":20}}"#);
    match &default_click.command {
        Command::Click {
            button,
            click_count,
            modifiers,
            ..
        } => {
            assert_eq!(*button, MouseButton::Left);
            assert_eq!(*click_count, 1);
            assert_eq!(*modifiers, KeyModifiers::default());
        }
        other => panic!("unexpected command: {other:?}"),
    }

    for conflict in [
        Command::Click {
            space: "s".into(),
            x: Some(1),
            y: Some(2),
            reference: Some("r1".into()),
            revision: None,
            button: MouseButton::Left,
            click_count: 1,
            modifiers: KeyModifiers::default(),
            locator: None,
            lease: None,
        },
        Command::Click {
            space: "s".into(),
            x: None,
            y: None,
            reference: None,
            revision: None,
            button: MouseButton::Left,
            click_count: 1,
            modifiers: KeyModifiers::default(),
            locator: None,
            lease: None,
        },
    ] {
        assert_eq!(conflict.validate().unwrap_err().code, "INVALID_ARGUMENT");
    }

    let type_by_ref = Command::Type {
        space: "s".into(),
        text: "hola".into(),
        reference: Some("r2".into()),
        revision: Some(9),
        lease: None,
    };
    type_by_ref.validate().unwrap();
    let fill_by_ref = Command::Fill {
        space: "s".into(),
        text: Some("hola".into()),
        credential: None,
        field: None,
        reference: Some("r2".into()),
        revision: None,
        lease: None,
    };
    fill_by_ref.validate().unwrap();
    let clear_by_ref = Command::Clear {
        space: "s".into(),
        reference: Some("r2".into()),
        revision: None,
        lease: None,
    };
    clear_by_ref.validate().unwrap();
    let malformed = Command::Type {
        space: "s".into(),
        text: "x".into(),
        reference: Some("nope".into()),
        revision: None,
        lease: None,
    };
    assert_eq!(malformed.validate().unwrap_err().code, "INVALID_ARGUMENT");
}

#[test]
fn f23_select_hover_drag_serde_and_validation() {
    let select =
        command(r#"{"id":"1","method":"select","params":{"space":"s","ref":"r3","value":"b"}}"#);
    match &select.command {
        Command::Select {
            reference,
            value,
            label,
            ..
        } => {
            assert_eq!(reference, "r3");
            assert_eq!(value.as_deref(), Some("b"));
            assert!(label.is_none());
        }
        other => panic!("unexpected command: {other:?}"),
    }
    select.command.validate().unwrap();

    for invalid in [
        Command::Select {
            space: "s".into(),
            reference: "r3".into(),
            revision: None,
            value: None,
            label: None,
            lease: None,
        },
        Command::Select {
            space: "s".into(),
            reference: "r3".into(),
            revision: None,
            value: Some("b".into()),
            label: Some("B".into()),
            lease: None,
        },
    ] {
        assert_eq!(invalid.validate().unwrap_err().code, "INVALID_ARGUMENT");
    }

    let hover_ref =
        command(r#"{"id":"1","method":"hover","params":{"space":"s","ref":"r1","revision":2}}"#);
    hover_ref.command.validate().unwrap();
    let hover_point =
        command(r#"{"id":"1","method":"hover","params":{"space":"s","x":10,"y":20}}"#);
    hover_point.command.validate().unwrap();
    assert_eq!(
        Command::Hover {
            space: "s".into(),
            x: Some(10),
            y: Some(20),
            reference: Some("r1".into()),
            revision: None,
            locator: None,
            lease: None,
        }
        .validate()
        .unwrap_err()
        .code,
        "INVALID_ARGUMENT"
    );

    let drag = command(
        r#"{"id":"1","method":"drag","params":{"space":"s","from":{"ref":"r1"},"to":{"x":50,"y":60},"steps":5}}"#,
    );
    drag.command.validate().unwrap();
    match &drag.command {
        Command::Drag {
            from, to, steps, ..
        } => {
            assert_eq!(from.reference.as_deref(), Some("r1"));
            assert_eq!(to.x, Some(50));
            assert_eq!(*steps, 5);
        }
        other => panic!("unexpected command: {other:?}"),
    }
    assert_eq!(
        Command::Drag {
            space: "s".into(),
            from: DragPoint {
                x: None,
                y: None,
                reference: None,
                locator: None,
            },
            to: DragPoint {
                x: Some(1),
                y: Some(2),
                reference: None,
                locator: None,
            },
            steps: 8,
            button: MouseButton::Left,
            modifiers: KeyModifiers::default(),
            revision: None,
            lease: None,
        }
        .validate()
        .unwrap_err()
        .code,
        "INVALID_ARGUMENT"
    );
}

#[test]
fn f51_scroll_commands_and_edge_validation() {
    let absolute =
        command(r#"{"id":"1","method":"scrollTo","params":{"space":"s","x":0,"y":400}}"#);
    assert!(matches!(
        &absolute.command,
        Command::ScrollTo {
            x: Some(0),
            y: Some(400),
            ..
        }
    ));
    absolute.command.validate().unwrap();

    let by = command(r#"{"id":"1","method":"scrollBy","params":{"space":"s","dx":0,"dy":250}}"#);
    by.command.validate().unwrap();
    let edge = command(r#"{"id":"1","method":"scrollTo","params":{"space":"s","edge":"bottom"}}"#);
    assert!(matches!(
        &edge.command,
        Command::ScrollTo {
            edge: Some(ScrollEdge::Bottom),
            ..
        }
    ));
    edge.command.validate().unwrap();
    let by_ref = command(r#"{"id":"1","method":"scrollTo","params":{"space":"s","ref":"r2"}}"#);
    by_ref.command.validate().unwrap();

    assert_eq!(
        Command::ScrollTo {
            space: "s".into(),
            x: Some(0),
            y: Some(10),
            reference: Some("r2".into()),
            edge: None,
            revision: None,
            locator: None,
            lease: None,
        }
        .validate()
        .unwrap_err()
        .code,
        "INVALID_ARGUMENT"
    );
    assert_eq!(
        Command::ScrollTo {
            space: "s".into(),
            x: Some(-1),
            y: None,
            reference: None,
            edge: None,
            revision: None,
            locator: None,
            lease: None,
        }
        .validate()
        .unwrap_err()
        .code,
        "INVALID_ARGUMENT"
    );
    assert_eq!(
        Command::ScrollBy {
            space: "s".into(),
            dx: 0,
            dy: 10001,
            lease: None,
        }
        .validate()
        .unwrap_err()
        .code,
        "INVALID_ARGUMENT"
    );
    // Legacy scroll keeps positive = up and is intentionally still accepted.
    let legacy = command(r#"{"id":"1","method":"scroll","params":{"space":"s","delta_y":100}}"#);
    legacy.command.validate().unwrap();
}

#[test]
fn f52_mouse_move_wheel_and_click_modifiers() {
    let move_cmd = command(
        r#"{"id":"1","method":"mouseMove","params":{"space":"s","x":10,"y":20,"modifiers":{"shift":true}}}"#,
    );
    match &move_cmd.command {
        Command::MouseMove {
            x, y, modifiers, ..
        } => {
            assert_eq!((*x, *y), (10, 20));
            assert!(modifiers.shift);
        }
        other => panic!("unexpected command: {other:?}"),
    }
    move_cmd.command.validate().unwrap();

    let wheel = command(
        r#"{"id":"1","method":"wheel","params":{"space":"s","x":10,"y":20,"deltaX":5,"deltaY":-120,"modifiers":{"alt":true}}}"#,
    );
    wheel.command.validate().unwrap();
    assert_eq!(
        Command::Wheel {
            space: "s".into(),
            x: 10,
            y: 20,
            delta_x: 20000,
            delta_y: 0,
            modifiers: KeyModifiers::default(),
            lease: None,
        }
        .validate()
        .unwrap_err()
        .code,
        "INVALID_ARGUMENT"
    );
    assert!(serde_json::from_str::<KeyModifiers>(r#"{"left":true}"#).is_err());
}
#[test]
fn f20_lease_claim_expiry_and_safe_status() {
    let mut state = SpaceState::new(Viewport::default());
    state.observe_navigation_start("http://example.test/one");
    let expires = state.claim_lease("agent-a", 1_000, 100, "tok-a").unwrap();
    assert_eq!(expires, 1_100);
    assert_eq!(state.lease_status(200), (Some("agent-a"), Some(1_100)));
    assert_eq!(
        state
            .claim_lease("agent-b", 1_000, 200, "tok-b")
            .unwrap_err()
            .code,
        "LEASE_BUSY"
    );
    assert_eq!(
        state.check_lease(None, 200).unwrap_err().code,
        "LEASE_REQUIRED"
    );
    assert_eq!(
        state.check_lease(Some("wrong"), 200).unwrap_err().code,
        "LEASE_MISMATCH"
    );
    state.check_lease(Some("tok-a"), 200).unwrap();
    // Expiry clears lazily and allows a new claim.
    state.check_lease(None, 1_100).unwrap();
    assert_eq!(state.lease_status(1_100), (None, None));
    state.claim_lease("agent-b", 2_000, 1_100, "tok-b").unwrap();

    let json = state.to_json_at(7, 1_200);
    assert_eq!(json["leaseOwner"], "agent-b");
    assert_eq!(json["leaseExpiresAt"], 3_100);
    assert!(!json.to_string().contains("tok-b"), "{json}");
}

#[test]
fn f20_lease_release_and_validation() {
    let mut state = SpaceState::new(Viewport::default());
    state
        .claim_lease("agent-a", 30_000, 1_000, "tok-a")
        .unwrap();
    assert_eq!(
        state.release_lease("wrong", 1_100).unwrap_err().code,
        "LEASE_MISMATCH"
    );
    state.release_lease("tok-a", 1_100).unwrap();
    state.check_lease(None, 1_100).unwrap();
    assert_eq!(
        state.release_lease("tok-a", 1_100).unwrap_err().code,
        "LEASE_MISMATCH"
    );

    for (owner, ttl) in [("", 30_000), ("a", 0), ("a", MAX_LEASE_TTL_MS + 1)] {
        assert_eq!(
            state
                .claim_lease(owner, ttl, 1_000, "tok")
                .unwrap_err()
                .code,
            "INVALID_ARGUMENT"
        );
    }

    let claim =
        command(r#"{"id":"1","method":"space.claim","params":{"space":"s","owner":"agent-a"}}"#);
    match &claim.command {
        Command::Claim { owner, ttl_ms, .. } => {
            assert_eq!(owner, "agent-a");
            assert_eq!(*ttl_ms, DEFAULT_LEASE_TTL_MS);
        }
        other => panic!("unexpected command: {other:?}"),
    }
    let release =
        command(r#"{"id":"1","method":"space.release","params":{"space":"s","lease":"tok"}}"#);
    assert!(matches!(&release.command, Command::Release { lease, .. } if lease == "tok"));
}

#[test]
fn f20_mutating_commands_accept_an_optional_lease() {
    let click =
        command(r#"{"id":"1","method":"click","params":{"space":"s","x":1,"y":2,"lease":"tok"}}"#);
    assert!(click.command.requires_lease());
    assert_eq!(click.command.lease_token(), Some("tok"));
    let status = command(r#"{"id":"1","method":"status","params":{"space":"s"}}"#);
    assert!(!status.command.requires_lease());
    assert_eq!(status.command.lease_token(), None);
    let close =
        command(r#"{"id":"1","method":"space.close","params":{"space":"s","lease":"tok"}}"#);
    assert!(close.command.requires_lease());
    assert_eq!(close.command.lease_token(), Some("tok"));
    let claim = command(r#"{"id":"1","method":"space.claim","params":{"space":"s","owner":"a"}}"#);
    assert!(!claim.command.requires_lease());
}
#[test]
fn f20_every_mutating_command_accepts_a_lease() {
    let mutating = [
        r#"{"id":"1","method":"navigate","params":{"space":"s","url":"http://a","lease":"tok"}}"#,
        r#"{"id":"1","method":"viewport","params":{"space":"s","viewport":{"width":400,"height":300},"lease":"tok"}}"#,
        r#"{"id":"1","method":"click","params":{"space":"s","x":1,"y":2,"lease":"tok"}}"#,
        r#"{"id":"1","method":"type","params":{"space":"s","text":"x","lease":"tok"}}"#,
        r#"{"id":"1","method":"press","params":{"space":"s","key":"Enter","lease":"tok"}}"#,
        r#"{"id":"1","method":"fill","params":{"space":"s","text":"x","lease":"tok"}}"#,
        r#"{"id":"1","method":"clear","params":{"space":"s","lease":"tok"}}"#,
        r#"{"id":"1","method":"select","params":{"space":"s","ref":"r1","value":"b","lease":"tok"}}"#,
        r#"{"id":"1","method":"hover","params":{"space":"s","x":1,"y":2,"lease":"tok"}}"#,
        r#"{"id":"1","method":"drag","params":{"space":"s","from":{"x":1,"y":2},"to":{"x":3,"y":4},"lease":"tok"}}"#,
        r#"{"id":"1","method":"mouseMove","params":{"space":"s","x":1,"y":2,"lease":"tok"}}"#,
        r#"{"id":"1","method":"wheel","params":{"space":"s","x":1,"y":2,"deltaY":-100,"lease":"tok"}}"#,
        r#"{"id":"1","method":"scroll","params":{"space":"s","delta_y":-100,"lease":"tok"}}"#,
        r#"{"id":"1","method":"scrollTo","params":{"space":"s","y":10,"lease":"tok"}}"#,
        r#"{"id":"1","method":"scrollBy","params":{"space":"s","dy":10,"lease":"tok"}}"#,
        r#"{"id":"1","method":"back","params":{"space":"s","lease":"tok"}}"#,
        r#"{"id":"1","method":"forward","params":{"space":"s","lease":"tok"}}"#,
        r#"{"id":"1","method":"reload","params":{"space":"s","lease":"tok"}}"#,
        r#"{"id":"1","method":"act","params":{"space":"s","action":{"kind":"clear"},"lease":"tok"}}"#,
        r#"{"id":"1","method":"space.close","params":{"space":"s","lease":"tok"}}"#,
    ];
    for json in mutating {
        let request = command(json);
        assert!(request.command.requires_lease(), "{json}");
        assert_eq!(request.command.lease_token(), Some("tok"), "{json}");
    }
    for json in [
        r#"{"id":"1","method":"capabilities"}"#,
        r#"{"id":"1","method":"space.list"}"#,
        r#"{"id":"1","method":"status","params":{"space":"s"}}"#,
        r#"{"id":"1","method":"screenshot","params":{"space":"s"}}"#,
        r#"{"id":"1","method":"snapshot","params":{"space":"s"}}"#,
        r#"{"id":"1","method":"wait","params":{"space":"s","condition":{"kind":"load"}}}"#,
    ] {
        let request = command(json);
        assert!(!request.command.requires_lease(), "{json}");
    }
}
#[test]
fn f19_plan_schema_defaults_and_validation() {
    let request = command(
        r#"{"id":"1","method":"plan","params":{"space":"s","steps":[{"op":"navigate","url":"http://a"},{"op":"wait","condition":{"kind":"load"}}]}}"#,
    );
    match &request.command {
        Command::Plan {
            deadline_ms,
            stop_on_error,
            variables,
            steps,
            lease,
            ..
        } => {
            assert_eq!(*deadline_ms, DEFAULT_PLAN_DEADLINE_MS);
            assert!(*stop_on_error);
            assert!(variables.is_empty());
            assert!(lease.is_none());
            assert_eq!(steps.len(), 2);
        }
        other => panic!("unexpected command: {other:?}"),
    }
    request.command.validate().unwrap();
    assert!(request.command.requires_lease());

    let step = PlanStep::Navigate {
        url: "http://a".into(),
        as_var: None,
    };
    let too_many = Command::Plan {
        allow_evaluate: false,
        space: "s".into(),
        lease: None,
        deadline_ms: DEFAULT_PLAN_DEADLINE_MS,
        stop_on_error: true,
        variables: BTreeMap::new(),
        steps: vec![step; MAX_PLAN_STEPS + 1],
    };
    assert_eq!(too_many.validate().unwrap_err().code, "INVALID_ARGUMENT");
    for deadline in [0, MAX_PLAN_DEADLINE_MS + 1] {
        let plan = Command::Plan {
            allow_evaluate: false,
            space: "s".into(),
            lease: None,
            deadline_ms: deadline,
            stop_on_error: true,
            variables: BTreeMap::new(),
            steps: vec![PlanStep::Press {
                key: "Escape".into(),
                as_var: None,
            }],
        };
        assert_eq!(plan.validate().unwrap_err().code, "INVALID_ARGUMENT");
    }
    let mut variables = BTreeMap::new();
    variables.insert("bad-name".into(), "x".into());
    let plan = Command::Plan {
        allow_evaluate: false,
        space: "s".into(),
        lease: None,
        deadline_ms: DEFAULT_PLAN_DEADLINE_MS,
        stop_on_error: true,
        variables,
        steps: vec![PlanStep::Press {
            key: "Escape".into(),
            as_var: None,
        }],
    };
    assert_eq!(plan.validate().unwrap_err().code, "INVALID_ARGUMENT");
    assert!(
        serde_json::from_str::<Request>(
            r#"{"id":"1","method":"plan","params":{"space":"s","steps":[{"op":"evil"}]}}"#
        )
        .is_err()
    );
}

#[test]
fn f19_variable_interpolation_is_single_pass_and_strict() {
    let mut variables = BTreeMap::new();
    variables.insert("base".into(), "http://a".into());
    variables.insert("name".into(), "Ada".into());
    variables.insert("nested".into(), "${base}".into());
    assert_eq!(
        interpolate("${base}/login", &variables).unwrap(),
        "http://a/login"
    );
    assert_eq!(interpolate("hola ${name}", &variables).unwrap(), "hola Ada");
    // Variable values are not recursively expanded.
    assert_eq!(interpolate("${nested}", &variables).unwrap(), "${base}");
    assert_eq!(
        interpolate("${missing}", &variables).unwrap_err().code,
        "PLAN_VARIABLE_MISSING"
    );
    assert_eq!(
        interpolate("${unterminated", &variables).unwrap_err().code,
        "INVALID_ARGUMENT"
    );
    assert!(valid_variable_name("agent_1"));
    for invalid in ["", "1x", "a-b", "a b", "${x}"] {
        assert!(!valid_variable_name(invalid), "{invalid:?}");
    }

    let step: PlanStep = serde_json::from_str(
        r#"{"op":"fill","text":"hola ${name}","ref":"${ref}","revision":3,"as":"result"}"#,
    )
    .unwrap();
    variables.insert("ref".into(), "r7".into());
    let filled = step.interpolate(&variables).unwrap();
    match filled {
        PlanStep::Fill {
            text,
            reference,
            revision,
            as_var,
            ..
        } => {
            assert_eq!(text.as_deref(), Some("hola Ada"));
            assert_eq!(reference.as_deref(), Some("r7"));
            assert_eq!(revision, Some(3));
            assert_eq!(as_var.as_deref(), Some("result"));
        }
        other => panic!("unexpected step: {other:?}"),
    }

    let wait: PlanStep = serde_json::from_str(
        r#"{"op":"wait","condition":{"kind":"all","conditions":[{"kind":"selector","selector":".${name}"},{"kind":"url","url":"${base}/x"}]}}"#,
    )
    .unwrap();
    let wait = wait.interpolate(&variables).unwrap();
    match wait {
        PlanStep::Wait { condition, .. } => match condition {
            WaitCondition::All { conditions } => {
                assert!(
                    matches!(&conditions[0], WaitCondition::Selector { selector } if selector == ".Ada")
                );
                assert!(
                    matches!(&conditions[1], WaitCondition::Url { url, .. } if url == "http://a/x")
                );
            }
            other => panic!("unexpected condition: {other:?}"),
        },
        other => panic!("unexpected step: {other:?}"),
    }
}

#[test]
fn f19_step_validation_and_wait_budget() {
    let wait: PlanStep =
        serde_json::from_str(r#"{"op":"wait","condition":{"kind":"load"}}"#).unwrap();
    let command = wait.to_command("s", None, 300).unwrap();
    match command {
        Command::Wait { timeout_ms, .. } => assert_eq!(timeout_ms, 300),
        other => panic!("unexpected command: {other:?}"),
    }
    let wait_with_timeout: PlanStep =
        serde_json::from_str(r#"{"op":"wait","condition":{"kind":"load"},"timeoutMs":5000}"#)
            .unwrap();
    match wait_with_timeout.to_command("s", None, 250).unwrap() {
        Command::Wait { timeout_ms, .. } => assert_eq!(timeout_ms, 250),
        other => panic!("unexpected command: {other:?}"),
    }
    assert_eq!(
        wait_with_timeout.to_command("s", None, 0).unwrap_err().code,
        "PLAN_TIMEOUT"
    );
    assert!(should_stop_plan(true, true));
    assert!(!should_stop_plan(true, false));
    assert!(!should_stop_plan(false, true));

    let invalid_selector: PlanStep =
        serde_json::from_str(r#"{"op":"wait","condition":{"kind":"selector","selector":"  "}}"#)
            .unwrap();
    assert_eq!(
        invalid_selector.validate().unwrap_err().code,
        "INVALID_ARGUMENT"
    );
    let invalid_ref: PlanStep =
        serde_json::from_str(r#"{"op":"click","ref":"not-a-ref","as":"result"}"#).unwrap();
    assert_eq!(invalid_ref.validate().unwrap_err().code, "INVALID_ARGUMENT");
    let invalid_as: PlanStep =
        serde_json::from_str(r#"{"op":"press","key":"Escape","as":"bad-name"}"#).unwrap();
    assert_eq!(invalid_as.validate().unwrap_err().code, "INVALID_ARGUMENT");

    // Placeholders are allowed in URL, key and ref fields; validation uses neutral
    // values and the interpolated command is validated at execution time.
    for step in [
        r#"{"op":"navigate","url":"${base}/login"}"#,
        r#"{"op":"press","key":"${key}"}"#,
        r#"{"op":"click","ref":"${ref}"}"#,
        r#"{"op":"fill","text":"hola","ref":"${ref}"}"#,
    ] {
        let step: PlanStep = serde_json::from_str(step).unwrap();
        step.validate().unwrap();
    }
}

#[test]
fn f19_all_supported_step_ops_validate() {
    for json in [
        r#"{"op":"navigate","url":"http://a"}"#,
        r#"{"op":"wait","condition":{"kind":"selector","selector":".n"}}"#,
        r#"{"op":"click","x":1,"y":2}"#,
        r#"{"op":"click","ref":"r1","revision":0}"#,
        r#"{"op":"type","text":"x"}"#,
        r#"{"op":"fill","text":"x","ref":"r1"}"#,
        r#"{"op":"clear","ref":"r1"}"#,
        r#"{"op":"press","key":"Enter"}"#,
        r#"{"op":"select","ref":"r1","value":"b"}"#,
        r#"{"op":"select","ref":"r1","label":"Beta"}"#,
        r#"{"op":"hover","x":1,"y":2}"#,
        r#"{"op":"hover","ref":"r1"}"#,
        r#"{"op":"drag","from":{"ref":"r1"},"to":{"x":20,"y":30},"steps":4}"#,
        r#"{"op":"scrollTo","edge":"bottom"}"#,
        r#"{"op":"scrollTo","ref":"r1"}"#,
        r#"{"op":"scrollBy","dy":100}"#,
        r#"{"op":"snapshot","limit":10,"as":"snap"}"#,
        r#"{"op":"screenshot","as":"shot"}"#,
    ] {
        let step: PlanStep = serde_json::from_str(json).unwrap();
        step.validate()
            .unwrap_or_else(|error| panic!("{json}: {error:?}"));
    }
}
#[test]
fn f30_capture_bounds_reject_oversized_dimensions() {
    assert!(validate_capture_size(8192, 2048).is_ok());
    let error = validate_capture_size(8193, 1).unwrap_err();
    assert_eq!(error.code, "CAPTURE_TOO_LARGE");
    assert!(error.message.contains("8193x1"), "{}", error.message);
    let error = validate_capture_size(4097, 4096).unwrap_err();
    assert_eq!(error.code, "CAPTURE_TOO_LARGE");
    assert!(error.message.contains("4097x4096"), "{}", error.message);
    assert_eq!(
        validate_capture_size(0, 10).unwrap_err().code,
        "CAPTURE_TOO_LARGE"
    );
    assert_eq!(
        CaptureImage::new(8193, 1, vec![0; 8193 * 4])
            .unwrap_err()
            .code,
        "CAPTURE_TOO_LARGE"
    );
    assert_eq!(
        CaptureImage::new(2, 2, vec![0; 15]).unwrap_err().code,
        "INVALID_CAPTURE_IMAGE"
    );
}

#[test]
fn f30_crop_is_bounded_and_pixel_exact() {
    let mut rgba = vec![0u8; 4 * 3 * 4];
    for y in 0..3u32 {
        for x in 0..4u32 {
            let offset = ((y * 4 + x) * 4) as usize;
            rgba[offset] = (x * 10) as u8;
            rgba[offset + 1] = (y * 10) as u8;
            rgba[offset + 2] = 99;
            rgba[offset + 3] = 255;
        }
    }
    let image = CaptureImage::new(4, 3, rgba).unwrap();
    let crop = image
        .crop(&CaptureClip {
            x: 1,
            y: 1,
            width: 2,
            height: 2,
        })
        .unwrap();
    assert_eq!((crop.width, crop.height), (2, 2));
    assert_eq!(&crop.rgba[0..4], &[10, 10, 99, 255]);
    assert_eq!(&crop.rgba[4..8], &[20, 10, 99, 255]);
    let edge = image
        .crop(&CaptureClip {
            x: 3,
            y: 2,
            width: 1,
            height: 1,
        })
        .unwrap();
    assert_eq!(&edge.rgba[0..4], &[30, 20, 99, 255]);

    for clip in [
        CaptureClip {
            x: 0,
            y: 0,
            width: 0,
            height: 1,
        },
        CaptureClip {
            x: -1,
            y: 0,
            width: 1,
            height: 1,
        },
    ] {
        let error = image.crop(&clip).unwrap_err();
        assert_eq!(error.code, "INVALID_CAPTURE_CLIP", "{error:?}");
    }
    let outside = image
        .crop(&CaptureClip {
            x: 3,
            y: 1,
            width: 2,
            height: 2,
        })
        .unwrap_err();
    assert_eq!(outside.code, "CAPTURE_CLIP_OUT_OF_BOUNDS");
    assert!(outside.message.contains("4x3"), "{}", outside.message);
}

#[test]
fn f30_stitch_copies_tiles_without_overruns() {
    let red = CaptureImage::new(2, 2, [255, 0, 0, 255].repeat(4)).unwrap();
    let blue = CaptureImage::new(1, 2, [0, 0, 255, 255].repeat(2)).unwrap();
    let image = stitch_capture(
        3,
        2,
        &[
            CaptureTile {
                x: 0,
                y: 0,
                image: red,
            },
            CaptureTile {
                x: 2,
                y: 0,
                image: blue,
            },
        ],
    )
    .unwrap();
    assert_eq!((image.width, image.height), (3, 2));
    assert_eq!(&image.rgba[0..4], &[255, 0, 0, 255]);
    assert_eq!(&image.rgba[(2 * 4)..(2 * 4 + 4)], &[0, 0, 255, 255]);
    assert_eq!(&image.rgba[(3 * 4)..(3 * 4 + 4)], &[255, 0, 0, 255]);

    let overflow = stitch_capture(
        3,
        2,
        &[CaptureTile {
            x: 2,
            y: 0,
            image: CaptureImage::new(2, 1, vec![0; 8]).unwrap(),
        }],
    )
    .unwrap_err();
    assert_eq!(overflow.code, "CAPTURE_TILE_OUT_OF_BOUNDS");
    assert_eq!(
        stitch_capture(3, 2, &[]).unwrap_err().code,
        "INVALID_CAPTURE_IMAGE"
    );
}

#[test]
fn f30_cursor_overlay_is_clipped_and_branded() {
    let mut image = CaptureImage::new(40, 40, [0, 0, 0, 255].repeat(40 * 40)).unwrap();
    assert!(image.overlay_cursor(10, 10, theme::AGENT_CURSOR));
    let mut canal = 0;
    let mut sal = 0;
    for pixel in image.rgba.as_chunks::<4>().0 {
        if pixel[0..3] == [theme::CANAL.r, theme::CANAL.g, theme::CANAL.b] {
            canal += 1;
        }
        if pixel[0..3] == [theme::SAL.r, theme::SAL.g, theme::SAL.b] {
            sal += 1;
        }
        assert_eq!(pixel[3], 255);
    }
    assert!(canal > 20, "canal pixels: {canal}");
    assert!(sal > 5, "sal pixels: {sal}");
    assert!(!image.overlay_cursor(-100, -100, theme::AGENT_CURSOR));
    assert!(image.overlay_cursor(-2, -2, theme::AGENT_CURSOR));
}

#[test]
fn f30_screenshot_mode_validation_and_backward_compatibility() {
    let legacy: Request = serde_json::from_str(
        r#"{"id":"1","method":"screenshot","params":{"space":"s","min_generation":7}}"#,
    )
    .unwrap();
    match &legacy.command {
        Command::Screenshot {
            mode,
            cursor,
            format,
            min_generation,
            ..
        } => {
            assert_eq!(*mode, CaptureMode::Viewport);
            assert!(!*cursor);
            assert_eq!(format, "png");
            assert_eq!(*min_generation, Some(7));
        }
        other => panic!("unexpected command: {other:?}"),
    }
    legacy.command.validate().unwrap();

    let element: Request = serde_json::from_str(
        r#"{"id":"1","method":"screenshot","params":{"space":"s","mode":"element","ref":"r12","revision":4}}"#,
    )
    .unwrap();
    element.command.validate().unwrap();
    let clip: Request = serde_json::from_str(
        r#"{"id":"1","method":"screenshot","params":{"space":"s","mode":"clip","clip":{"x":1,"y":2,"width":30,"height":40}}}"#,
    )
    .unwrap();
    clip.command.validate().unwrap();

    for (json, code) in [
        (
            r#"{"id":"1","method":"screenshot","params":{"space":"s","format":"jpeg"}}"#,
            "UNSUPPORTED_FORMAT",
        ),
        (
            r#"{"id":"1","method":"screenshot","params":{"space":"s","format":"webp"}}"#,
            "UNSUPPORTED_FORMAT",
        ),
        (
            r#"{"id":"1","method":"screenshot","params":{"space":"s","mode":"element"}}"#,
            "INVALID_ARGUMENT",
        ),
        (
            r#"{"id":"1","method":"screenshot","params":{"space":"s","mode":"element","ref":"bad"}}"#,
            "INVALID_ARGUMENT",
        ),
        (
            r#"{"id":"1","method":"screenshot","params":{"space":"s","mode":"clip"}}"#,
            "INVALID_ARGUMENT",
        ),
        (
            r#"{"id":"1","method":"screenshot","params":{"space":"s","mode":"clip","clip":{"x":-1,"y":0,"width":2,"height":2}}}"#,
            "INVALID_CAPTURE_CLIP",
        ),
        (
            r#"{"id":"1","method":"screenshot","params":{"space":"s","mode":"fullPage","minGeneration":1}}"#,
            "INVALID_ARGUMENT",
        ),
        (
            r#"{"id":"1","method":"screenshot","params":{"space":"s","mode":"viewport","clip":{"x":0,"y":0,"width":2,"height":2}}}"#,
            "INVALID_ARGUMENT",
        ),
        (
            r#"{"id":"1","method":"screenshot","params":{"space":"s","mode":"clip","clip":{"x":0,"y":0,"width":9000,"height":2}}}"#,
            "CAPTURE_TOO_LARGE",
        ),
    ] {
        let request: Request = serde_json::from_str(json).unwrap();
        assert_eq!(request.command.validate().unwrap_err().code, code, "{json}");
    }
}
fn resource_record(
    id: u64,
    url: &str,
    resource_type: &str,
    status: Option<i32>,
    started_at_ms: u64,
) -> ResourceRecord {
    ResourceRecord {
        id,
        url: url.to_string(),
        method: "GET".into(),
        resource_type: resource_type.into(),
        mime: Some("application/octet-stream".into()),
        status,
        error: None,
        initiator: Some("https://example.test/?token=init".into()),
        started_at_ms,
        duration_ms: Some(12),
        received_bytes: Some(100),
        cache_control: None,
        expires: None,
        age: None,
        redirects: Vec::new(),
        main_frame: Some(false),
        x_robots_tag: None,
        is_navigation: false,
        completed: true,
        route: None,
    }
}

#[test]
fn f26_redaction_removes_sensitive_query_values_and_console_secrets() {
    let redacted = redact_url(
        "https://example.test/path?token=abc123&ok=1&email=me%40example.test&api_key=k&session=s",
    );
    assert!(
        redacted.contains("token=%5Bredacted%5D") || redacted.contains("token=[redacted]"),
        "{redacted}"
    );
    assert!(!redacted.contains("abc123"), "{redacted}");
    assert!(!redacted.contains("me%40example.test"), "{redacted}");
    assert!(!redacted.contains("api_key=k"), "{redacted}");
    assert!(!redacted.contains("session=s"), "{redacted}");
    assert!(redacted.contains("ok=1"), "{redacted}");

    let console =
        redact_console_message("password=hunter2 token: abc123 Authorization: Bearer topsecret");
    assert!(!console.contains("hunter2"), "{console}");
    assert!(!console.contains("abc123"), "{console}");
    assert!(!console.contains("topsecret"), "{console}");
    assert!(console.contains("redacted"), "{console}");
    let (long, truncated) = sanitize_console_message(&"x".repeat(MAX_CONSOLE_MESSAGE_BYTES + 100));
    assert!(truncated);
    assert!(long.len() <= MAX_CONSOLE_MESSAGE_BYTES);
    assert!(long.ends_with("[truncated]"), "{long}");
}

#[test]
fn f26_resource_filters_pagination_and_summary() {
    let mut buffer = ResourceBuffer::default();
    for (index, (kind, status, started)) in [
        ("script", Some(200), 10),
        ("stylesheet", Some(404), 20),
        ("image", Some(200), 30),
        ("script", Some(500), 40),
    ]
    .into_iter()
    .enumerate()
    {
        let mut record = resource_record(
            index as u64 + 1,
            &format!("https://example.test/{kind}?token=secret{index}&id={index}"),
            kind,
            status,
            started,
        );
        record.mime = Some(match kind {
            "script" => "application/javascript".into(),
            "stylesheet" => "text/css".into(),
            _ => "image/png".into(),
        });
        buffer.start(record);
    }
    assert_eq!(buffer.records().len(), 4);
    assert!(buffer.records()[0].url.contains("redacted"));
    assert!(
        buffer.records()[0]
            .initiator
            .as_deref()
            .unwrap()
            .contains("redacted")
    );

    let all = ResourceQuery {
        limit: 2,
        ..ResourceQuery::default()
    };
    let page = buffer.query(&all);
    assert_eq!(page["count"], 2);
    assert_eq!(page["total"], 4);
    assert_eq!(page["nextCursor"], 2);
    assert_eq!(page["truncated"], true);
    assert_eq!(page["uniqueUrls"], 4);

    let filtered = ResourceQuery {
        resource_type: Some("script".into()),
        status: Some(200),
        limit: 50,
        ..ResourceQuery::default()
    };
    let page = buffer.query(&filtered);
    assert_eq!(page["total"], 1);
    assert_eq!(page["records"][0]["resourceType"], "script");

    let since = ResourceQuery {
        since: Some(25),
        limit: 50,
        ..ResourceQuery::default()
    };
    let page = buffer.query(&since);
    assert_eq!(page["total"], 2);

    let url = ResourceQuery {
        url_contains: Some("style".into()),
        limit: 50,
        ..ResourceQuery::default()
    };
    assert_eq!(buffer.query(&url)["total"], 1);

    let summary = ResourceQuery {
        summary_only: true,
        limit: 50,
        ..ResourceQuery::default()
    };
    let page = buffer.query(&summary);
    assert_eq!(page["summary"]["total"], 4);
    assert_eq!(page["summary"]["uniqueUrls"], 4);
    assert_eq!(page["summary"]["byType"]["script"], 2);
    assert_eq!(page["summary"]["byMime"]["script"], 2);
    assert_eq!(page["summary"]["byStatus"]["4xx"], 1);
    assert!(page.get("records").is_none());
}

#[test]
fn f26_resource_buffer_is_bounded() {
    let mut buffer = ResourceBuffer::default();
    for index in 0..(MAX_RESOURCES + 5) {
        buffer.start(resource_record(
            index as u64,
            &format!("https://example.test/{index}"),
            "other",
            Some(200),
            index as u64,
        ));
    }
    assert_eq!(buffer.records().len(), MAX_RESOURCES);
    assert_eq!(buffer.dropped(), 5);
    assert_eq!(buffer.records()[0].id, 5);
}

#[test]
fn f26_console_filtering_redaction_and_bounds() {
    let mut buffer = ConsoleBuffer::default();
    buffer.push(
        "error",
        Some("https://example.test/app.js?token=source-secret"),
        Some(7),
        "password=hunter2 boom",
        10,
    );
    buffer.push("info", None, None, "hello", 20);
    let errors = buffer.query(Some("error"), None, 10);
    assert_eq!(errors["count"], 1);
    let record = &errors["records"][0];
    assert!(!record["message"].as_str().unwrap().contains("hunter2"));
    assert!(!record["source"].as_str().unwrap().contains("source-secret"));
    assert_eq!(record["line"], 7);
    assert_eq!(record["level"], "error");
    for index in 0..MAX_CONSOLE_MESSAGES {
        buffer.push(
            "log",
            None,
            None,
            &format!("message {index}"),
            30 + index as u64,
        );
    }
    assert_eq!(buffer.messages().len(), MAX_CONSOLE_MESSAGES);
    assert!(buffer.dropped() >= 2);
    let recent = buffer.query(None, Some(30 + MAX_CONSOLE_MESSAGES as u64 - 2), 10);
    assert_eq!(recent["count"], 2);
}

#[test]
fn f26_mime_and_resource_type_mapping() {
    assert_eq!(mime_family("text/css; charset=utf-8"), "stylesheet");
    assert_eq!(mime_family("application/javascript"), "script");
    assert_eq!(mime_family("text/javascript"), "script");
    assert_eq!(mime_family("image/png"), "image");
    assert_eq!(mime_family("font/woff2"), "font");
    assert_eq!(mime_family("application/json"), "json");
    assert_eq!(mime_family("text/html"), "document");
    assert_eq!(mime_family("video/mp4"), "media");
    assert_eq!(mime_family("application/octet-stream"), "other");
}

#[test]
fn f26_commands_validate_resources_console_and_assets() {
    for json in [
        r#"{"id":"1","method":"resources","params":{"space":"s","limit":20,"since":5,"type":"script","status":200,"urlContains":"app","summaryOnly":true}}"#,
        r#"{"id":"1","method":"console","params":{"space":"s","level":"error","since":5,"limit":20,"clear":false}}"#,
        r#"{"id":"1","method":"assets","params":{"space":"s"}}"#,
    ] {
        let request: Request = serde_json::from_str(json).unwrap();
        request.command.validate().unwrap();
    }
    for json in [
        r#"{"id":"1","method":"resources","params":{"space":"s","limit":0}}"#,
        r#"{"id":"1","method":"resources","params":{"space":"s","limit":501}}"#,
        r#"{"id":"1","method":"console","params":{"space":"s","limit":0}}"#,
        r#"{"id":"1","method":"console","params":{"space":"s","level":"nope"}}"#,
    ] {
        let request: Request = serde_json::from_str(json).unwrap();
        assert_eq!(
            request.command.validate().unwrap_err().code,
            "INVALID_ARGUMENT",
            "{json}"
        );
    }
}
#[test]
fn f29_emulation_patch_validation_and_merge() {
    let patch = EmulationState {
        dpr: Some(2.0),
        user_agent: Some("NautazTest/1.0".into()),
        accept_language: Some("en-US,en;q=0.9".into()),
        timezone: Some("America/New_York".into()),
        color_scheme: Some("dark".into()),
        reduced_motion: Some("reduce".into()),
        touch: Some(true),
        ..Default::default()
    };
    validate_emulation_patch(&patch, false).unwrap();
    let mut state = EmulationState::default();
    merge_emulation(&mut state, &patch);
    assert_eq!(state.dpr, Some(2.0));
    assert_eq!(state.color_scheme.as_deref(), Some("dark"));
    assert_eq!(state.touch, Some(true));
    state.reset();
    assert_eq!(state, EmulationState::default());

    for patch in [
        EmulationState {
            dpr: Some(0.0),
            ..Default::default()
        },
        EmulationState {
            dpr: Some(5.0),
            ..Default::default()
        },
        EmulationState {
            user_agent: Some("x".repeat(1025)),
            ..Default::default()
        },
        EmulationState {
            accept_language: Some("x".repeat(201)),
            ..Default::default()
        },
        EmulationState {
            timezone: Some(" ".into()),
            ..Default::default()
        },
        EmulationState {
            color_scheme: Some("sepia".into()),
            ..Default::default()
        },
        EmulationState {
            reduced_motion: Some("sometimes".into()),
            ..Default::default()
        },
    ] {
        assert_eq!(
            validate_emulation_patch(&patch, false).unwrap_err().code,
            "INVALID_EMULATION",
            "{patch:?}"
        );
    }
    assert_eq!(
        validate_emulation_patch(&EmulationState::default(), false)
            .unwrap_err()
            .code,
        "INVALID_EMULATION"
    );
    assert_eq!(
        validate_emulation_patch(
            &EmulationState {
                dpr: Some(2.0),
                ..Default::default()
            },
            true
        )
        .unwrap_err()
        .code,
        "INVALID_EMULATION"
    );
    validate_emulation_patch(&EmulationState::default(), true).unwrap();
}

#[test]
fn f29_emulation_status_shape_and_lease_gate() {
    let state = SpaceState::new(Viewport::default());
    let json = state.to_json(0);
    assert!(json["emulation"].is_object(), "{json}");
    assert!(json["emulation"]["dpr"].is_null());
    assert!(json["emulation"]["userAgent"].is_null());
    let request: Request = serde_json::from_str(
        r#"{"id":"1","method":"emulation","params":{"space":"s","dpr":1.5,"userAgent":"X","acceptLanguage":"es-ES","timezone":"UTC","colorScheme":"light","reducedMotion":"no-preference","touch":false}}"#,
    )
    .unwrap();
    request.command.validate().unwrap();
    assert!(request.command.requires_lease());
}

#[test]
fn f29_emulation_command_validation_and_reset() {
    for json in [
        r#"{"id":"1","method":"emulation","params":{"space":"s","reset":true}}"#,
        r#"{"id":"1","method":"emulation","params":{"space":"s","dpr":2.0}}"#,
        r#"{"id":"1","method":"emulation","params":{"space":"s","colorScheme":"dark","reducedMotion":"reduce"}}"#,
    ] {
        let request: Request = serde_json::from_str(json).unwrap();
        request.command.validate().unwrap();
    }
    for (json, code) in [
        (
            r#"{"id":"1","method":"emulation","params":{"space":"s"}}"#,
            "INVALID_EMULATION",
        ),
        (
            r#"{"id":"1","method":"emulation","params":{"space":"s","reset":true,"dpr":1.0}}"#,
            "INVALID_EMULATION",
        ),
        (
            r#"{"id":"1","method":"emulation","params":{"space":"s","dpr":0.1}}"#,
            "INVALID_EMULATION",
        ),
        (
            r#"{"id":"1","method":"emulation","params":{"space":"s","colorScheme":"sepia"}}"#,
            "INVALID_EMULATION",
        ),
        (
            r#"{"id":"1","method":"emulation","params":{"space":"s","reducedMotion":"maybe"}}"#,
            "INVALID_EMULATION",
        ),
    ] {
        let request: Request = serde_json::from_str(json).unwrap();
        assert_eq!(request.command.validate().unwrap_err().code, code, "{json}");
    }
}
fn consent_event(index: u64) -> ConsentEvent {
    ConsentEvent {
        timestamp_ms: index,
        action: "reject".into(),
        target: "Reject all".into(),
        target_ref: None,
        target_selector: Some("#reject".into()),
        target_text: Some("Reject all".into()),
        url: "https://example.test/".into(),
        navigation_id: 1,
        result: "clicked".into(),
    }
}

#[test]
fn f55_consent_validation_requires_explicit_target_and_marketing() {
    validate_consent("reject", Some("r1"), None, None, false).unwrap();
    validate_consent("reject", None, Some("#reject"), None, false).unwrap();
    validate_consent("reject", None, None, Some("Reject all"), false).unwrap();
    assert_eq!(
        validate_consent("accept", None, Some("#accept"), None, false)
            .unwrap_err()
            .code,
        "CONSENT_MARKETING_NOT_CONFIRMED"
    );
    validate_consent("accept", None, Some("#accept"), None, true).unwrap();
    for (reference, selector, text) in [
        (None, None, None),
        (Some("r1"), Some("#a"), None),
        (None, Some("#a"), Some("Accept")),
    ] {
        assert_eq!(
            validate_consent("reject", reference, selector, text, false)
                .unwrap_err()
                .code,
            "INVALID_CONSENT_TARGET"
        );
    }
    assert_eq!(
        validate_consent("reject", Some("bad"), None, None, false)
            .unwrap_err()
            .code,
        "INVALID_CONSENT_TARGET"
    );
    assert_eq!(
        validate_consent("reject", None, Some(" "), None, false)
            .unwrap_err()
            .code,
        "INVALID_CONSENT_TARGET"
    );
    assert_eq!(
        validate_consent("reject", None, None, Some(" "), false)
            .unwrap_err()
            .code,
        "INVALID_CONSENT_TARGET"
    );
    assert_eq!(
        validate_consent("maybe", None, Some("#a"), None, false)
            .unwrap_err()
            .code,
        "INVALID_CONSENT_TARGET"
    );
}

#[test]
fn f55_consent_events_are_bounded_and_status_is_visible() {
    let mut timeline = ConsentTimeline::default();
    for index in 0..(MAX_CONSENT_EVENTS + 3) {
        timeline.push(consent_event(index as u64));
    }
    assert_eq!(timeline.events().len(), MAX_CONSENT_EVENTS);
    assert_eq!(timeline.dropped(), 3);
    assert_eq!(timeline.events()[0].timestamp_ms, 3);

    let mut state = SpaceState::new(Viewport::default());
    state.consent.push(consent_event(9));
    state.consent.push(consent_event(10));
    let json = state.to_json(0);
    assert_eq!(json["consentEvents"].as_array().unwrap().len(), 2);
    assert_eq!(json["consentEventsDropped"], 0);
    assert_eq!(json["consentEvents"][0]["action"], "reject");
    assert_eq!(json["consentEvents"][0]["url"], "https://example.test/");
}

#[test]
fn f55_consent_command_validation_and_lease() {
    let request: Request = serde_json::from_str(
        r#"{"id":"1","method":"consent","params":{"space":"s","action":"reject","selector":".reject"}}"#,
    )
    .unwrap();
    request.command.validate().unwrap();
    assert!(request.command.requires_lease());
    let request: Request = serde_json::from_str(
        r#"{"id":"1","method":"consent","params":{"space":"s","action":"accept","text":"Accept all","acceptMarketing":true}}"#,
    )
    .unwrap();
    request.command.validate().unwrap();
    for json in [
        r#"{"id":"1","method":"consent","params":{"space":"s","action":"accept","selector":".a"}}"#,
        r#"{"id":"1","method":"consent","params":{"space":"s","action":"reject","selector":".a","text":"A"}}"#,
        r#"{"id":"1","method":"consent","params":{"space":"s","action":"reject"}}"#,
    ] {
        let request: Request = serde_json::from_str(json).unwrap();
        assert_eq!(
            request.command.validate().unwrap_err().code,
            if json.contains("accept") {
                "CONSENT_MARKETING_NOT_CONFIRMED"
            } else {
                "INVALID_CONSENT_TARGET"
            },
            "{json}"
        );
    }
}
#[test]
fn f33_metric_normalization_and_validity() {
    let ttfb = Metric::number("ttfb", Some(123.5), "ms", "navigation-timing", "navigation");
    assert!(ttfb.valid);
    assert!(ttfb.available);
    assert_eq!(ttfb.value, Some(json!(123.5)));
    let negative = Metric::number("load", Some(-1.0), "ms", "navigation-timing", "navigation");
    assert!(!negative.valid);
    assert!(negative.reason.as_deref().unwrap().contains("negative"));
    let missing = Metric::number("lcp", None, "ms", "performance-observer", "page");
    assert!(!missing.valid);
    assert!(missing.reason.is_some());

    let inp = unavailable_inp();
    assert_eq!(inp.name, "inp");
    assert_eq!(inp.unit, "ms");
    assert!(!inp.valid);
    assert!(!inp.available);
    assert_eq!(inp.reason.as_deref(), Some("no interaction"));
    assert!(inp.value.is_none());

    let heap = Metric::number(
        "jsHeapUsed",
        Some(1024.0),
        "bytes",
        "performance.memory",
        "environment",
    );
    assert!(heap.valid);
    assert_eq!(heap.source, "performance.memory");
}

#[test]
fn f33_metric_scopes_and_resource_bound() {
    assert_eq!(validate_metric_scope("page").unwrap(), MetricScope::Page);
    assert_eq!(
        validate_metric_scope("resources").unwrap(),
        MetricScope::Resources
    );
    assert_eq!(validate_metric_scope("all").unwrap(), MetricScope::All);
    assert_eq!(
        validate_metric_scope("bogus").unwrap_err().code,
        "INVALID_METRIC_SCOPE"
    );

    let entries: Vec<Value> = (0..5)
        .map(|index| json!({"name":format!("r{index}"),"startTime":index}))
        .collect();
    let (bounded, total, truncated) = bound_resource_entries(entries.clone(), 3);
    assert_eq!(bounded.len(), 3);
    assert_eq!(total, 5);
    assert!(truncated);
    let (all, total, truncated) = bound_resource_entries(entries, 10);
    assert_eq!(all.len(), 5);
    assert_eq!(total, 5);
    assert!(!truncated);
}

#[test]
fn f33_metrics_command_validation() {
    for json in [
        r#"{"id":"1","method":"metrics","params":{"space":"s"}}"#,
        r#"{"id":"1","method":"metrics","params":{"space":"s","scope":"page","limit":50}}"#,
        r#"{"id":"1","method":"metrics","params":{"space":"s","scope":"resources","limit":500,"since":10}}"#,
    ] {
        let request: Request = serde_json::from_str(json).unwrap();
        request.command.validate().unwrap();
        assert!(!request.command.requires_lease());
    }
    for (json, code) in [
        (
            r#"{"id":"1","method":"metrics","params":{"space":"s","scope":"bogus"}}"#,
            "INVALID_METRIC_SCOPE",
        ),
        (
            r#"{"id":"1","method":"metrics","params":{"space":"s","limit":0}}"#,
            "INVALID_ARGUMENT",
        ),
        (
            r#"{"id":"1","method":"metrics","params":{"space":"s","limit":501}}"#,
            "INVALID_ARGUMENT",
        ),
    ] {
        let request: Request = serde_json::from_str(json).unwrap();
        assert_eq!(request.command.validate().unwrap_err().code, code, "{json}");
    }
}
#[test]
fn f34_crux_command_validation() {
    let valid = [
        r#"{"id":"1","method":"crux","params":{"url":"https://example.com/page","formFactor":"DESKTOP","metrics":["largest_contentful_paint"]}}"#,
        r#"{"id":"1","method":"crux","params":{"origin":"https://example.com"}}"#,
        r#"{"id":"1","method":"crux","params":{"url":"http://127.0.0.1:1234/","allowInternal":true}}"#,
    ];
    for json in valid {
        let request: Request = serde_json::from_str(json).unwrap();
        request.command.validate().unwrap();
        assert!(!request.command.requires_lease());
    }
    for (json, code) in [
        (
            r#"{"id":"1","method":"crux","params":{}}"#,
            "INVALID_ARGUMENT",
        ),
        (
            r#"{"id":"1","method":"crux","params":{"url":"http://localhost:3000/"}}"#,
            "CRUX_INTERNAL_URL",
        ),
        (
            r#"{"id":"1","method":"crux","params":{"url":"ftp://example.com/file"}}"#,
            "CRUX_INTERNAL_URL",
        ),
        (
            r#"{"id":"1","method":"crux","params":{"url":"https://example.com/","formFactor":"WATCH"}}"#,
            "INVALID_ARGUMENT",
        ),
    ] {
        let request: Request = serde_json::from_str(json).unwrap();
        assert_eq!(request.command.validate().unwrap_err().code, code, "{json}");
    }
}
#[test]
fn f37_cancel_command_is_control_and_not_lease_gated() {
    let request: Request = serde_json::from_str(
        r#"{"id":"1","method":"cancel","params":{"space":"s","reason":"stop"}}"#,
    )
    .unwrap();
    request.command.validate().unwrap();
    assert!(!request.command.requires_lease());
    assert_eq!(request.command.lease_token(), None);
    let global: Request =
        serde_json::from_str(r#"{"id":"1","method":"cancel","params":{}}"#).unwrap();
    global.command.validate().unwrap();
    assert!(!global.command.requires_lease());
    let empty: Request =
        serde_json::from_str(r#"{"id":"1","method":"cancel","params":{"space":""}}"#).unwrap();
    assert_eq!(
        empty.command.validate().unwrap_err().code,
        "INVALID_ARGUMENT"
    );
}

#[test]
fn f36_dialog_and_policy_commands_validate() {
    let parse = |json: &str| -> Request { serde_json::from_str(json).unwrap() };
    let ok = [
        r#"{"id":"1","method":"dialog","params":{"space":"s","action":"accept"}}"#,
        r#"{"id":"1","method":"dialog","params":{"space":"s","action":"accept","promptText":"hola"}}"#,
        r#"{"id":"1","method":"dialog","params":{"space":"s","action":"dismiss"}}"#,
        r#"{"id":"1","method":"policy","params":{"space":"s","dialogs":"accept"}}"#,
        r#"{"id":"1","method":"policy","params":{"space":"s","popups":"sameSpace","dialogTimeoutMs":500}}"#,
    ];
    for json in ok {
        let request = parse(json);
        request
            .command
            .validate()
            .unwrap_or_else(|e| panic!("{json}: {e:?}"));
        assert!(request.command.requires_lease(), "{json}");
    }
    let bad = [
        r#"{"id":"1","method":"dialog","params":{"space":"s","action":"maybe"}}"#,
        r#"{"id":"1","method":"dialog","params":{"space":"s","action":"dismiss","promptText":"x"}}"#,
        r#"{"id":"1","method":"policy","params":{"space":"s"}}"#,
        r#"{"id":"1","method":"policy","params":{"space":"s","dialogs":"auto"}}"#,
        r#"{"id":"1","method":"policy","params":{"space":"s","popups":"tab"}}"#,
        r#"{"id":"1","method":"policy","params":{"space":"s","dialogTimeoutMs":0}}"#,
        r#"{"id":"1","method":"policy","params":{"space":"s","dialogTimeoutMs":300001}}"#,
    ];
    for json in bad {
        assert_eq!(
            parse(json).command.validate().unwrap_err().code,
            "INVALID_ARGUMENT",
            "{json}"
        );
    }
    let long = "x".repeat(MAX_TEXT_BYTES + 1);
    assert!(validate_dialog_answer("accept", Some(&long)).is_err());
    assert!(
        serde_json::from_str::<Request>(
            r#"{"id":"1","method":"dialog","params":{"space":"s","action":"accept","extra":1}}"#
        )
        .is_err()
    );
}

#[test]
fn f36_dialog_and_popup_decisions() {
    assert_eq!(decide_dialog(DialogPolicy::Manual), None);
    assert_eq!(decide_dialog(DialogPolicy::Accept), Some(true));
    assert_eq!(decide_dialog(DialogPolicy::Dismiss), Some(false));
    let url = "https://example.test/next";
    assert_eq!(
        decide_popup(PopupPolicy::Child, url, 1, 8),
        PopupDecision::Child
    );
    assert_eq!(
        decide_popup(PopupPolicy::Child, url, 8, 8),
        PopupDecision::Blocked("SPACE_LIMIT".into())
    );
    assert_eq!(
        decide_popup(PopupPolicy::SameSpace, url, 8, 8),
        PopupDecision::SameSpace
    );
    assert_eq!(
        decide_popup(PopupPolicy::Block, url, 1, 8),
        PopupDecision::Blocked("POLICY_BLOCK".into())
    );
    for blank in ["", "about:blank"] {
        assert_eq!(
            decide_popup(PopupPolicy::Child, blank, 1, 8),
            PopupDecision::Blocked("BLANK_POPUP".into())
        );
    }
    for unsupported in [
        "javascript:alert(1)",
        "file:///etc/passwd",
        "https://u:p@h/",
    ] {
        assert_eq!(
            decide_popup(PopupPolicy::SameSpace, unsupported, 1, 8),
            PopupDecision::Blocked("UNSUPPORTED_URL".into())
        );
    }
    assert_eq!(
        PopupPolicy::parse("sameSpace").unwrap().as_str(),
        "sameSpace"
    );
    assert_eq!(DialogPolicy::parse("dismiss").unwrap().as_str(), "dismiss");
    let defaults = PagePolicies::default();
    assert_eq!(defaults.dialogs, DialogPolicy::Manual);
    assert_eq!(defaults.popups, PopupPolicy::Child);
    assert_eq!(defaults.dialog_timeout_ms, DEFAULT_DIALOG_TIMEOUT_MS);
}

#[test]
fn f36_page_events_are_bounded_and_visible_in_status() {
    let message = "é".repeat(MAX_DIALOG_MESSAGE_BYTES);
    let bounded = bounded_dialog_text(&message);
    assert!(bounded.len() <= MAX_DIALOG_MESSAGE_BYTES);
    assert!(bounded.chars().all(|c| c == 'é'));
    let mut state = SpaceState::new(Viewport::default());
    for index in 0..(MAX_PAGE_EVENTS + 3) {
        state.popup_events.push(PopupEvent {
            timestamp_ms: index as u64,
            url: "https://example.test/".into(),
            disposition: "newForegroundTab".into(),
            target_name: None,
            user_gesture: true,
            policy: "block".into(),
            result: "blocked".into(),
            child_space: None,
            reason: Some("POLICY_BLOCK".into()),
        });
    }
    state.dialog = Some(PendingDialog {
        kind: "prompt".into(),
        message: "Name?".into(),
        default_prompt: Some("anon".into()),
        url: "https://example.test/".into(),
        opened_at: 1,
        timeout_at: 30_001,
    });
    state.opener_space = Some("parent".into());
    let json = state.to_json(0);
    assert_eq!(
        json["popupEvents"].as_array().unwrap().len(),
        MAX_PAGE_EVENTS
    );
    assert_eq!(json["popupEventsDropped"], 3);
    assert_eq!(json["popupEvents"][0]["reason"], "POLICY_BLOCK");
    assert_eq!(json["dialog"]["type"], "prompt");
    assert_eq!(json["dialog"]["defaultPrompt"], "anon");
    assert_eq!(json["dialogEvents"], json!([]));
    assert_eq!(json["openerSpace"], "parent");
    assert_eq!(
        json["policies"],
        json!({
            "dialogs":"manual","dialogTimeoutMs":30000,"popups":"child",
            "downloads":"deny","downloadMaxBytes":DEFAULT_DOWNLOAD_MAX_BYTES,
            "downloadQuotaBytes":DEFAULT_DOWNLOAD_QUOTA_BYTES,
            "routes":"deny","evaluate":"deny","state":"allow","heap":"deny",
            "credentials":"deny"
        })
    );
}

#[test]
fn f35_download_names_are_sanitized_to_one_component() {
    let cases = [
        ("report.pdf", "report.pdf"),
        ("../../etc/passwd", "passwd"),
        ("..\\..\\Windows\\win.ini", "win.ini"),
        ("C:\\Users\\me\\evil.exe", "evil.exe"),
        ("/abs/path/x.txt", "x.txt"),
        ("..", "download"),
        ("...", "download"),
        ("", "download"),
        ("dir/", "download"),
        (".bashrc", "bashrc"),
        ("a\u{0}b\nc\u{7f}.txt", "abc.txt"),
        ("we<i>rd:na|me?.txt", "we_i_rd_na_me_.txt"),
        ("trailing. . ", "trailing"),
        ("CON.txt", "_CON.txt"),
        ("nul", "_nul"),
    ];
    for (input, expected) in cases {
        assert_eq!(sanitize_download_name(input), expected, "{input:?}");
    }
    let long = format!("{}.tar.gz", "x".repeat(400));
    let bounded = sanitize_download_name(&long);
    assert!(
        bounded.len() <= MAX_DOWNLOAD_NAME_BYTES,
        "{}",
        bounded.len()
    );
    assert!(bounded.ends_with(".gz"));
    let multibyte = "ñ".repeat(200);
    assert!(sanitize_download_name(&multibyte).len() <= MAX_DOWNLOAD_NAME_BYTES);
}

#[test]
fn f35_download_paths_avoid_collisions_inside_the_directory() {
    let dir = std::path::Path::new("/downloads/space");
    let taken = |existing: &'static [&'static str]| {
        move |path: &std::path::Path| existing.iter().any(|name| dir.join(name) == path)
    };
    assert_eq!(
        unique_download_path(dir, "a.txt", taken(&[])).unwrap(),
        dir.join("a.txt")
    );
    assert_eq!(
        unique_download_path(dir, "a.txt", taken(&["a.txt", "a (1).txt"])).unwrap(),
        dir.join("a (2).txt")
    );
    assert_eq!(
        unique_download_path(dir, "noext", taken(&["noext"])).unwrap(),
        dir.join("noext (1)")
    );
    assert!(unique_download_path(dir, "a.txt", |_| true).is_none());
}

#[test]
fn f35_download_policy_and_quota_decisions() {
    let mut policies = PagePolicies::default();
    assert_eq!(policies.downloads, DownloadPolicy::Deny);
    assert_eq!(check_download(&policies, Some(1), 0), Err("POLICY_DENY"));
    assert_eq!(check_download(&policies, None, 0), Err("POLICY_DENY"));
    policies.downloads = DownloadPolicy::Allow;
    policies.download_max_bytes = 1_000;
    policies.download_quota_bytes = 1_500;
    assert_eq!(check_download(&policies, None, 0), Ok(()));
    assert_eq!(check_download(&policies, Some(1_000), 0), Ok(()));
    assert_eq!(
        check_download(&policies, Some(1_001), 0),
        Err("FILE_TOO_LARGE")
    );
    assert_eq!(check_download(&policies, Some(500), 1_000), Ok(()));
    assert_eq!(
        check_download(&policies, Some(501), 1_000),
        Err("QUOTA_EXCEEDED")
    );
    assert_eq!(
        check_download(&policies, Some(1), u64::MAX),
        Err("QUOTA_EXCEEDED")
    );

    let mut ledger = DownloadLedger::default();
    let mut first = DownloadRecord::new("https://x.test/a?token=secret");
    assert!(first.url.contains("redacted") && !first.url.contains("secret"));
    first.id = Some(1);
    first.path = Some("/d/a".into());
    first.received_bytes = 300;
    ledger.push(first);
    let mut second = DownloadRecord::new("https://x.test/b");
    second.id = Some(2);
    second.received_bytes = 200;
    ledger.push(second);
    assert_eq!(ledger.used_bytes(), 500);
    assert_eq!(ledger.used_by_others(2), 300);
    assert!(ledger.reserved(std::path::Path::new("/d/a")));
    ledger.complete(1, 400, "ab".into());
    assert!(!ledger.reserved(std::path::Path::new("/d/a")));
    assert_eq!(ledger.used_bytes(), 600);
    ledger
        .get_mut(2)
        .unwrap()
        .finish(DownloadState::Cancelled, Some("QUOTA_EXCEEDED"));
    assert_eq!(ledger.used_bytes(), 400);
    for _ in 0..MAX_DOWNLOAD_RECORDS {
        ledger.push(DownloadRecord::new("https://x.test/c"));
    }
    assert_eq!(ledger.records().len(), MAX_DOWNLOAD_RECORDS);
    assert_eq!(ledger.dropped(), 2);
    // Evicting the completed record keeps its bytes in the quota.
    assert!(ledger.records().iter().all(|r| r.id.is_none()));
    assert_eq!(ledger.used_bytes(), 400);
}

#[cfg(unix)]
fn f35_temp_dir(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "nautaz-f35-{tag}-{}-{}",
        std::process::id(),
        unix_time_ms()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

// Unix-only: the fixture needs symlinks (std::os::unix::fs::symlink).
#[cfg(unix)]
#[test]
fn f35_upload_paths_stay_under_the_authorized_directory() {
    let base = f35_temp_dir("uploads");
    let root = base.join("uploads");
    std::fs::create_dir_all(root.join("sub")).unwrap();
    std::fs::write(root.join("a.txt"), b"hello").unwrap();
    std::fs::write(root.join("sub/b.txt"), b"world").unwrap();
    std::fs::write(base.join("secret.txt"), b"secret").unwrap();
    std::os::unix::fs::symlink(base.join("secret.txt"), root.join("link.txt")).unwrap();
    std::os::unix::fs::symlink(root.join("a.txt"), root.join("inner-link.txt")).unwrap();
    std::os::unix::fs::symlink(&base, root.join("escape")).unwrap();
    let files = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let canonical_root = root.canonicalize().unwrap();
    let defaults = UploadLimits::default();
    let resolve =
        |root: &std::path::Path, list: &[String]| resolve_upload_files(root, list, defaults);

    let ok = resolve(&root, &files(&["a.txt", "sub/b.txt"])).unwrap();
    assert_eq!(
        ok,
        vec![
            canonical_root.join("a.txt"),
            canonical_root.join("sub/b.txt")
        ]
    );
    let absolute = root.join("a.txt").display().to_string();
    assert_eq!(
        resolve(&root, &[absolute]).unwrap(),
        vec![canonical_root.join("a.txt")]
    );
    // A symlink that stays inside resolves to its target.
    assert_eq!(
        resolve(&root, &files(&["inner-link.txt"])).unwrap(),
        vec![canonical_root.join("a.txt")]
    );

    let secret = base.join("secret.txt").display().to_string();
    for bad in [
        "../secret.txt",
        "sub/../../secret.txt",
        "sub/../a.txt",
        "..\\secret.txt",
        "sub\\b.txt",
        "/etc/passwd",
        secret.as_str(),
        "link.txt",
        "escape/secret.txt",
        "/nonexistent-root/x",
    ] {
        assert_eq!(
            resolve(&root, &files(&[bad])).unwrap_err().code,
            "PATH_NOT_ALLOWED",
            "{bad}"
        );
    }
    assert_eq!(
        resolve(&root, &files(&["missing.txt"])).unwrap_err().code,
        "UPLOAD_NOT_FOUND"
    );
    assert_eq!(
        resolve(&root, &files(&["sub"])).unwrap_err().code,
        "UPLOAD_NOT_FOUND"
    );
    let too_many = vec!["a.txt".to_string(); MAX_UPLOAD_FILES + 1];
    assert_eq!(
        resolve(&root, &too_many).unwrap_err().code,
        "INVALID_ARGUMENT"
    );
    assert_eq!(
        resolve(&base.join("absent"), &files(&["a.txt"]))
            .unwrap_err()
            .code,
        "UPLOADS_UNAVAILABLE"
    );
    // Heavy attachments (> 200 MB) are accepted: CEF streams them from disk.
    let heavy = std::fs::File::create(root.join("heavy.bin")).unwrap();
    heavy.set_len(250 * 1024 * 1024).unwrap();
    assert!(resolve(&root, &files(&["heavy.bin"])).is_ok());
    let big = std::fs::File::create(root.join("big.bin")).unwrap();
    big.set_len(MAX_UPLOAD_FILE_BYTES + 1).unwrap();
    assert_eq!(
        resolve(&root, &files(&["big.bin"])).unwrap_err().code,
        "UPLOAD_TOO_LARGE"
    );
    // Configured limits apply: per file and per set, with the limit in the error.
    const MIB: u64 = 1024 * 1024;
    let small = UploadLimits::new(MIB, 300 * MIB).unwrap();
    let error = resolve_upload_files(&root, &files(&["heavy.bin"]), small).unwrap_err();
    assert_eq!(error.code, "UPLOAD_TOO_LARGE");
    assert_eq!(error.details.as_ref().unwrap()["limit"], "maxFileBytes");
    assert!(error.message.contains("1 MiB"), "{}", error.message);
    assert!(resolve_upload_files(&root, &files(&["a.txt"]), small).is_ok());
    let per_set = UploadLimits::new(250 * MIB, 300 * MIB).unwrap();
    assert!(resolve_upload_files(&root, &files(&["heavy.bin"]), per_set).is_ok());
    let error =
        resolve_upload_files(&root, &files(&["heavy.bin", "heavy.bin"]), per_set).unwrap_err();
    assert_eq!(error.code, "UPLOAD_TOO_LARGE");
    assert_eq!(error.details.unwrap()["limit"], "maxTotalBytes");
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn f35_file_chooser_decisions_and_command_validation() {
    assert_eq!(
        decide_file_chooser(ChooserMode::Open, None),
        Err("NOT_ARMED")
    );
    assert_eq!(decide_file_chooser(ChooserMode::Open, Some(1)), Ok(()));
    assert_eq!(
        decide_file_chooser(ChooserMode::Open, Some(2)),
        Err("MULTIPLE_NOT_ALLOWED")
    );
    assert_eq!(
        decide_file_chooser(ChooserMode::OpenMultiple, Some(3)),
        Ok(())
    );
    assert_eq!(
        decide_file_chooser(ChooserMode::Save, Some(1)),
        Err("UNSUPPORTED_MODE")
    );
    assert_eq!(
        decide_file_chooser(ChooserMode::OpenFolder, Some(1)),
        Err("UNSUPPORTED_MODE")
    );

    let parse = |json: &str| -> Request { serde_json::from_str(json).unwrap() };
    for json in [
        r#"{"id":"1","method":"upload","params":{"space":"s","files":["a.txt"]}}"#,
        r#"{"id":"1","method":"upload","params":{"space":"s","files":[]}}"#,
        r#"{"id":"1","method":"policy","params":{"space":"s","downloads":"allow"}}"#,
        r#"{"id":"1","method":"policy","params":{"space":"s","downloadMaxBytes":1,"downloadQuotaBytes":2147483648}}"#,
    ] {
        let request = parse(json);
        request
            .command
            .validate()
            .unwrap_or_else(|e| panic!("{json}: {e:?}"));
        assert!(request.command.requires_lease(), "{json}");
    }
    for json in [
        r#"{"id":"1","method":"upload","params":{"space":"s","files":[""]}}"#,
        r#"{"id":"1","method":"upload","params":{"space":"s","files":["a","b","c","d","e","f","g","h","i"]}}"#,
        r#"{"id":"1","method":"policy","params":{"space":"s","downloads":"ask"}}"#,
        r#"{"id":"1","method":"policy","params":{"space":"s","downloadMaxBytes":0}}"#,
        r#"{"id":"1","method":"policy","params":{"space":"s","downloadQuotaBytes":2147483649}}"#,
    ] {
        assert_eq!(
            parse(json).command.validate().unwrap_err().code,
            "INVALID_ARGUMENT",
            "{json}"
        );
    }
    assert!(
        serde_json::from_str::<Request>(r#"{"id":"1","method":"upload","params":{"space":"s"}}"#)
            .is_err()
    );
}

// ---- F24 cross-origin/OOPIF frames: refs, origins, host matching and merge

#[test]
fn f24_frame_refs_encode_and_parse() {
    assert_eq!(frame_reference(3, "r12"), "f3:r12");
    assert_eq!(parse_reference("r12").unwrap(), (None, "r12"));
    assert_eq!(parse_reference("f3:r12").unwrap(), (Some(3), "r12"));
    for valid in ["r1", "f1:r1", "f999999:r42"] {
        validate_reference(valid).unwrap();
    }
    for invalid in [
        "f0:r1",
        "f:r1",
        "f1",
        "f1:",
        "f1:r0",
        "f01:r1",
        "f1r1",
        "f1:f2:r1",
        "F1:r1",
        "f1:x",
        "f1234567:r1",
    ] {
        assert_eq!(
            validate_reference(invalid).unwrap_err().code,
            "INVALID_ARGUMENT",
            "{invalid:?}"
        );
    }
    // Host-side revision validation accepts frame refs too.
    let mut state = SpaceState::new(Viewport::default());
    state.observe_navigation_start("http://example.test/one");
    state.record_snapshot(2);
    state.validate_ref_revision("f1:r3", Some(2)).unwrap();
    assert_eq!(
        state
            .validate_ref_revision("f1:r3", Some(1))
            .unwrap_err()
            .code,
        "STALE_REFERENCE"
    );
}

#[test]
fn f24_frame_origin_and_cross_origin_rule() {
    assert_eq!(
        frame_origin("http://127.0.0.1:8080/a?b", None),
        "http://127.0.0.1:8080"
    );
    assert_eq!(
        frame_origin("https://example.com/", None),
        "https://example.com"
    );
    // about:blank/srcdoc inherit the parent origin; data: is opaque.
    assert_eq!(
        frame_origin("about:blank", Some("http://a.test")),
        "http://a.test"
    );
    assert_eq!(
        frame_origin("about:srcdoc", Some("http://a.test")),
        "http://a.test"
    );
    assert_eq!(
        frame_origin("data:text/html,x", Some("http://a.test")),
        "null"
    );
    assert_eq!(frame_origin("", None), "null");
    assert!(!is_cross_origin("http://a.test", "http://a.test"));
    assert!(is_cross_origin("http://a.test:81", "http://a.test"));
    assert!(is_cross_origin(
        "http://localhost:81",
        "http://127.0.0.1:81"
    ));
    // Opaque origins are never same-origin, even with each other.
    assert!(is_cross_origin("null", "null"));
}

#[test]
fn f24_match_frame_hosts_by_name_then_url_then_order() {
    let host = |name: &str, src: &str| FrameHost {
        name: name.into(),
        src: src.into(),
    };
    let hosts = vec![
        host("", "http://b.test/one"),
        host("pay", "http://c.test/pay"),
        host("", "http://d.test/three"),
    ];
    let children = vec![
        ("pay".to_string(), "http://c.test/navigated".to_string()),
        (String::new(), "http://d.test/three".to_string()),
        (String::new(), "http://b.test/redirected".to_string()),
        (String::new(), "http://e.test/extra".to_string()),
    ];
    assert_eq!(
        match_frame_hosts(&children, &hosts),
        vec![Some(1), Some(2), Some(0), None]
    );
}

#[test]
fn f24_frame_nodes_are_qualified_and_offset() {
    let mut node = json!({
        "tag":"button","role":"button","name":"Pay","ref":"r4","path":"button#pay",
        "rect":{"x":10,"y":20,"width":30,"height":40}
    });
    qualify_probe_node(&mut node, 2, (100, 200));
    assert_eq!(node["ref"], "f2:r4");
    assert_eq!(node["frameId"], "f2");
    assert_eq!(
        node["rect"],
        json!({"x":110,"y":220,"width":30,"height":40})
    );
    let mut null = Value::Null;
    qualify_probe_node(&mut null, 2, (1, 1));
    assert!(null.is_null());

    let inner: SnapshotNode = serde_json::from_value(json!({
        "ref":"r7","path":"frame(iframe#nested)>input#q","tag":"input","role":"textbox",
        "name":"Query","rect":{"x":1,"y":2,"width":3,"height":4},"editable":true,
        "visible":true,"depth":2,"childCount":0,"frame":"iframe#nested"
    }))
    .unwrap();
    let merged = qualify_frame_nodes(vec![inner], 5, "iframe#cross", (50, 60));
    assert_eq!(merged[0].reference, "f5:r7");
    assert_eq!(
        merged[0].frame.as_deref(),
        Some("iframe#cross>iframe#nested")
    );
    assert_eq!(merged[0].frame_id.as_deref(), Some("f5"));
    assert!(merged[0].cross_origin);
    assert_eq!(
        merged[0].path,
        "frame(iframe#cross)>frame(iframe#nested)>input#q"
    );
    assert_eq!((merged[0].rect.x, merged[0].rect.y), (51, 62));
    let json = serde_json::to_value(&merged[0]).unwrap();
    assert_eq!(json["frameId"], "f5");
    assert_eq!(json["crossOrigin"], true);

    // Snapshot validation accepts the opt-in flag; unknown fields still fail.
    let ok: Request = serde_json::from_str(
        r#"{"id":"1","method":"snapshot","params":{"space":"s","crossOriginFrames":true}}"#,
    )
    .unwrap();
    ok.command.validate().unwrap();
    let frames: Request =
        serde_json::from_str(r#"{"id":"1","method":"frames","params":{"space":"s"}}"#).unwrap();
    frames.command.validate().unwrap();
    assert!(!frames.command.requires_lease());
}

fn f38_params(json: &str) -> (String, Value) {
    let request: Request = serde_json::from_str(json).unwrap();
    request.command.validate().unwrap();
    let wire = serde_json::to_value(&request.command).unwrap();
    (
        wire["method"].as_str().unwrap().to_string(),
        wire["params"].clone(),
    )
}

fn f38_recorder(max_entries: Option<u32>, frames: bool) -> EvidenceRecorder {
    EvidenceRecorder::new(
        "e1".into(),
        "s".into(),
        EvidenceConfig::new(frames, max_entries, Some(2), Some(1_000)),
        1_000,
        10,
    )
}

#[test]
fn f38_evidence_command_validates_and_gates() {
    let parse = |json: &str| -> Request { serde_json::from_str(json).unwrap() };
    for json in [
        r#"{"id":"1","method":"evidence","params":{"space":"s","action":"start"}}"#,
        r#"{"id":"1","method":"evidence","params":{"space":"s","action":"start","captureFrames":true,"maxEntries":10,"maxFrames":0,"maxFrameBytes":1}}"#,
        r#"{"id":"1","method":"evidence","params":{"space":"s","action":"stop"}}"#,
        r#"{"id":"1","method":"evidence","params":{"space":"s","action":"export","lease":"t"}}"#,
    ] {
        let request = parse(json);
        request
            .command
            .validate()
            .unwrap_or_else(|e| panic!("{json}: {e:?}"));
        assert!(request.command.requires_lease(), "{json}");
    }
    let status =
        parse(r#"{"id":"1","method":"evidence","params":{"space":"s","action":"status"}}"#);
    status.command.validate().unwrap();
    assert!(!status.command.requires_lease());
    for json in [
        r#"{"id":"1","method":"evidence","params":{"space":"s","action":"replay"}}"#,
        r#"{"id":"1","method":"evidence","params":{"space":"s","action":"stop","captureFrames":true}}"#,
        r#"{"id":"1","method":"evidence","params":{"space":"s","action":"start","maxEntries":0}}"#,
        r#"{"id":"1","method":"evidence","params":{"space":"s","action":"start","maxEntries":2001}}"#,
        r#"{"id":"1","method":"evidence","params":{"space":"s","action":"start","maxFrames":201}}"#,
        r#"{"id":"1","method":"evidence","params":{"space":"s","action":"start","maxFrameBytes":0}}"#,
    ] {
        assert_eq!(
            parse(json).command.validate().unwrap_err().code,
            "INVALID_ARGUMENT",
            "{json}"
        );
    }
    assert!(
        serde_json::from_str::<Request>(
            r#"{"id":"1","method":"evidence","params":{"space":"s","action":"start","fps":3}}"#
        )
        .is_err()
    );
}

#[test]
fn f38_timeline_args_never_keep_secrets() {
    let secret = "hunter2-SECRET";
    let cases = [
        format!(
            r#"{{"id":"1","method":"fill","params":{{"space":"s","text":"{secret}","lease":"tok-LEASE"}}}}"#
        ),
        format!(
            r#"{{"id":"1","method":"type","params":{{"space":"s","text":"{secret}","ref":"r1"}}}}"#
        ),
        format!(
            r#"{{"id":"1","method":"dialog","params":{{"space":"s","action":"accept","promptText":"{secret}"}}}}"#
        ),
        format!(
            r#"{{"id":"1","method":"navigate","params":{{"space":"s","url":"https://h/p?token={secret}&q=ok"}}}}"#
        ),
        format!(
            r#"{{"id":"1","method":"act","params":{{"space":"s","action":{{"kind":"fill","text":"{secret}"}}}}}}"#
        ),
        format!(
            r#"{{"id":"1","method":"plan","params":{{"space":"s","variables":{{"pw":"{secret}"}},"steps":[{{"op":"fill","text":"{secret}"}},{{"op":"type","text":"${{pw}}"}},{{"op":"navigate","url":"https://h/?password={secret}"}}]}}}}"#
        ),
    ];
    let mut recorder = f38_recorder(None, false);
    for json in &cases {
        let (op, params) = f38_params(json);
        let args = redact_evidence_args(&op, &params);
        let text = args.to_string();
        assert!(!text.contains(secret), "{op}: {text}");
        assert!(!text.contains("tok-LEASE"), "{op}: {text}");
        assert!(args.get("space").is_none());
        recorder.record_command(&op, &params, Ok(()), 1, None, 20, 2_000);
    }
    let (_, snapshot) =
        f38_params(r#"{"id":"1","method":"snapshot","params":{"space":"s","text":"Sign in"}}"#);
    assert_eq!(
        redact_evidence_args("snapshot", &snapshot)["text"],
        "Sign in"
    );
    let doc = recorder.timeline_document();
    let text = doc.to_string();
    assert!(
        !text.contains(secret) && !text.contains("tok-LEASE"),
        "{text}"
    );
    let big = json!({"space":"s","files":["x".repeat(MAX_EVIDENCE_ARGS_BYTES)]});
    assert_eq!(redact_evidence_args("upload", &big)["truncated"], true);
}

#[test]
fn f38_entries_and_frames_are_bounded_and_counted() {
    let mut recorder = f38_recorder(Some(3), true);
    let (op, params) =
        f38_params(r#"{"id":"1","method":"click","params":{"space":"s","x":1,"y":2}}"#);
    let mut seqs = Vec::new();
    for i in 0..5 {
        seqs.push(recorder.record_command(&op, &params, Ok(()), 1, Some(1), 20 + i, 2_000));
    }
    assert_eq!(seqs.iter().filter(|s| s.is_some()).count(), 3);
    assert_eq!(recorder.entries().len(), 3);
    let counts = recorder.counts();
    assert_eq!(counts["droppedEntries"], 2);
    assert!(recorder.truncated());
    let seq: Vec<u64> = recorder.entries().iter().map(|e| e.seq).collect();
    assert_eq!(seq, [1, 2, 3]);
    assert!(
        recorder
            .entries()
            .windows(2)
            .all(|w| w[0].t_ms <= w[1].t_ms)
    );
    assert_eq!(recorder.entries()[0].effects, Some(true));
    // frames: maxFrames 2, quota 1000 bytes
    assert!(recorder.frame_slot().is_ok());
    assert!(recorder.attach_frame(1, "frames/1.png", 600));
    assert!(
        !recorder.attach_frame(2, "frames/2.png", 600),
        "quota exceeded"
    );
    assert!(recorder.attach_frame(2, "frames/2.png", 300));
    assert_eq!(recorder.frame_slot(), Err("maxFrames"));
    recorder.drop_frame("maxFrames");
    let counts = recorder.counts();
    assert_eq!(counts["frames"], 2);
    assert_eq!(counts["frameBytes"], 900);
    assert_eq!(counts["droppedFrames"], 2);
    assert_eq!(counts["frameDropReasons"]["maxFrameBytes"], 1);
    assert_eq!(recorder.frame_paths(), ["frames/1.png", "frames/2.png"]);
    assert_eq!(f38_recorder(None, false).frame_slot(), Err("disabled"));
    recorder.stop(3_000);
    assert!(
        recorder
            .record_command(&op, &params, Ok(()), 1, None, 99, 3_000)
            .is_none()
    );
    assert!(!recorder.summary()["active"].as_bool().unwrap());
}

#[test]
fn f38_harvest_appends_only_new_events_and_counts_misses() {
    let mut recorder = f38_recorder(None, false);
    let event = |n: u64| json!({"timestampMs": 5_000 + n, "event": "opened", "kind": "alert"});
    let status = json!({
        "dialogEvents": [event(0)], "dialogEventsDropped": 0,
        "navigationEvents": [{"navigationId": 1, "type": "finish", "url": "http://h/"}],
        "downloads": [], "downloadsDropped": 0
    });
    recorder.baseline(&status, &[], 0);
    recorder.harvest(&status, &[], 0, 30, 2_000);
    assert!(
        recorder.entries().is_empty(),
        "pre-session events are not recorded"
    );
    let console = vec![
        ConsoleMessage {
            level: "log".into(),
            source: None,
            line: None,
            message: "hi".into(),
            timestamp_ms: 7,
            truncated: false,
            ..ConsoleMessage::default()
        },
        ConsoleMessage {
            level: "error".into(),
            source: None,
            line: None,
            message: "boom".into(),
            timestamp_ms: 8,
            truncated: false,
            ..ConsoleMessage::default()
        },
    ];
    let status = json!({
        // 1 old + 4 new, but the 32-cap buffer kept only the last 3: one miss.
        "dialogEvents": [event(2), event(3), event(4)], "dialogEventsDropped": 2,
        "navigationEvents": [
            {"navigationId": 1, "type": "finish", "url": "http://h/"},
            {"navigationId": 2, "type": "start", "url": "http://h/next?token=abc"},
            {"navigationId": 2, "type": "commit", "url": "http://h/next?token=abc"}
        ],
        "downloads": [
            {"state": "completed", "finishedAt": 9},
            {"state": "inProgress"}
        ],
        "downloadsDropped": 0
    });
    recorder.harvest(&status, &console, 0, 40, 2_100);
    let kinds: Vec<&str> = recorder.entries().iter().map(|e| e.kind.as_str()).collect();
    assert_eq!(
        kinds,
        [
            "dialog",
            "dialog",
            "dialog",
            "download",
            "navigation",
            "navigation",
            "console"
        ]
    );
    assert_eq!(recorder.counts()["missedEvents"], 1);
    let nav = &recorder.entries()[4];
    assert_eq!(nav.navigation_id, Some(2));
    assert!(
        !nav.data.as_ref().unwrap()["url"]
            .as_str()
            .unwrap()
            .contains("abc")
    );
    assert_eq!(
        recorder.entries()[6].data.as_ref().unwrap()["message"],
        "boom"
    );
    // Same status again: nothing new; the finished download is emitted next time.
    let mut status = status;
    recorder.harvest(&status, &console, 0, 50, 2_200);
    assert_eq!(recorder.entries().len(), 7);
    status["downloads"][1] = json!({"state": "failed", "finishedAt": 10});
    recorder.harvest(&status, &console, 0, 60, 2_300);
    assert_eq!(recorder.entries().len(), 8);
    assert_eq!(recorder.entries()[7].kind, "download");
    assert!(
        recorder
            .entries()
            .windows(2)
            .all(|w| w[0].seq < w[1].seq && w[0].t_ms <= w[1].t_ms)
    );
}

#[test]
fn f38_reexecution_plan_flags_effects_and_uses_secret_placeholders() {
    let mut recorder = f38_recorder(None, false);
    let calls = [
        (
            r#"{"id":"1","method":"evidence","params":{"space":"s","action":"status"}}"#,
            true,
        ),
        (
            r#"{"id":"1","method":"navigate","params":{"space":"s","url":"http://127.0.0.1:8080/login"}}"#,
            true,
        ),
        (
            r#"{"id":"1","method":"click","params":{"space":"s","x":120,"y":40}}"#,
            true,
        ),
        (
            r#"{"id":"1","method":"fill","params":{"space":"s","text":"pa55word!"}}"#,
            true,
        ),
        (
            r#"{"id":"1","method":"status","params":{"space":"s"}}"#,
            true,
        ),
        (
            r#"{"id":"1","method":"click","params":{"space":"s","ref":"r7","revision":3}}"#,
            true,
        ),
        (
            r#"{"id":"1","method":"click","params":{"space":"s","x":5,"y":5}}"#,
            false,
        ),
        (
            r#"{"id":"1","method":"dialog","params":{"space":"s","action":"accept"}}"#,
            true,
        ),
        (
            r#"{"id":"1","method":"navigate","params":{"space":"s","url":"http://h/?token=abc"}}"#,
            true,
        ),
        (
            r#"{"id":"1","method":"act","params":{"space":"s","action":{"kind":"press","key":"Enter"},"wait":{"kind":"text","text":"Welcome"},"timeoutMs":3000}}"#,
            true,
        ),
        (
            r#"{"id":"1","method":"pdf","params":{"space":"s","paper":"A5","lease":"tok"}}"#,
            true,
        ),
        (
            r#"{"id":"1","method":"plan","params":{"space":"s","steps":[{"op":"type","text":"x"},{"op":"scrollBy","dy":100}]}}"#,
            true,
        ),
    ];
    for (json, ok) in calls {
        let (op, params) = f38_params(json);
        let result = if ok { Ok(()) } else { Err("NO_TARGET") };
        recorder.record_command(&op, &params, result, 10, None, 20, 2_000);
    }
    let doc = recorder.timeline_document();
    assert_eq!(doc["schemaVersion"], EVIDENCE_SCHEMA_VERSION);
    assert_eq!(doc["replayKind"], "visual");
    let re = &doc["reexecution"];
    assert_eq!(re["replayKind"], "reexecution");
    assert_eq!(re["automatic"], false);
    let ops: Vec<&str> = re["plan"]["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["op"].as_str().unwrap())
        .collect();
    assert_eq!(
        ops,
        [
            "navigate", "click", "fill", "click", "navigate", "press", "wait", "type", "scrollBy"
        ]
    );
    let steps = &re["plan"]["steps"];
    assert_eq!(steps[2]["text"], "${secret_1}");
    assert_eq!(steps[4]["url"], "${secret_2}");
    assert_eq!(steps[7]["text"], "${secret_3}");
    assert!(
        steps[3].get("revision").is_none(),
        "source revisions are never replayed"
    );
    let secrets = re["secrets"].as_array().unwrap();
    assert_eq!(secrets.len(), 3);
    assert_eq!(secrets[0]["valueFromSecret"], "secret_1");
    assert_eq!(secrets[0]["stepIndex"], 2);
    let annotations = re["annotations"].as_array().unwrap();
    assert!(
        annotations
            .iter()
            .all(|a| a["effects"] == (a["op"] != "wait"))
    );
    assert_eq!(annotations[3]["portable"], false);
    assert_eq!(annotations[0]["portable"], true);
    let skipped: Vec<(&str, &str)> = re["skipped"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| (s["op"].as_str().unwrap(), s["reason"].as_str().unwrap()))
        .collect();
    assert_eq!(
        skipped,
        [
            ("evidence", "not a plan op"),
            ("click", "failed in source"),
            ("dialog", "not a plan op")
        ]
    );
    assert!(!doc.to_string().contains("pa55word"));
    // The plan is directly runnable once every secret is supplied as a variable.
    let mut plan = re["plan"].clone();
    plan["space"] = json!("fresh");
    plan["variables"] = json!({"secret_1": "a", "secret_2": "http://h/", "secret_3": "b"});
    let request: Request =
        serde_json::from_value(json!({"id":"1","method":"plan","params":plan})).unwrap();
    request.command.validate().unwrap();
    // Viewer escapes recorded content and has no script or network.
    let mut hostile = f38_recorder(None, false);
    let (op, params) =
        f38_params(r#"{"id":"1","method":"press","params":{"space":"s","key":"Enter"}}"#);
    hostile.record_command(&op, &params, Ok(()), 1, None, 20, 2_000);
    let mut doc = hostile.timeline_document();
    doc["entries"][0]["args"] = json!({"key": "<script>alert(1)</script>"});
    let html = evidence_viewer_html(&doc);
    assert!(!html.contains("<script"), "{html}");
    assert!(html.contains("replayKind: visual") && html.contains("default-src 'none'"));
}

// --- Gate S2 fixes (B1, B3, B4–B7) ---

const GATE_SECRET: &str = "Gx7-NAUTAZ-FAKE-SECRET-91";

#[test]
fn b4_secret_values_scrub_raw_url_encoded_and_json_forms() {
    let mut secrets = SecretValues::default();
    assert!(secrets.is_empty());
    secrets.remember("p@ss word+/1");
    secrets.remember("abc"); // too short to track
    secrets.remember(GATE_SECRET);
    assert_eq!(secrets.len(), 2);
    for leak in [
        format!("typed value {GATE_SECRET}"),
        format!("{{\"password\":\"{GATE_SECRET}\"}}"),
        "q=p%40ss+word%2B%2F1&x=1".to_string(),
        "q=p%40ss%20word%2B%2F1".to_string(),
        "raw p@ss word+/1 end".to_string(),
    ] {
        let scrubbed = secrets.scrub(&leak);
        assert!(!scrubbed.contains(GATE_SECRET), "{scrubbed}");
        assert!(!scrubbed.contains("ss word"), "{scrubbed}");
        assert!(!scrubbed.contains("ss+word"), "{scrubbed}");
        assert!(!scrubbed.contains("ss%20word"), "{scrubbed}");
        assert!(scrubbed.contains("[redacted]"), "{scrubbed}");
    }
    assert_eq!(secrets.scrub("abc and abcd"), "abc and abcd");
    let quoted = {
        let mut s = SecretValues::default();
        s.remember("a\"b\\cd");
        s.scrub(&serde_json::to_string(&json!({"v": "a\"b\\cd"})).unwrap())
    };
    assert!(!quoted.contains("b\\\\cd"), "{quoted}");

    let mut value = json!({"url": format!("http://h/s?pin={GATE_SECRET}"), "list": [GATE_SECRET, 3, {"deep": GATE_SECRET}], "keep": "ana"});
    secrets.scrub_value(&mut value);
    let text = value.to_string();
    assert!(!text.contains(GATE_SECRET), "{text}");
    assert_eq!(value["keep"], "ana");

    assert!(!format!("{secrets:?}").contains(GATE_SECRET));
    for index in 0..(MAX_SECRET_VALUES + 5) {
        secrets.remember(&format!("bulk-secret-{index:04}"));
    }
    assert_eq!(secrets.len(), MAX_SECRET_VALUES);
    assert!(
        secrets
            .scrub("bulk-secret-0000")
            .contains("bulk-secret-0000")
    );
    assert!(
        !secrets
            .scrub("bulk-secret-0010")
            .contains("bulk-secret-0010")
    );
    secrets.clear();
    assert!(secrets.is_empty());
}

#[test]
fn b4_sensitive_query_names_cover_pin_otp_pass_and_fragments() {
    let url = redact_url(&format!(
        "https://h.test/session?user=ana&pin={GATE_SECRET}&otp=1&passcode=2&pwd=3&auth_code=4&q=rust&shipping=yes&spinner=on#access_token=xyz&tab=1"
    ));
    for leaked in [
        GATE_SECRET,
        "otp=1",
        "passcode=2",
        "pwd=3",
        "auth_code=4",
        "xyz",
    ] {
        assert!(!url.contains(leaked), "{leaked} in {url}");
    }
    for kept in ["user=ana", "q=rust", "shipping=yes", "spinner=on", "tab=1"] {
        assert!(url.contains(kept), "{kept} missing in {url}");
    }
    // Display redaction keeps URLs without query/fragment/userinfo byte-identical.
    assert_eq!(redact_display_url("https://h.test"), "https://h.test");
    assert_eq!(redact_display_url(""), "");
    assert!(redact_display_url("http://h/?password=x").contains("password=%5Bredacted%5D"));
}

#[test]
fn b5_status_and_navigation_events_redact_urls_and_tracked_values() {
    let mut s = SpaceState::new(Viewport::default());
    s.secrets.remember(GATE_SECRET);
    let url = format!("http://127.0.0.1:9/session?user=ana&password={GATE_SECRET}&apitoken=tk-1");
    s.begin_navigation(url.clone());
    s.observe_redirect(&format!("http://127.0.0.1:9/r?next={GATE_SECRET}"));
    s.observe_navigation_start(&url);
    s.observe_load_end(&url);
    let status = s.to_json(1);
    let text = status.to_string();
    assert!(!text.contains(GATE_SECRET), "{text}");
    assert!(!text.contains("tk-1"), "{text}");
    assert!(
        status["url"].as_str().unwrap().contains("user=ana"),
        "{status}"
    );
    assert!(
        status["requestedUrl"]
            .as_str()
            .unwrap()
            .contains("password=%5Bredacted%5D")
    );
    assert!(
        status["navigationEvents"]
            .as_array()
            .unwrap()
            .iter()
            .all(
                |event| event["url"].as_str().unwrap().contains("[redacted]")
                    || event["url"].as_str().unwrap().contains("%5Bredacted%5D")
            )
    );
    // Internal state keeps the real URL for `wait url` matching.
    assert_eq!(s.url, url);
}

#[test]
fn b6_plan_result_redacts_sensitive_input_variables() {
    let inputs: BTreeMap<String, String> = [
        ("base", "http://127.0.0.1:1"),
        ("password", GATE_SECRET),
        ("apiToken", "tk"),
        ("secret_1", "s1"),
        ("who", "nav"),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect();
    let mut all = inputs.clone();
    all.insert("snap".into(), "{\"nodes\":[]}".into());
    let shown = plan_result_variables(&inputs, &all);
    assert_eq!(shown["base"], "http://127.0.0.1:1");
    assert_eq!(shown["who"], "nav");
    assert_eq!(shown["snap"], "{\"nodes\":[]}");
    for name in ["password", "apiToken", "secret_1"] {
        assert_eq!(shown[name], "[redacted]", "{name}");
    }
    let names = plan_secret_inputs(&inputs);
    assert_eq!(names.len(), 3);
    assert!(names.contains(&GATE_SECRET));
}

#[test]
fn b1_hit_test_rejects_obscured_ref_targets() {
    let target = json!({"tag":"button","role":"button","name":"Under","ref":"r2","path":"button#under","rect":{"x":0,"y":0,"width":10,"height":10},"editable":false});
    let veil = json!({"tag":"div","role":"","name":"veil","ref":"r9","path":"div#veil","rect":{"x":0,"y":0,"width":800,"height":600},"editable":false});
    assert!(check_ref_hit("r2", &json!({"target": target, "hitOk": true})).is_ok());
    // Older probes without the hit fields keep working.
    assert!(check_ref_hit("r2", &json!({"target": target})).is_ok());
    let error = check_ref_hit(
        "r2",
        &json!({"target": target, "hitOk": false, "hit": veil}),
    )
    .unwrap_err();
    assert_eq!(error.code, "TARGET_OBSCURED");
    let details = error.details.unwrap();
    assert_eq!(details["obscuredBy"]["ref"], "r9");
    assert_eq!(details["obscuredBy"]["name"], "veil");
    assert_eq!(details["target"]["ref"], "r2");
    assert!(error.message.contains("div#veil"), "{}", error.message);
    let nothing = check_ref_hit(
        "r2",
        &json!({"target": target, "hitOk": false, "hit": null}),
    )
    .unwrap_err();
    assert_eq!(nothing.code, "TARGET_OBSCURED");
}

#[test]
fn b3_frame_settle_is_bounded_on_continuous_repaint() {
    let mut settle = FrameSettle::new(10);
    assert_eq!(settle.observe(10, 0), None);
    assert_eq!(settle.observe(11, 5), None);
    // Stable for the window: settled.
    assert_eq!(
        settle.observe(11, 5 + FRAME_STABLE_MS),
        Some(FrameSettled {
            generation: 11,
            stable: true
        })
    );
    // Continuous repaint: never stable, accepted at the max-settle bound.
    let mut busy = FrameSettle::new(0);
    let mut now = 0;
    let mut generation = 0;
    let outcome = loop {
        generation += 1;
        now += 100;
        if let Some(outcome) = busy.observe(generation, now) {
            break outcome;
        }
        assert!(now < 10_000, "never settled");
    };
    assert!(!outcome.stable);
    assert!(
        (100 + FRAME_MAX_SETTLE_MS..=100 + FRAME_MAX_SETTLE_MS + 100).contains(&now),
        "{now}"
    );
    let error = CommandError::act_timeout(4000, 4000).with_action_applied();
    assert_eq!(error.details.unwrap()["actionApplied"], true);
}

#[test]
fn b7_renderer_crash_sets_phase_and_navigate_recovers() {
    let mut s = SpaceState::new(Viewport::default());
    s.begin_navigation("http://127.0.0.1:9/a".into());
    s.observe_navigation_start("http://127.0.0.1:9/a");
    s.observe_load_end("http://127.0.0.1:9/a");
    assert_eq!(s.phase, Phase::Loaded);
    s.observe_renderer_terminated("PROCESS_WAS_KILLED (9)");
    assert_eq!(s.phase, Phase::Crashed);
    let status = s.to_json(1);
    assert_eq!(status["phase"], "crashed");
    assert!(
        status["error"]
            .as_str()
            .unwrap()
            .starts_with("RENDERER_CRASHED")
    );
    let last = status["navigationEvents"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .clone();
    assert_eq!(last["type"], "fail");
    assert!(
        last["error"]
            .as_str()
            .unwrap()
            .starts_with("RENDERER_CRASHED")
    );
    assert_eq!(s.renderer_crashed().unwrap().code, "RENDERER_CRASHED");
    // Late loading callbacks from the dead renderer do not hide the crash.
    s.observe_loading_state(false, true, false);
    assert_eq!(s.phase, Phase::Crashed);
    s.begin_navigation("http://127.0.0.1:9/b".into());
    assert!(s.renderer_crashed().is_none());
    s.observe_navigation_start("http://127.0.0.1:9/b");
    s.observe_load_end("http://127.0.0.1:9/b");
    assert_eq!(s.phase, Phase::Loaded);
    assert!(s.to_json(2)["error"].is_null());
}

#[test]
fn b05_network_quiet_condition_serde_and_bounds() {
    let quiet: WaitCondition =
        serde_json::from_str(r#"{"kind":"networkQuiet","idleMs":300,"maxInflight":1}"#).unwrap();
    quiet.validate().unwrap();
    assert_eq!(quiet.kind_name(), "networkQuiet");
    assert_eq!(quiet.network_quiet_params(), Some((300, 1)));
    let defaults: WaitCondition = serde_json::from_str(r#"{"kind":"networkQuiet"}"#).unwrap();
    defaults.validate().unwrap();
    assert_eq!(
        defaults.network_quiet_params(),
        Some((DEFAULT_NETWORK_IDLE_MS, 0))
    );
    assert!(!defaults.needs_dom());
    for bad in [
        r#"{"kind":"networkQuiet","idleMs":99}"#,
        r#"{"kind":"networkQuiet","idleMs":10001}"#,
        r#"{"kind":"networkQuiet","maxInflight":9}"#,
    ] {
        let condition: WaitCondition = serde_json::from_str(bad).unwrap();
        assert_eq!(
            condition.validate().unwrap_err().code,
            "INVALID_ARGUMENT",
            "{bad}"
        );
    }
    assert!(
        serde_json::from_str::<WaitCondition>(r#"{"kind":"networkQuiet","idle_ms":300}"#).is_err()
    );
    let nested: WaitCondition = serde_json::from_str(
        r#"{"kind":"all","conditions":[{"kind":"load"},{"kind":"networkQuiet","idleMs":200}]}"#,
    )
    .unwrap();
    nested.validate().unwrap();
}

#[test]
fn b05_network_activity_tracks_pending_requests_and_idle_window() {
    let mut net = NetworkActivity::default();
    net.reset(1_000);
    // Navigation itself is activity: not quiet before the idle window elapses.
    assert!(!net.quiet(1_200, 500, 0).quiet);
    assert!(net.quiet(1_500, 500, 0).quiet);

    net.start(1, 2_000);
    net.start(2, 2_010);
    let state = net.quiet(5_000, 500, 0);
    assert!(!state.quiet);
    assert_eq!(state.inflight, 2);
    // maxInflight tolerates long-lived requests (long-poll) explicitly.
    assert!(net.quiet(5_000, 500, 2).quiet);

    // Response headers end the pending phase (CEF may never deliver load_complete).
    net.responded(1, 2_100);
    net.finish(2, 2_200);
    assert_eq!(net.inflight(), 0);
    assert!(!net.quiet(2_600, 500, 0).quiet);
    let state = net.quiet(2_700, 500, 0);
    assert!(state.quiet);
    assert_eq!(state.idle_for_ms, 500);

    // Late callbacks for unknown ids are activity but never underflow.
    net.finish(99, 3_000);
    assert_eq!(net.inflight(), 0);
    assert!(!net.quiet(3_100, 500, 0).quiet);

    // A new navigation forgets requests of the previous document.
    net.start(3, 4_000);
    net.reset(4_100);
    assert_eq!(net.inflight(), 0);
    assert!(net.quiet(4_600, 500, 0).quiet);

    // Bounded: the oldest pending entry is evicted and counted.
    for id in 0..(MAX_TRACKED_INFLIGHT as u64 + 3) {
        net.start(100 + id, 5_000);
    }
    assert_eq!(net.inflight(), MAX_TRACKED_INFLIGHT);
    assert_eq!(net.evicted(), 3);
}

#[test]
fn e1_snapshot_marks_truncated_fields_and_never_for_redacted_values() {
    let long_value = "x".repeat(500);
    let mut long = snapshot_node(
        "textarea#area",
        "textarea",
        "textbox",
        "Area",
        Some(&long_value),
        false,
    );
    long.editable = true;
    long.value_truncated = true;
    long.value_length = Some(1200);
    long.name_truncated = true;
    let mut pw = snapshot_node(
        "input#pw",
        "input",
        "textbox",
        "Password",
        Some("hunt"),
        true,
    );
    pw.value_truncated = true;
    pw.value_length = Some(900);
    let plain = snapshot_node("input#q", "input", "textbox", "Query", Some("rust"), false);
    let query = SnapshotQuery {
        include_values: true,
        ..Default::default()
    };
    let page = build_snapshot_page_with_budget(
        vec![long.clone(), pw.clone(), plain.clone()],
        &query,
        false,
        MAX_SNAPSHOT_BYTES,
    );
    let nodes = page["nodes"].as_array().unwrap();
    assert_eq!(nodes[0]["valueTruncated"], true);
    assert_eq!(nodes[0]["valueLength"], 1200);
    assert_eq!(nodes[0]["nameTruncated"], true);
    // A redacted value never reveals that it was long, nor its length.
    assert_eq!(nodes[1]["value"], "[redacted]");
    assert!(nodes[1].get("valueTruncated").is_none() && nodes[1].get("valueLength").is_none());
    assert!(nodes[2].get("valueTruncated").is_none() && nodes[2].get("nameTruncated").is_none());
    assert_eq!(page["fieldsTruncated"], 1);

    let without = build_snapshot_page_with_budget(
        vec![long, pw, plain],
        &SnapshotQuery::default(),
        false,
        MAX_SNAPSHOT_BYTES,
    );
    let nodes = without["nodes"].as_array().unwrap();
    assert!(nodes[0].get("value").is_none() && nodes[0].get("valueTruncated").is_none());
    assert_eq!(nodes[0]["nameTruncated"], true);
    assert_eq!(without["fieldsTruncated"], 1);
}

#[test]
fn e1_snapshot_value_max_chars_bounds() {
    let request = command(r#"{"id":"1","method":"snapshot","params":{"space":"s"}}"#);
    match &request.command {
        Command::Snapshot {
            value_max_chars, ..
        } => {
            assert_eq!(*value_max_chars, DEFAULT_SNAPSHOT_VALUE_CHARS)
        }
        other => panic!("unexpected command: {other:?}"),
    }
    let request = command(
        r#"{"id":"1","method":"snapshot","params":{"space":"s","valueMaxChars":20000,"includeValues":true}}"#,
    );
    request.command.validate().unwrap();
    for bad in [0, MAX_SNAPSHOT_VALUE_CHARS + 1] {
        let request = command(&format!(
            r#"{{"id":"1","method":"snapshot","params":{{"space":"s","valueMaxChars":{bad}}}}}"#
        ));
        assert_eq!(
            request.command.validate().unwrap_err().code,
            "INVALID_ARGUMENT",
            "{bad}"
        );
    }
}

#[test]
fn e3_point_outside_viewport_is_typed() {
    let s = SpaceState::new(Viewport::default());
    let error = s.point(1280, 0).unwrap_err();
    assert_eq!(error.code, "OUT_OF_VIEWPORT");
    assert!(s.point(10, 10).is_ok());
}

#[test]
fn spec007_r3_ref_floor_is_monotonic_and_survives_navigation() {
    let mut state = SpaceState::new(Viewport::default());
    assert_eq!(state.ref_floor(), 1, "a fresh space starts issuing at r1");
    state.observe_navigation_start("http://example.test/one");
    state.observe_ref_next(12);
    assert_eq!(state.ref_floor(), 12);
    // A later probe in another frame or an older response never lowers the floor.
    state.observe_ref_next(5);
    assert_eq!(state.ref_floor(), 12);
    state.observe_ref_next(0);
    assert_eq!(state.ref_floor(), 12);
    // A new document starts its registry at the floor: old ref numbers never repeat.
    state.observe_load_end("http://example.test/one");
    state.mark_navigation_requested();
    state.observe_navigation_start("http://example.test/two");
    assert_eq!(state.ref_floor(), 12);
    state.observe_ref_next(30);
    assert_eq!(state.ref_floor(), 30);
}

#[test]
fn scroll_by_accepts_dom_delta_aliases_with_the_same_sign() {
    for json in [
        r#"{"id":"1","method":"scrollBy","params":{"space":"s","dy":600}}"#,
        r#"{"id":"1","method":"scrollBy","params":{"space":"s","deltaY":600}}"#,
    ] {
        let request: Request = serde_json::from_str(json).unwrap();
        request.command.validate().unwrap();
        let wire = serde_json::to_value(&request.command).unwrap();
        assert_eq!(wire["params"]["dy"], 600, "{json}");
        assert_eq!(wire["params"]["dx"], 0, "{json}");
    }
    let request: Request = serde_json::from_str(
        r#"{"id":"1","method":"scrollBy","params":{"space":"s","deltaX":-40,"deltaY":20000}}"#,
    )
    .unwrap();
    assert!(
        request.command.validate().is_err(),
        "the 10000 bound applies to aliases too"
    );
    // Typos still fail instead of silently scrolling by 0.
    assert!(
        serde_json::from_str::<Request>(
            r#"{"id":"1","method":"scrollBy","params":{"space":"s","delta_y":600}}"#
        )
        .is_err()
    );
}

#[test]
fn m011_memory_command_is_read_only_and_space_is_optional() {
    let parse = |json: &str| -> Request { serde_json::from_str(json).unwrap() };
    for json in [
        r#"{"id":"1","method":"memory","params":{}}"#,
        r#"{"id":"1","method":"memory","params":{"space":"s"}}"#,
    ] {
        let request = parse(json);
        request.command.validate().unwrap();
        assert!(!request.command.requires_lease(), "{json}");
        assert_eq!(request.command.lease_token(), None);
    }
    let empty = parse(r#"{"id":"1","method":"memory","params":{"space":""}}"#);
    assert_eq!(
        empty.command.validate().unwrap_err().code,
        "INVALID_ARGUMENT"
    );
    assert!(
        serde_json::from_str::<Request>(r#"{"id":"1","method":"memory","params":{"pid":1}}"#)
            .is_err()
    );
}

#[test]
fn m011_memory_without_engine_is_unavailable_not_zero() {
    let request: Request =
        serde_json::from_str(r#"{"id":"1","method":"memory","params":{}}"#).unwrap();
    let error = diagnostic(request.command).unwrap_err();
    assert!(error.message.contains("ENGINE_UNAVAILABLE"), "{error:?}");
}

#[test]
fn spec014_activity_command_is_read_only_and_validated() {
    let parse = |json: &str| -> Request { serde_json::from_str(json).unwrap() };
    for json in [
        r#"{"id":"1","method":"activity","params":{"space":"s"}}"#,
        r#"{"id":"1","method":"activity","params":{"space":"s","limit":500,"since":3,"kinds":["command","navigation"]}}"#,
    ] {
        let request = parse(json);
        request.command.validate().unwrap();
        assert!(!request.command.requires_lease(), "{json}");
        assert_eq!(request.command.lease_token(), None);
    }
    for json in [
        r#"{"id":"1","method":"activity","params":{"space":""}}"#,
        r#"{"id":"1","method":"activity","params":{"space":"s","limit":0}}"#,
        r#"{"id":"1","method":"activity","params":{"space":"s","limit":501}}"#,
        r#"{"id":"1","method":"activity","params":{"space":"s","kinds":["params"]}}"#,
    ] {
        assert_eq!(
            parse(json).command.validate().unwrap_err().code,
            "INVALID_ARGUMENT",
            "{json}"
        );
    }
    // Space is required; parameters outside the contract are rejected.
    assert!(
        serde_json::from_str::<Request>(r#"{"id":"1","method":"activity","params":{}}"#).is_err()
    );
    assert!(
        serde_json::from_str::<Request>(
            r#"{"id":"1","method":"activity","params":{"space":"s","params":true}}"#
        )
        .is_err()
    );
}

#[test]
fn ref_scroll_settle_waits_for_frames_painted_after_the_scroll() {
    // The scroll happened while the frame generation was 10, the point was (500, 600).
    let mut settle = ScrollSettle::new(10, (500, 600), 0);
    // No frame painted after the scroll yet: nothing to probe.
    assert!(!settle.wants_probe(10));
    assert_eq!(settle.waiting(10, 20), None);
    // A second fresh frame with the same point: the browser has the new layout.
    assert!(settle.wants_probe(12));
    assert_eq!(
        settle.probed((500, 600), 12, 140),
        Some(ScrollSettled {
            point: (500, 600),
            stable: true,
            probes: 2
        })
    );
    // A single fresh frame could still be one composited before the scroll: it counts only
    // once no newer frame followed for the quiet window (a static page paints once).
    let mut settle = ScrollSettle::new(10, (500, 600), 0);
    assert!(settle.wants_probe(11));
    assert_eq!(settle.probed((500, 600), 11, 70), None);
    assert!(!settle.wants_probe(11), "same frame: no new probe");
    assert_eq!(settle.waiting(11, 70 + SCROLL_SETTLE_QUIET_MS - 1), None);
    assert_eq!(
        settle.waiting(11, 70 + SCROLL_SETTLE_QUIET_MS),
        Some(ScrollSettled {
            point: (500, 600),
            stable: true,
            probes: 2
        })
    );
}

#[test]
fn ref_scroll_settle_follows_a_layout_shift_until_the_point_holds() {
    let mut settle = ScrollSettle::new(0, (500, 600), 0);
    // Lazy content above moved the target: not settled, wait for newer frames.
    assert!(settle.wants_probe(2));
    assert_eq!(settle.probed((500, 640), 2, 100), None);
    assert!(!settle.wants_probe(2), "same frame: no new probe");
    assert!(settle.wants_probe(3));
    assert_eq!(
        settle.probed((500, 640), 3, 160),
        Some(ScrollSettled {
            point: (500, 640),
            stable: true,
            probes: 3
        })
    );
}

#[test]
fn ref_scroll_settle_is_bounded() {
    // A page that keeps moving the target: the latest point is used at the bound.
    let mut settle = ScrollSettle::new(0, (0, 0), 0);
    let mut generation = 1;
    let mut now = 0;
    let outcome = loop {
        generation += 1;
        now += 50;
        assert!(settle.wants_probe(generation));
        if let Some(outcome) = settle.probed((0, now as i32), generation, now) {
            break outcome;
        }
        assert!(now < 10_000, "never settled");
    };
    assert!(!outcome.stable);
    assert_eq!(outcome.point, (0, now as i32));
    assert!(
        (SCROLL_SETTLE_MAX_MS..SCROLL_SETTLE_MAX_MS + 100).contains(&now),
        "{now}"
    );
    // No frame at all after the scroll: the original point at the bound.
    let idle = ScrollSettle::new(5, (7, 8), 0);
    assert_eq!(idle.waiting(5, SCROLL_SETTLE_MAX_MS - 1), None);
    assert_eq!(
        idle.waiting(5, SCROLL_SETTLE_MAX_MS),
        Some(ScrollSettled {
            point: (7, 8),
            stable: false,
            probes: 1
        })
    );
}
