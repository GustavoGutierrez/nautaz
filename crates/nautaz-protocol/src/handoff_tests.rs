use super::*;
use serde_json::json;

fn agent() -> Provenance {
    Provenance {
        client: "claude-code".into(),
        via: Via::Mcp,
        connection: Some("m-1".into()),
    }
}

fn cli() -> Provenance {
    Provenance {
        client: LABEL_LOCAL.into(),
        via: Via::Cli,
        connection: Some("c-1".into()),
    }
}

fn window() -> Provenance {
    Provenance {
        client: LABEL_USER.into(),
        via: Via::Ui,
        connection: None,
    }
}

fn request(board: &mut HandoffBoard, space: &str, now: u64) -> Result<Value, CommandError> {
    board.request(
        space,
        HandoffRequest {
            reason: "Solve the CAPTCHA".into(),
            by: agent(),
            now_ms: now,
            allow_headless: false,
            window_present: true,
            lease_owner: None,
            navigation_id: Some(3),
        },
    )
}

fn command(value: Value) -> Command {
    serde_json::from_value(value).unwrap()
}

#[test]
fn h01_reason_is_sanitized_and_bounded() {
    assert_eq!(
        sanitize_handoff_reason("  Solve\tthe\nCAPTCHA\u{7}  ").unwrap(),
        "Solve the CAPTCHA"
    );
    // Bidi overrides could make the agent's text look like something else.
    assert_eq!(
        sanitize_handoff_reason("pay\u{202E}evil").unwrap(),
        "payevil"
    );
    let long = "é".repeat(400);
    let kept = sanitize_handoff_reason(&long).unwrap();
    assert_eq!(kept.chars().count(), MAX_HANDOFF_REASON_CHARS);
    for empty in ["", "   ", "\n\t\u{1}"] {
        assert_eq!(
            sanitize_handoff_reason(empty).unwrap_err().code,
            "INVALID_ARGUMENT"
        );
    }
}

#[test]
fn h01_query_parses_with_request_as_default_and_validates() {
    let query: HandoffQuery =
        serde_json::from_value(json!({"space": "s1", "reason": "Pay"})).unwrap();
    assert_eq!(query.action, HandoffAction::Request);
    query.validate().unwrap();
    let missing: HandoffQuery = serde_json::from_value(json!({"space": "s1"})).unwrap();
    assert_eq!(missing.validate().unwrap_err().code, "INVALID_ARGUMENT");
    let stray: HandoffQuery =
        serde_json::from_value(json!({"space": "s1", "action": "return", "reason": "x"})).unwrap();
    assert_eq!(stray.validate().unwrap_err().code, "INVALID_ARGUMENT");
    let headless: HandoffQuery =
        serde_json::from_value(json!({"space": "s1", "action": "cancel", "allowHeadless": true}))
            .unwrap();
    assert_eq!(headless.validate().unwrap_err().code, "INVALID_ARGUMENT");
    assert!(
        serde_json::from_value::<HandoffQuery>(json!({"space": "s1", "action": "steal"})).is_err()
    );
    // Only the agent side needs the lease.
    for (action, leased) in [
        ("request", true),
        ("cancel", true),
        ("status", false),
        ("take", false),
        ("return", false),
    ] {
        let query: HandoffQuery =
            serde_json::from_value(json!({"space": "s1", "action": action})).unwrap();
        assert_eq!(query.requires_lease(), leased, "{action}");
    }
}

#[test]
fn h01_request_records_reason_requester_and_time() {
    let mut board = HandoffBoard::default();
    let view = request(&mut board, "s1", 1_000).unwrap();
    assert_eq!(view["state"], "requested");
    assert_eq!(view["reason"], "Solve the CAPTCHA");
    assert_eq!(
        view["requestedBy"],
        json!({"client": "claude-code", "via": "mcp"})
    );
    assert_eq!(view["requestedAt"], 1_000);
    let status = board.view("s1", 4_000);
    assert_eq!(status["state"], "requested");
    assert_eq!(status["elapsedMs"], 3_000);
    assert_eq!(board.view("s2", 4_000), Value::Null);
    let events = board.drain_events();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].space, "s1");
    assert_eq!(events[0].event["state"], "requested");
    assert_eq!(events[0].event["timestampMs"], 1_000);
    assert!(board.drain_events().is_empty());
}

#[test]
fn h06_transitions_requested_taken_returned_and_requested_cancelled() {
    let mut board = HandoffBoard::default();
    request(&mut board, "s1", 1_000).unwrap();
    // A second request while one is pending is a state error.
    assert_eq!(
        request(&mut board, "s1", 1_100).unwrap_err().code,
        "HANDOFF_STATE"
    );
    let taken = board.take("s1", &window(), 2_000).unwrap();
    assert_eq!(taken["state"], "taken");
    assert_eq!(taken["takenBy"]["via"], "ui");
    // Once taken, the agent can no longer cancel it (H06) nor take it twice.
    assert_eq!(
        board.cancel("s1", &agent(), 2_100).unwrap_err().code,
        "HANDOFF_STATE"
    );
    assert_eq!(
        board.take("s1", &window(), 2_100).unwrap_err().code,
        "HANDOFF_STATE"
    );
    let returned = board.return_control("s1", &window(), 5_000).unwrap();
    assert_eq!(returned["state"], "returned");
    assert_eq!(returned["durationMs"], 4_000);
    assert_eq!(returned["returnedBy"]["via"], "ui");
    // Ended: nothing more to return, take or cancel; a new request may start.
    for error in [
        board.return_control("s1", &window(), 5_100).unwrap_err(),
        board.take("s1", &window(), 5_100).unwrap_err(),
        board.cancel("s1", &agent(), 5_100).unwrap_err(),
    ] {
        assert_eq!(error.code, "HANDOFF_STATE");
    }
    request(&mut board, "s1", 6_000).unwrap();
    let cancelled = board.cancel("s1", &agent(), 6_500).unwrap();
    assert_eq!(cancelled["state"], "cancelled");
    assert_eq!(
        board.take("s1", &window(), 6_600).unwrap_err().code,
        "HANDOFF_STATE"
    );
    // Without any request: every action but request is a state error.
    assert_eq!(
        board.return_control("s9", &cli(), 1).unwrap_err().code,
        "HANDOFF_STATE"
    );
    let states: Vec<String> = board
        .drain_events()
        .iter()
        .map(|e| e.event["state"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(
        states,
        ["requested", "taken", "returned", "requested", "cancelled"]
    );
}

#[test]
fn h03_return_and_take_are_refused_over_mcp_whatever_the_label() {
    let mut board = HandoffBoard::default();
    request(&mut board, "s1", 1_000).unwrap();
    // The label is self-reported: an MCP client calling itself "user" is still MCP.
    let spoofed = Provenance {
        client: "user".into(),
        via: Via::Mcp,
        connection: Some("m-1".into()),
    };
    for by in [agent(), spoofed] {
        assert_eq!(
            board.return_control("s1", &by, 2_000).unwrap_err().code,
            "HANDOFF_RETURN_FORBIDDEN"
        );
        assert_eq!(
            board.take("s1", &by, 2_000).unwrap_err().code,
            "HANDOFF_RETURN_FORBIDDEN"
        );
    }
    for via in [Via::Gherkin, Via::Group] {
        let by = Provenance {
            client: "local".into(),
            via,
            connection: None,
        };
        assert_eq!(
            check_handoff_channel(HandoffAction::Return, &by)
                .unwrap_err()
                .code,
            "HANDOFF_RETURN_FORBIDDEN"
        );
    }
    // The CLI (and the window, and an untagged local socket or stdin) may.
    for via in [Via::Cli, Via::Ui, Via::Socket, Via::Stdin] {
        let by = Provenance {
            client: "local".into(),
            via,
            connection: None,
        };
        check_handoff_channel(HandoffAction::Return, &by).unwrap();
        check_handoff_channel(HandoffAction::Take, &by).unwrap();
    }
    // The agent side (request, cancel, status) is open to every channel.
    check_handoff_channel(HandoffAction::Request, &agent()).unwrap();
    check_handoff_channel(HandoffAction::Cancel, &agent()).unwrap();
    board.return_control("s1", &cli(), 3_000).unwrap();
}

#[test]
fn d2_no_window_is_no_desktop_unless_allow_headless() {
    let mut board = HandoffBoard::default();
    let headless = |allow: bool| HandoffRequest {
        reason: "Enter the SMS code".into(),
        by: agent(),
        now_ms: 10,
        allow_headless: allow,
        window_present: false,
        lease_owner: None,
        navigation_id: None,
    };
    assert_eq!(
        board.request("s1", headless(false)).unwrap_err().code,
        "NO_DESKTOP"
    );
    assert!(board.drain_events().is_empty());
    let view = board.request("s1", headless(true)).unwrap();
    assert_eq!(view["allowHeadless"], true);
    // Headless: there is no window, so only the CLI returns it.
    assert_eq!(
        board.take("s1", &window(), 20).unwrap_err().code,
        "HANDOFF_STATE"
    );
    board.return_control("s1", &cli(), 30).unwrap();
}

#[test]
fn h02_acting_commands_are_refused_while_awaiting_and_reads_still_answer() {
    let mut board = HandoffBoard::default();
    request(&mut board, "s1", 1_000).unwrap();
    let blocked = [
        json!({"method": "click", "params": {"space": "s1", "x": 1, "y": 1}}),
        json!({"method": "navigate", "params": {"space": "s1", "url": "https://a.test/"}}),
        json!({"method": "type", "params": {"space": "s1", "text": "x"}}),
        json!({"method": "plan", "params": {"space": "s1", "steps": [{"op": "press", "key": "Enter"}]}}),
        json!({"method": "space.close", "params": {"space": "s1"}}),
        json!({"method": "space.claim", "params": {"space": "s1", "owner": "other"}}),
    ];
    for value in blocked {
        let error = board
            .blocks("s1", &command(value.clone()), &agent(), 4_000)
            .unwrap_err();
        assert_eq!(error.code, "HANDOFF_PENDING", "{value}");
        let details = error.details.unwrap();
        assert_eq!(details["reason"], "Solve the CAPTCHA");
        assert_eq!(details["elapsedMs"], 3_000);
        assert_eq!(details["state"], "requested");
        assert!(error.message.contains("Solve the CAPTCHA"));
    }
    let reads = [
        json!({"method": "status", "params": {"space": "s1"}}),
        json!({"method": "snapshot", "params": {"space": "s1"}}),
        json!({"method": "screenshot", "params": {"space": "s1"}}),
        json!({"method": "text", "params": {"space": "s1"}}),
        json!({"method": "wait", "params": {"space": "s1", "condition": {"kind": "handoff"}}}),
        json!({"method": "space.release", "params": {"space": "s1", "lease": "t"}}),
        json!({"method": "cancel", "params": {"space": "s1"}}),
        json!({"method": "handoff", "params": {"space": "s1", "action": "cancel"}}),
        json!({"method": "handoff", "params": {"space": "s1", "action": "status"}}),
    ];
    for value in reads {
        board
            .blocks("s1", &command(value.clone()), &agent(), 4_000)
            .unwrap_or_else(|e| panic!("{value}: {e}"));
    }
    // Another space is not affected; the person at the window acts freely.
    let click = |space: &str| {
        command(json!({"method": "click", "params": {"space": space, "x": 1, "y": 1}}))
    };
    board.blocks("s2", &click("s2"), &agent(), 4_000).unwrap();
    board.blocks("s1", &click("s1"), &window(), 4_000).unwrap();
    // A CLI is not the person at the window: it may return, not act on the page.
    assert_eq!(
        board
            .blocks("s1", &click("s1"), &cli(), 4_000)
            .unwrap_err()
            .code,
        "HANDOFF_PENDING"
    );
    // Taken is still pending for the agent; returned is over.
    board.take("s1", &window(), 5_000).unwrap();
    assert!(board.blocks("s1", &click("s1"), &agent(), 6_000).is_err());
    board.return_control("s1", &window(), 7_000).unwrap();
    board.blocks("s1", &click("s1"), &agent(), 8_000).unwrap();
}

#[test]
fn h02_blocked_commands_are_the_mutations_of_the_pause() {
    // The same classification as the 042-B pause: every `is_mutation` but the handoff
    // itself is held back, and nothing the pause lets through is.
    let samples = [
        json!({"method": "status", "params": {"space": "s1"}}),
        json!({"method": "click", "params": {"space": "s1", "x": 1, "y": 1}}),
        json!({"method": "evidence", "params": {"space": "s1", "action": "status"}}),
        json!({"method": "evidence", "params": {"space": "s1", "action": "export"}}),
        json!({"method": "cookies", "params": {"space": "s1", "action": "list"}}),
        json!({"method": "handoff", "params": {"space": "s1", "action": "request", "reason": "x"}}),
    ];
    for value in samples {
        let cmd = command(value.clone());
        let expected = is_mutation(&cmd) && !matches!(cmd, Command::Handoff(_));
        assert_eq!(handoff_blocks_command(&cmd), expected, "{value}");
    }
}

#[test]
fn h04_wait_ends_on_return_with_the_duration_and_who_returned() {
    let mut board = HandoffBoard::default();
    request(&mut board, "s1", 1_000).unwrap();
    let wait = HandoffWait::start(&board, "s1", 60_000, 1_500).unwrap();
    assert!(wait.poll(&board, 2_000, false).is_none());
    board.take("s1", &window(), 2_500).unwrap();
    assert!(wait.poll(&board, 3_000, false).is_none());
    board.return_control("s1", &window(), 9_000).unwrap();
    let done = wait.poll(&board, 9_010, false).unwrap().unwrap();
    assert_eq!(done.returned_by.via, Via::Ui);
    assert_eq!(done.duration_ms, 8_000);
    assert_eq!(done.navigation_id, Some(3));
    // Already returned before the wait started: it ends at once.
    let late = HandoffWait::start(&board, "s1", 60_000, 9_500).unwrap();
    assert!(late.poll(&board, 9_500, false).unwrap().is_ok());
}

#[test]
fn h04_wait_times_out_is_cancelled_and_reports_a_withdrawn_or_cancelled_request() {
    let mut board = HandoffBoard::default();
    // Nothing to wait for.
    assert_eq!(
        HandoffWait::start(&board, "s1", 1_000, 0).unwrap_err().code,
        "HANDOFF_STATE"
    );
    request(&mut board, "s1", 1_000).unwrap();
    let wait = HandoffWait::start(&board, "s1", 5_000, 1_000).unwrap();
    let timeout = wait.poll(&board, 6_000, false).unwrap().unwrap_err();
    assert_eq!(timeout.code, "WAIT_TIMEOUT");
    assert_eq!(timeout.details.unwrap()["state"], "requested");
    let cancelled = wait.poll(&board, 2_000, true).unwrap().unwrap_err();
    assert_eq!(cancelled.code, "CANCELLED");
    board.cancel("s1", &agent(), 2_000).unwrap();
    assert_eq!(
        wait.poll(&board, 2_100, false).unwrap().unwrap_err().code,
        "HANDOFF_CANCELLED"
    );
    request(&mut board, "s1", 3_000).unwrap();
    let wait = HandoffWait::start(&board, "s1", 5_000, 3_000).unwrap();
    board.withdraw("s1", 3_500, "lease expired").unwrap();
    let withdrawn = wait.poll(&board, 3_600, false).unwrap().unwrap_err();
    assert_eq!(withdrawn.code, "HANDOFF_WITHDRAWN");
    // A newer request does not answer a wait on the old one.
    request(&mut board, "s1", 4_000).unwrap();
    assert_eq!(
        wait.poll(&board, 4_100, false).unwrap().unwrap_err().code,
        "HANDOFF_WITHDRAWN"
    );
    assert!(validate_handoff_wait_timeout(MAX_HANDOFF_WAIT_MS).is_ok());
    assert!(validate_handoff_wait_timeout(MAX_HANDOFF_WAIT_MS + 1).is_err());
    assert!(validate_handoff_wait_timeout(0).is_err());
}

#[test]
fn d3_withdraw_only_ends_a_pending_request_and_says_why() {
    let mut board = HandoffBoard::default();
    assert!(board.withdraw("s1", 1, "lease expired").is_none());
    request(&mut board, "s1", 1_000).unwrap();
    board.take("s1", &window(), 1_500).unwrap();
    let view = board.withdraw("s1", 2_000, "lease expired").unwrap();
    assert_eq!(view["state"], "withdrawn");
    assert_eq!(view["withdrawnReason"], "lease expired");
    assert!(board.withdraw("s1", 2_100, "lease expired").is_none());
    // A closed space forgets its request (an active one is withdrawn first).
    request(&mut board, "s2", 3_000).unwrap();
    board.forget("s2", 3_100);
    assert_eq!(board.view("s2", 3_200), Value::Null);
    let last = board.drain_events().pop().unwrap();
    assert_eq!(
        (last.space.as_str(), last.event["state"].as_str()),
        ("s2", Some("withdrawn"))
    );
    assert_eq!(last.event["withdrawnReason"], "space closed");
}

#[test]
fn d3_pending_requests_tied_to_a_lease_are_listed_for_the_host() {
    let mut board = HandoffBoard::default();
    board
        .request(
            "s1",
            HandoffRequest {
                reason: "2FA".into(),
                by: agent(),
                now_ms: 1,
                allow_headless: false,
                window_present: true,
                lease_owner: Some("agent-a".into()),
                navigation_id: None,
            },
        )
        .unwrap();
    request(&mut board, "s2", 1).unwrap();
    assert_eq!(
        board.leased_pending(),
        vec![("s1".to_owned(), "agent-a".to_owned())]
    );
}

#[test]
fn n01_space_names_are_short_lowercase_and_unique() {
    for ok in ["checkout-qa", "a", "0-9", &"x".repeat(48)] {
        validate_space_name(ok).unwrap();
    }
    for bad in [
        "",
        "Checkout",
        "check out",
        "ñ",
        "a_b",
        "@x",
        &"x".repeat(49),
    ] {
        assert_eq!(
            validate_space_name(bad).unwrap_err().code,
            "INVALID_ARGUMENT",
            "{bad}"
        );
    }
    let mut names = SpaceNames::default();
    assert_eq!(
        names.decide("checkout", false).unwrap(),
        NameDecision::Create
    );
    names.assign("checkout", "s1");
    assert_eq!(names.name_of("s1"), Some("checkout"));
    assert_eq!(
        names.decide("checkout", false).unwrap_err().code,
        "SPACE_NAME_TAKEN"
    );
    // N02: reuse returns the open space instead.
    assert_eq!(
        names.decide("checkout", true).unwrap(),
        NameDecision::Reuse("s1".into())
    );
    names.forget_space("s1");
    assert_eq!(
        names.decide("checkout", false).unwrap(),
        NameDecision::Create
    );
    names.assign("a", "s2");
    names.assign("b", "s3");
    names.retain(&["s3".to_owned()]);
    assert_eq!(names.name_of("s2"), None);
    assert_eq!(names.name_of("s3"), Some("b"));
}

#[test]
fn n01_space_create_takes_a_name_and_reuse_needs_one() {
    let create =
        command(json!({"method": "space.create", "params": {"name": "checkout", "reuse": true}}));
    create.validate().unwrap();
    assert!(
        matches!(&create, Command::Create { name: Some(n), reuse: true, .. } if n == "checkout")
    );
    let bad = command(json!({"method": "space.create", "params": {"name": "Checkout"}}));
    assert_eq!(bad.validate().unwrap_err().code, "INVALID_ARGUMENT");
    let orphan = command(json!({"method": "space.create", "params": {"reuse": true}}));
    assert_eq!(orphan.validate().unwrap_err().code, "INVALID_ARGUMENT");
}

#[test]
fn n03_space_name_in_a_request_becomes_a_name_reference_resolved_by_the_host() {
    let request: Request = serde_json::from_value(
        json!({"id": "1", "method": "click", "params": {"spaceName": "checkout", "x": 1, "y": 2}}),
    )
    .unwrap();
    let wire = serde_json::to_value(&request.command).unwrap();
    assert_eq!(wire["params"]["space"], "@checkout");
    assert_eq!(space_name_ref(&wire["params"]["space"]), Some("checkout"));
    // Both, or an invalid name, is a bad request.
    for bad in [
        json!({"id": "1", "method": "status", "params": {"space": "s1", "spaceName": "checkout"}}),
        json!({"id": "1", "method": "status", "params": {"spaceName": "Bad Name"}}),
        json!({"id": "1", "method": "status", "params": {"spaceName": 3}}),
        json!({"id": "1", "method": "status", "params": {"space": "s1"}, "extra": 1}),
    ] {
        assert!(
            serde_json::from_value::<Request>(bad.clone()).is_err(),
            "{bad}"
        );
    }
    // Plain requests are unchanged, with or without a client.
    let plain: Request = serde_json::from_value(json!({"id": "2", "method": "space.list",
        "client": {"id": "c", "kind": "cli"}}))
    .unwrap();
    assert!(matches!(plain.command, Command::List));
    assert!(plain.client.is_some());

    let mut names = SpaceNames::default();
    names.assign("checkout", "s1");
    let resolved = names
        .resolve_command(command(
            json!({"method": "click", "params": {"space": "@checkout", "x": 1, "y": 2}}),
        ))
        .unwrap();
    assert!(matches!(&resolved, Command::Click { space, .. } if space == "s1"));
    let unknown = names
        .resolve_command(command(
            json!({"method": "status", "params": {"space": "@nope"}}),
        ))
        .unwrap_err();
    assert_eq!(unknown.code, "UNKNOWN_SPACE");
    // An id is passed through untouched.
    let id = names
        .resolve_command(command(
            json!({"method": "status", "params": {"space": "s9"}}),
        ))
        .unwrap();
    assert!(matches!(&id, Command::Status { space } if space == "s9"));
}

#[test]
fn n04_a_name_resolves_to_the_same_command_as_the_id() {
    // The name is only an alias: the resolved command is byte-identical to the one sent
    // with the id, lease token included, so the engine's lease check sees no difference.
    let mut names = SpaceNames::default();
    names.assign("checkout", "s1");
    let by_name = names
        .resolve_command(command(json!({"method": "navigate", "params": {
            "space": "@checkout", "url": "https://a.test/", "lease": "wrong"}})))
        .unwrap();
    let by_id = command(json!({"method": "navigate", "params": {
        "space": "s1", "url": "https://a.test/", "lease": "wrong"}}));
    assert_eq!(
        serde_json::to_value(&by_name).unwrap(),
        serde_json::to_value(&by_id).unwrap()
    );
}

#[test]
fn h04_wait_condition_handoff_has_its_own_timeout_and_cannot_be_combined() {
    let wait = command(json!({"method": "wait", "params": {"space": "s1",
        "condition": {"kind": "handoff"}, "timeoutMs": 1_800_000}}));
    wait.validate().unwrap();
    let over = command(json!({"method": "wait", "params": {"space": "s1",
        "condition": {"kind": "handoff"}, "timeoutMs": 1_800_001}}));
    assert_eq!(over.validate().unwrap_err().code, "INVALID_ARGUMENT");
    let long_load = command(json!({"method": "wait", "params": {"space": "s1",
        "condition": {"kind": "load"}, "timeoutMs": 60_000}}));
    assert!(long_load.validate().is_err());
    let nested = command(json!({"method": "wait", "params": {"space": "s1",
        "condition": {"kind": "all", "conditions": [{"kind": "handoff"}]}}}));
    assert_eq!(nested.validate().unwrap_err().code, "INVALID_ARGUMENT");
    assert!(handoff_wait_timeout(&wait).is_some());
    assert!(handoff_wait_timeout(&long_load).is_none());
}

#[test]
fn h09_plan_handoff_step_validates_and_maps_to_a_request() {
    let step: PlanStep =
        serde_json::from_value(json!({"op": "handoff", "reason": "Confirm the payment"})).unwrap();
    step.validate().unwrap();
    assert_eq!(step.op_name(), "handoff");
    let empty: PlanStep = serde_json::from_value(json!({"op": "handoff", "reason": " "})).unwrap();
    assert!(empty.validate().is_err());
    // A plan cannot wait for a person: the handoff step ends it instead.
    let wait: Result<PlanStep, _> =
        serde_json::from_value(json!({"op": "wait", "condition": {"kind": "handoff"}}));
    assert!(wait.map(|s| s.validate().is_err()).unwrap_or(true));
    let steps: Vec<PlanStep> = serde_json::from_value(json!([
        {"op": "navigate", "url": "https://a.test/"},
        {"op": "handoff", "reason": "Solve the CAPTCHA"},
        {"op": "click", "x": 1, "y": 1}
    ]))
    .unwrap();
    assert_eq!(first_handoff_step(&steps), Some(1));
    assert_eq!(first_handoff_step(&steps[2..]), None);
    let error = plan_handoff_error(
        1,
        &steps[1],
        &steps[2..],
        json!({"state": "requested"}),
        json!([{"op": "navigate", "ok": true}]),
    );
    assert_eq!(error.code, "PLAN_HANDOFF");
    let details = error.details.unwrap();
    assert_eq!(details["stoppedAt"], 1);
    assert_eq!(details["handoff"]["state"], "requested");
    let remaining = &details["remainingSteps"][0];
    assert_eq!(
        (remaining["op"].as_str(), remaining["x"].as_i64()),
        (Some("click"), Some(1))
    );
    // Null members are dropped and what is left parses back to the same step.
    assert!(remaining.get("ref").is_none());
    let again: PlanStep = serde_json::from_value(remaining.clone()).unwrap();
    assert_eq!(again, steps[2]);
    assert_eq!(details["steps"][0]["ok"], true);
}

#[test]
fn h05_activity_and_evidence_harvest_handoff_events_from_status() {
    let mut board = HandoffBoard::default();
    request(&mut board, "s1", 1_000).unwrap();
    board.return_control("s1", &window(), 4_000).unwrap();
    let events: Vec<Value> = board.drain_events().into_iter().map(|e| e.event).collect();
    let status = json!({"handoffEvents": events, "handoffEventsDropped": 0});
    let mut log = ActivityLog::default();
    // The first harvest is a baseline only for evidence; activity keeps what it sees.
    log.harvest("s1", &status, 0, 5_000);
    let query = ActivityQuery::new(None, None, Some(vec!["handoff".into()])).unwrap();
    let rows = log.query("s1", &query);
    let rows = rows["entries"].as_array().unwrap();
    assert_eq!(rows.len(), 2, "{rows:?}");
    assert_eq!(rows[0]["state"], "requested");
    assert_eq!(rows[0]["via"], "mcp");
    assert_eq!(rows[1]["state"], "returned");
    assert_eq!(rows[1]["client"], "user");
    assert_eq!(rows[1]["durationMs"], 3_000);
    assert_eq!(rows[1]["reason"], "Solve the CAPTCHA");
}

#[test]
fn h07_the_person_at_the_window_borrows_the_agents_lease_only_during_a_handoff() {
    let mut board = HandoffBoard::default();
    let click = command(json!({"method":"click","params":{"space":"s1","x":1,"y":2}}));
    let status = command(json!({"method":"status","params":{"space":"s1"}}));
    // No handoff: the window's input honours leases as before (042-B).
    assert!(!board.lends_lease("s1", &click, &window()));
    request(&mut board, "s1", 10).unwrap();
    // Requested or taken: the person's input acts under the agent's lease.
    assert!(board.lends_lease("s1", &click, &window()));
    board.take("s1", &window(), 20).unwrap();
    assert!(board.lends_lease("s1", &click, &window()));
    // Never for the CLI, MCP or another space, nor for reads (they need no lease).
    assert!(!board.lends_lease("s1", &click, &cli()));
    assert!(!board.lends_lease("s1", &click, &agent()));
    assert!(!board.lends_lease("s2", &click, &window()));
    assert!(!board.lends_lease("s1", &status, &window()));
    board.return_control("s1", &window(), 30).unwrap();
    assert!(!board.lends_lease("s1", &click, &window()));
}

#[test]
fn h07_with_lease_fills_only_a_missing_lease() {
    let click = command(json!({"method":"click","params":{"space":"s1","x":1,"y":2}}));
    let filled = with_lease(click, "tok").unwrap();
    let wire = serde_json::to_value(&filled).unwrap();
    assert_eq!(wire["params"]["lease"], "tok");
    let own = command(json!({"method":"click","params":{"space":"s1","x":1,"y":2,"lease":"mine"}}));
    let kept = serde_json::to_value(with_lease(own, "tok").unwrap()).unwrap();
    assert_eq!(kept["params"]["lease"], "mine");
}
