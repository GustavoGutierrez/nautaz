use super::*;

#[test]
fn m16_requests_are_one_json_object() {
    let sent: Value = serde_json::from_str(&request(
        7,
        "browsingContext.close",
        json!({"context": "c"}),
    ))
    .unwrap();
    assert_eq!(
        sent,
        json!({"id": 7, "method": "browsingContext.close", "params": {"context": "c"}})
    );
}

#[test]
fn m16_answers_errors_and_events_are_told_apart() {
    let ok = r#"{"type":"success","id":3,"result":{"a":1}}"#;
    assert_eq!(
        parse(ok).unwrap(),
        Incoming::Reply {
            id: 3,
            result: Ok(json!({"a": 1}))
        }
    );
    let failed = r#"{"type":"error","id":4,"error":"unknown error","message":"Error: NS_ERROR_UNKNOWN_HOST","stacktrace":"x"}"#;
    assert_eq!(
        parse(failed).unwrap(),
        Incoming::Reply {
            id: 4,
            result: Err("NS_ERROR_UNKNOWN_HOST".into())
        }
    );
    // Without a message its kind says it.
    let bare = r#"{"type":"error","id":4,"error":"no such frame","message":""}"#;
    assert_eq!(
        parse(bare).unwrap(),
        Incoming::Reply {
            id: 4,
            result: Err("no such frame".into())
        }
    );
    let event = r#"{"type":"event","method":"browsingContext.load","params":{"url":"u"}}"#;
    assert_eq!(
        parse(event).unwrap(),
        Incoming::Event {
            method: "browsingContext.load".into(),
            params: json!({"url": "u"})
        }
    );
}

#[test]
fn m16_what_is_not_bidi_is_an_error() {
    for text in [
        "",
        "[]",
        "{",
        r#"{"type":"success","result":{}}"#,
        r#"{"type":"event"}"#,
        r#"{"type":"other","id":1}"#,
        // An error nobody asked for has no id: Firefox did not understand us.
        r#"{"type":"error","id":null,"error":"invalid argument","message":"m"}"#,
    ] {
        assert!(parse(text).is_err(), "{text}");
    }
}

#[test]
fn m16_the_port_is_read_from_its_line_only() {
    let line = "WebDriver BiDi listening on ws://127.0.0.1:36223";
    assert_eq!(port_of_line(line), Some(36223));
    for line in [
        "*** You are running in headless mode.",
        "WebDriver BiDi listening on ws://192.168.0.2:36223",
        "WebDriver BiDi listening on ws://127.0.0.1:0",
        "WebDriver BiDi listening on ws://127.0.0.1:99999",
        "WebDriver BiDi listening on ws://127.0.0.1:12x",
        "page says WebDriver BiDi listening on ws://127.0.0.1:1234",
    ] {
        assert_eq!(port_of_line(line), None, "{line}");
    }
}

#[test]
fn m16_a_probe_answers_text_and_its_realm() {
    let said =
        json!({"type": "success", "realm": "r1", "result": {"type": "string", "value": "{}"}});
    assert_eq!(probe_answer(&said).unwrap(), ("r1".into(), "{}".into()));
    let thrown =
        json!({"type": "exception", "realm": "r1", "exceptionDetails": {"text": "Error: no"}});
    assert_eq!(probe_answer(&thrown).unwrap_err(), "Error: no");
    let nothing = json!({"type": "success", "realm": "r1", "result": {"type": "null"}});
    assert!(probe_answer(&nothing).is_err());
    assert!(probe_answer(&json!({})).is_err());
}

#[test]
fn m07_the_identity_is_the_one_of_the_running_browser() {
    let session = json!({"sessionId": "s", "capabilities": {
        "browserName": "firefox", "browserVersion": "162.0.2", "moz:buildID": "20261218144139"}});
    assert_eq!(
        identity(&session).unwrap(),
        ("162.0.2".into(), "20261218144139".into())
    );
    let other = json!({"capabilities": {"browserName": "chrome", "browserVersion": "1", "moz:buildID": "2"}});
    assert!(identity(&other).is_err());
    assert!(identity(&json!({"capabilities": {"browserName": "firefox"}})).is_err());
}
