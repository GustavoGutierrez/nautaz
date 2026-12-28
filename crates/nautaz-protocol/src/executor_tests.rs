use super::*;
use serde_json::json;

fn hello(contract: u32, engine: &str) -> ExecutorMessage {
    ExecutorMessage::Hello {
        contract,
        engine: engine.into(),
        version: "1.0".into(),
        build: "test-1".into(),
        operations: vec![ExecutorOp::Navigate],
    }
}

#[test]
fn m16_frames_round_trip_and_end_cleanly() {
    let mut wire = Vec::new();
    write_frame(&mut wire, &HostMessage::Cancel { id: 7 }, &[]).unwrap();
    write_frame(&mut wire, &HostMessage::Shutdown, &[1, 2, 3]).unwrap();
    let mut input = &wire[..];
    let read = |input: &mut &[u8]| read_frame::<HostMessage>(input).unwrap();
    assert_eq!(
        read(&mut input),
        Some((HostMessage::Cancel { id: 7 }, vec![]))
    );
    assert_eq!(
        read(&mut input),
        Some((HostMessage::Shutdown, vec![1, 2, 3]))
    );
    assert_eq!(read(&mut input), None);
}

#[test]
fn m16_an_excessive_length_is_refused_before_reading_or_allocating() {
    for (json_len, blob_len) in [(u32::MAX, 0), (2, u32::MAX), (8 << 20 | 1, 0)] {
        let mut wire = json_len.to_le_bytes().to_vec();
        wire.extend(blob_len.to_le_bytes());
        wire.extend(b"{}");
        let mut input = &wire[..];
        let error = read_frame::<Value>(&mut input).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData, "{error}");
        assert_eq!(input, b"{}", "the body was not touched");
    }
    let big = Value::String("x".repeat(MAX_EXECUTOR_JSON));
    assert!(write_frame(&mut Vec::new(), &big, &[]).is_err());
}

#[test]
fn m16_a_cut_or_malformed_frame_is_an_error() {
    let mut wire = Vec::new();
    write_frame(&mut wire, &HostMessage::Shutdown, &[9; 4]).unwrap();
    for cut in [1, 7, 9, wire.len() - 1] {
        assert!(
            read_frame::<HostMessage>(&mut &wire[..cut]).is_err(),
            "{cut}"
        );
    }
    let mut wire = Vec::new();
    write_frame(&mut wire, &json!({"type": "nope"}), &[]).unwrap();
    assert!(read_frame::<ExecutorMessage>(&mut &wire[..]).is_err());
}

#[test]
fn m16_only_the_exact_contract_and_engine_are_accepted() {
    let greeting = check_greeting(hello(1, "test"), EngineName::Test).unwrap();
    assert_eq!(greeting.identity.version, "1.0");
    let code = |message| check_greeting(message, EngineName::Test).unwrap_err().code;
    assert_eq!(code(hello(2, "test")), "ENGINE_IPC_INCOMPATIBLE");
    assert_eq!(code(hello(0, "test")), "ENGINE_IPC_INCOMPATIBLE");
    assert_eq!(code(hello(1, "chromium")), "ENGINE_IPC_INCOMPATIBLE");
    let mut odd = hello(1, "test");
    if let ExecutorMessage::Hello { version, .. } = &mut odd {
        *version = "1.0\n<script>".into();
    }
    assert_eq!(code(odd), "ENGINE_IPC_INCOMPATIBLE");
    let reply = ExecutorMessage::Reply {
        id: 1,
        result: Value::Null,
        error: None,
    };
    assert_eq!(code(reply), "ENGINE_IPC_INCOMPATIBLE");
}

#[test]
fn m16_a_late_or_repeated_reply_never_answers_another_request() {
    let mut ledger = RequestLedger::default();
    let first = ledger.issue();
    ledger.abandon();
    let second = ledger.issue();
    assert_eq!(ledger.accept(first), ReplyFate::Discard);
    assert_eq!(ledger.accept(second), ReplyFate::Deliver);
    assert_eq!(ledger.accept(second), ReplyFate::Discard);
    assert_eq!(ledger.accept(second + 1), ReplyFate::Violation);
    assert_eq!(ledger.accept(0), ReplyFate::Violation);
    assert_eq!(ledger.discarded, 2);
}

#[test]
fn m16_a_ref_of_another_space_or_document_is_stale() {
    let (mut one, mut two) = (RefRange::new(1), RefRange::new(2));
    assert!(one.observe_next(one.floor() + 3, false));
    assert!(two.observe_next(two.floor() + 3, false));
    let of_one = format!("r{}", one.floor() - 1);
    one.check(&of_one).unwrap();
    assert_eq!(two.check(&of_one).unwrap_err().code, "STALE_REFERENCE");
    // A Chromium ref (small numbers) and one not issued yet.
    assert!(one.check("r1").is_err());
    assert!(one.check(&format!("r{}", one.floor())).is_err());
    one.new_document();
    assert_eq!(one.check(&of_one).unwrap_err().code, "STALE_REFERENCE");
    // An answer of the replaced document that arrives late.
    let late = format!("r{}", one.floor());
    assert!(one.observe_next(one.floor() + 1, true));
    assert_eq!(one.check(&late).unwrap_err().code, "STALE_REFERENCE");
    // The page cannot claim numbers of the next space.
    assert!(!one.observe_next(RefRange::new(2).floor() + 1, false));
}

#[test]
fn m16_page_text_in_events_is_bounded_at_a_character() {
    let event = ExecutorEvent::Title {
        title: "ñ".repeat(MAX_EXECUTOR_TEXT),
    };
    let ExecutorEvent::Title { title } = event.bounded() else {
        panic!()
    };
    assert!(title.len() <= MAX_EXECUTOR_TEXT && title.ends_with('ñ'));
}
