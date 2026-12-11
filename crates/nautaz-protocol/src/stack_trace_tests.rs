//! Spec 051 (E01–E03): tests of the stack trace model and the source map resolution.

use super::*;
use serde_json::json;

const MAP: &str = include_str!("../tests/fixtures/spec051/app.min.js.map");
const MAP_NO_CONTENT: &str = include_str!("../tests/fixtures/spec051/app.nocontent.js.map");
const INDEX_MAP: &str = include_str!("../tests/fixtures/spec051/index.js.map");
const BUNDLE: &str = include_str!("../tests/fixtures/spec051/app.min.js");
const ORIGINAL: &str = include_str!("../tests/fixtures/spec051/total.ts");

/// 1-based column of `needle` in the minified bundle's first line.
fn col(needle: &str) -> u32 {
    BUNDLE.lines().next().unwrap().find(needle).unwrap() as u32 + 1
}

fn cdp_exception() -> serde_json::Value {
    json!({
        "exceptionId": 1,
        "text": "Uncaught",
        "lineNumber": 0, "columnNumber": col("throw") - 1,
        "url": "https://shop.test/app.min.js?session=abc123",
        "exception": {"type": "object", "subtype": "error", "className": "Error",
            "description": "Error: no price token=s3cr3t-value\n    at p (https://shop.test/app.min.js:1:80)"},
        "stackTrace": {"callFrames": [
            {"functionName": "p", "url": "https://shop.test/app.min.js?session=abc123", "lineNumber": 0, "columnNumber": col("throw") - 1, "scriptId": "7"},
            {"functionName": "t", "url": "https://shop.test/app.min.js", "lineNumber": 0, "columnNumber": col("p(e)") - 1, "scriptId": "7"},
            {"functionName": "", "url": "https://shop.test/index.html", "lineNumber": 11, "columnNumber": 4, "scriptId": "8"}
        ]}
    })
}

#[test]
fn e01_exception_has_every_frame_one_based_and_redacted() {
    let mut secrets = SecretValues::default();
    secrets.remember("s3cr3t-value");
    let report = exception_from_cdp(&cdp_exception(), ExceptionKind::Exception, &secrets);
    assert_eq!(report.kind, ExceptionKind::Exception);
    assert_eq!(report.frames.len(), 3);
    let first = &report.frames[0];
    assert_eq!(first.function, "p");
    assert_eq!(first.line, 1);
    assert_eq!(first.column, col("throw"));
    assert_eq!(
        first.url,
        "https://shop.test/app.min.js?session=%5Bredacted%5D"
    );
    assert_eq!(report.frames[2].function, "(anonymous)");
    assert_eq!(report.frames[2].line, 12);
    // The message keeps the first line only, redacted like console messages.
    assert!(
        !report.message.contains("s3cr3t-value"),
        "{}",
        report.message
    );
    assert!(report.message.starts_with("Error: no price"));
    assert!(!report.message.contains("    at "));
    let json = serde_json::to_value(&report).unwrap();
    assert_eq!(json["kind"], "exception");
    assert_eq!(json["frames"][0]["line"], 1);
}

#[test]
fn e01_unhandled_rejection_and_bounded_frames() {
    let mut details = cdp_exception();
    let frames: Vec<_> = (0..80)
        .map(|i| json!({"functionName": format!("f{i}"), "url": "https://a.test/x.js", "lineNumber": i, "columnNumber": 0}))
        .collect();
    details["stackTrace"]["callFrames"] = json!(frames);
    details["exception"] = json!({"type": "string", "value": "boom"});
    let report = exception_from_cdp(
        &details,
        ExceptionKind::UnhandledRejection,
        &SecretValues::default(),
    );
    assert_eq!(report.frames.len(), MAX_STACK_FRAMES);
    assert!(report.frames_truncated);
    assert_eq!(report.message, "boom");
    assert_eq!(
        serde_json::to_value(&report).unwrap()["kind"],
        "unhandledRejection"
    );
    // Without a stack trace the top-level position is the single frame.
    let bare = json!({"text": "Uncaught SyntaxError", "url": "https://a.test/y.js", "lineNumber": 2, "columnNumber": 5});
    let report = exception_from_cdp(&bare, ExceptionKind::Exception, &SecretValues::default());
    assert_eq!(report.frames.len(), 1);
    assert_eq!((report.frames[0].line, report.frames[0].column), (3, 6));
}

#[test]
fn e02_resolves_a_minified_frame_to_the_original_typescript() {
    let map = parse_source_map(MAP.as_bytes()).unwrap();
    let pos = map.resolve(1, col("throw")).unwrap();
    assert_eq!(pos.source, "/src/cart/total.ts");
    assert_eq!(pos.line, 9);
    assert_eq!(pos.column, 20);
    let call = map.resolve(1, col("p(e)")).unwrap();
    assert_eq!((call.line, call.name.as_deref()), (4, Some("price")));
}

#[test]
fn e02_index_maps_with_sections() {
    let map = parse_source_map(INDEX_MAP.as_bytes()).unwrap();
    let first = map.resolve(1, col("throw")).unwrap();
    assert_eq!(
        (first.source.as_str(), first.line),
        ("/src/cart/total.ts", 9)
    );
    let second = map.resolve(2, 10).unwrap();
    assert_eq!(second.source, "b.ts");
    assert_eq!(
        (second.line, second.column, second.name.as_deref()),
        (1, 10, Some("boom"))
    );
}

#[test]
fn e02_boundary_positions() {
    let map = parse_source_map(MAP.as_bytes()).unwrap();
    // The very first column maps to the first segment.
    assert_eq!(map.resolve(1, 1).unwrap().line, 1);
    // Past the end of the line: the last segment still covers it.
    assert_eq!(map.resolve(1, 10_000).unwrap().line, 10);
    // A line without mappings never borrows a segment from an earlier line.
    assert!(map.resolve(2, 1).is_none());
    assert!(map.resolve(0, 1).is_none());
    assert!(map.resolve(1, 0).is_none());
}

#[test]
fn e02_invalid_and_too_large_maps() {
    for bad in [
        "",
        "{",
        "{\"version\":3}",
        "{\"version\":3,\"sources\":[],\"mappings\":\"!!\"}",
    ] {
        assert_eq!(
            parse_source_map(bad.as_bytes()).unwrap_err(),
            MapUnresolved::Invalid,
            "{bad}"
        );
    }
    let big = vec![b' '; MAX_SOURCE_MAP_BYTES as usize + 1];
    assert_eq!(parse_source_map(&big).unwrap_err(), MapUnresolved::TooLarge);
    assert_eq!(
        check_source_map_size(MAX_SOURCE_MAP_BYTES + 1),
        Err(MapUnresolved::TooLarge)
    );
    assert_eq!(check_source_map_size(10), Ok(()));
    assert_eq!(
        serde_json::to_value(MapUnresolved::CrossOrigin).unwrap(),
        "crossOrigin"
    );
    assert_eq!(
        serde_json::to_value(MapUnresolved::NotFound).unwrap(),
        "notFound"
    );
}

#[test]
fn e02_origin_rule() {
    let script = "https://shop.test/js/app.min.js";
    let same = source_map_sources(script, Some("app.min.js.map"), None).unwrap();
    assert_eq!(
        same,
        vec![MapSource::Url("https://shop.test/js/app.min.js.map".into())]
    );
    let absolute = source_map_sources(script, Some("https://shop.test/maps/a.map"), None).unwrap();
    assert_eq!(
        absolute,
        vec![MapSource::Url("https://shop.test/maps/a.map".into())]
    );
    assert_eq!(
        source_map_sources(script, Some("https://cdn.test/a.map"), None).unwrap_err(),
        MapUnresolved::CrossOrigin
    );
    assert_eq!(
        source_map_sources(script, Some("http://shop.test/a.map"), None).unwrap_err(),
        MapUnresolved::CrossOrigin
    );
    assert_eq!(
        source_map_sources(script, None, None).unwrap_err(),
        MapUnresolved::NotFound
    );
    assert_eq!(
        source_map_sources(script, Some("file:///etc/passwd"), None).unwrap_err(),
        MapUnresolved::CrossOrigin
    );
    let inline =
        source_map_sources(script, Some("data:application/json;base64,e30="), None).unwrap();
    assert!(matches!(inline[0], MapSource::Inline(_)));
    // A local folder from the user comes first, by file name only; cross-origin maps are
    // then readable from it.
    let dir = std::path::Path::new("/home/me/maps");
    let local = source_map_sources(
        script,
        Some("https://cdn.test/v2/a.min.js.map?x=1"),
        Some(dir),
    )
    .unwrap();
    assert_eq!(local, vec![MapSource::Local(dir.join("a.min.js.map"))]);
    let both = source_map_sources(script, Some("app.min.js.map"), Some(dir)).unwrap();
    assert_eq!(
        both,
        vec![
            MapSource::Local(dir.join("app.min.js.map")),
            MapSource::Url("https://shop.test/js/app.min.js.map".into())
        ]
    );
    // Without a mapping URL the local folder is tried with `<script>.map`.
    let guess = source_map_sources(script, None, Some(dir)).unwrap();
    assert_eq!(guess, vec![MapSource::Local(dir.join("app.min.js.map"))]);
}

#[test]
fn e02_inline_data_url_maps_decode() {
    use base64::Engine as _;
    let encoded = base64::engine::general_purpose::STANDARD.encode(MAP);
    let url = format!("data:application/json;charset=utf-8;base64,{encoded}");
    let bytes = decode_inline_source_map(&url).unwrap();
    let map = parse_source_map(&bytes).unwrap();
    assert_eq!(map.resolve(1, col("throw")).unwrap().line, 9);
    assert_eq!(
        decode_inline_source_map("data:text/plain,hello").unwrap_err(),
        MapUnresolved::Invalid
    );
}

#[test]
fn e02_source_maps_param_validation() {
    let ok: SourceMapOptions =
        serde_json::from_value(json!({"dir": "/home/me/project/dist"})).unwrap();
    ok.validate().unwrap();
    for bad in [
        json!({"dir": "relative/dir"}),
        json!({"dir": "/a/../b"}),
        json!({"dir": ""}),
    ] {
        let options: SourceMapOptions = serde_json::from_value(bad.clone()).unwrap();
        assert!(options.validate().is_err(), "{bad}");
    }
    assert!(serde_json::from_value::<SourceMapOptions>(json!({"dir": "/a", "url": "x"})).is_err());
}

#[test]
fn e03_snippet_from_sources_content_only() {
    let map = parse_source_map(MAP.as_bytes()).unwrap();
    let pos = map.resolve(1, col("throw")).unwrap();
    let snippet = map.snippet(&pos, &SecretValues::default()).unwrap();
    assert_eq!(snippet.start_line, 6);
    assert_eq!(snippet.lines.len(), 6); // lines 6..=11 (the file has 11 lines)
    assert_eq!(snippet.highlight, 9);
    assert!(snippet.lines[3].contains("throw new Error"));
    let bare = parse_source_map(MAP_NO_CONTENT.as_bytes()).unwrap();
    let pos = bare.resolve(1, col("throw")).unwrap();
    assert_eq!(pos.source, "cart/total.ts");
    assert!(bare.snippet(&pos, &SecretValues::default()).is_none());
}

#[test]
fn e03_snippet_from_a_local_file_and_safe_local_paths() {
    let snippet = snippet_from_text(ORIGINAL, 1, &SecretValues::default()).unwrap();
    assert_eq!((snippet.start_line, snippet.lines.len()), (1, 4));
    assert!(snippet_from_text(ORIGINAL, 99, &SecretValues::default()).is_none());
    let mut secrets = SecretValues::default();
    secrets.remember("no price");
    let scrubbed = snippet_from_text(ORIGINAL, 9, &secrets).unwrap();
    assert!(scrubbed.lines.iter().all(|line| !line.contains("no price")));
    let dir = std::path::Path::new("/home/me/project");
    assert_eq!(
        local_source_path(dir, "/src/cart/total.ts"),
        Some(dir.join("src/cart/total.ts"))
    );
    assert_eq!(
        local_source_path(dir, "webpack:///./src/a.ts"),
        Some(dir.join("src/a.ts"))
    );
    assert_eq!(local_source_path(dir, "../../etc/passwd"), None);
    assert_eq!(local_source_path(dir, "https://cdn.test/a.ts"), None);
}

#[test]
fn e02_resolve_stack_fills_original_or_the_reason() {
    let map = parse_source_map(MAP.as_bytes()).unwrap();
    let mut report = exception_from_cdp(
        &cdp_exception(),
        ExceptionKind::Exception,
        &SecretValues::default(),
    );
    let outcome = |frame: &StackFrame| -> Result<&ParsedSourceMap, MapUnresolved> {
        if frame.url.starts_with("https://shop.test/app.min.js") {
            Ok(&map)
        } else {
            Err(MapUnresolved::NotFound)
        }
    };
    resolve_stack(&mut report, outcome, &SecretValues::default());
    let json = serde_json::to_value(&report).unwrap();
    assert_eq!(
        json["frames"][0]["original"]["source"],
        "/src/cart/total.ts"
    );
    assert_eq!(json["frames"][0]["original"]["line"], 9);
    assert!(json["frames"][0]["original"]["snippet"]["lines"].is_array());
    assert_eq!(json["frames"][2]["unresolved"], "notFound");
    assert!(json["frames"][2].get("original").is_none());
}

#[test]
fn e03_share_report_profile_drops_source_snippets_and_heap_files() {
    let report = json!({
        "console": [{"source": "https://shop.test/app.min.js", "exception": {"frames": [
            {"url": "https://shop.test/app.min.js", "line": 1, "column": 80, "function": "p",
             "original": {"source": "/src/cart/total.ts", "line": 9, "column": 20,
                "snippet": {"startLine": 6, "highlight": 9, "lines": ["secret code"]}}}
        ]}}],
        "steps": [{"op": "heap", "data": {"path": "/home/me/heap/s-1.heapsnapshot",
            "summary": {"nodeCount": 3}}}],
        "events": [], "assertions": [], "scenarios": [], "case": null,
        "coverage": {"notes": []}
    });
    let mut share = report.clone();
    apply_report_profile(&mut share, ReportProfile::Share);
    let text = share.to_string();
    assert!(!text.contains("secret code"), "{text}");
    assert!(!text.contains(".heapsnapshot"), "{text}");
    assert_eq!(
        share["console"][0]["exception"]["frames"][0]["original"]["line"],
        9
    );
    assert_eq!(share["steps"][0]["data"]["summary"]["nodeCount"], 3);
    let mut full = report.clone();
    apply_report_profile(&mut full, ReportProfile::Full);
    assert!(full.to_string().contains("secret code"));
}

fn console_report(message: &str) -> ExceptionReport {
    ExceptionReport {
        kind: ExceptionKind::Exception,
        message: message.to_string(),
        frames: vec![StackFrame {
            url: "https://shop.test/app.min.js".into(),
            line: 1,
            column: 9,
            function: "p".into(),
            original: None,
            unresolved: None,
        }],
        frames_truncated: false,
    }
}

#[test]
fn e01_stack_joins_its_console_message_in_either_order() {
    let mut buffer = ConsoleBuffer::default();
    // Console first, then the DevTools report.
    buffer.push("log", None, None, "hello", 1);
    buffer.push(
        "error",
        Some("https://shop.test/app.min.js"),
        Some(1),
        "Uncaught Error: no price",
        2,
    );
    buffer.attach_stack(
        console_report("Error: no price"),
        vec!["https://shop.test/app.min.js?k=1".into()],
        3,
    );
    let records = buffer.messages();
    assert!(records[0].stack.is_none());
    let stack = records[1].stack.as_ref().expect("attached");
    assert_eq!(stack.frames.len(), 1);
    assert_eq!(
        records[1].stack_urls,
        vec!["https://shop.test/app.min.js?k=1".to_string()]
    );
    let json = serde_json::to_value(&records[1]).unwrap();
    assert!(json.get("stackUrls").is_none(), "raw URLs never serialized");
    assert_eq!(json["stack"]["frames"][0]["function"], "p");
    // Report first, then the console message (an unhandled rejection).
    let mut rejection = console_report("Error: later");
    rejection.kind = ExceptionKind::UnhandledRejection;
    buffer.attach_stack(rejection, vec![], 10);
    buffer.push(
        "error",
        None,
        None,
        "Uncaught (in promise) Error: later",
        11,
    );
    assert!(buffer.messages().last().unwrap().stack.is_some());
    // A plain console.error never takes a stack.
    buffer.attach_stack(console_report("Error: other"), vec![], 20);
    buffer.push("error", None, None, "Error: other", 21);
    assert!(buffer.messages().last().unwrap().stack.is_none());
    // Unpaired reports become their own entries after the window.
    buffer.flush_stacks(20 + STACK_PAIRING_WINDOW_MS - 1);
    assert_eq!(buffer.messages().len(), 4);
    buffer.flush_stacks(20 + STACK_PAIRING_WINDOW_MS);
    let last = buffer.messages().last().unwrap();
    assert_eq!(last.message, "Uncaught Error: other");
    assert_eq!(last.level, "error");
    assert!(last.stack.is_some());
    // A rejection without its console message was handled by the page: dropped.
    let mut handled = console_report("Error: handled");
    handled.kind = ExceptionKind::UnhandledRejection;
    buffer.attach_stack(handled, vec![], 30);
    buffer.flush_stacks(30 + STACK_PAIRING_WINDOW_MS);
    assert_eq!(buffer.messages().len(), 5);
    assert_eq!(
        buffer.messages().last().unwrap().message,
        "Uncaught Error: other"
    );
}

#[test]
fn e01_rejection_stack_text_becomes_cdp_call_frames() {
    let stack = "Error: payment declined\n    at pay (https://shop.test/app.js:10:37)\n    at async Object.checkout [as run] (https://shop.test/app.js:20:5)\n    at new Cart (https://shop.test/cart.js:3:9)\n    at https://shop.test/index.html:12:3\n    at eval (eval at load (https://shop.test/app.js:1:1), <anonymous>:1:7)\n    not a frame line";
    let details = rejection_details(stack);
    assert_eq!(details["text"], "Uncaught (in promise)");
    assert_eq!(
        details["exception"]["description"],
        "Error: payment declined"
    );
    let frames = details["stackTrace"]["callFrames"].as_array().unwrap();
    assert_eq!(frames.len(), 5);
    assert_eq!(
        frames[0],
        json!({"functionName": "pay", "url": "https://shop.test/app.js", "lineNumber": 9, "columnNumber": 36})
    );
    assert_eq!(frames[1]["functionName"], "Object.checkout");
    assert_eq!(frames[1]["lineNumber"], 19);
    assert_eq!(frames[2]["functionName"], "Cart");
    assert_eq!(frames[2]["url"], "https://shop.test/cart.js");
    assert_eq!(
        frames[3],
        json!({"functionName": "", "url": "https://shop.test/index.html", "lineNumber": 11, "columnNumber": 2})
    );
    assert_eq!(frames[4]["functionName"], "eval");
    assert_eq!(frames[4]["url"], "");
    // The report built from it is an unhandled rejection with its frames.
    let report = exception_from_cdp(
        &details,
        ExceptionKind::UnhandledRejection,
        &SecretValues::default(),
    );
    assert_eq!(report.frames.len(), 5);
    assert_eq!(report.frames[0].line, 10);
    assert_eq!(report.frames[0].column, 37);
}

#[test]
fn e01_rejection_without_stack_keeps_the_reason() {
    let details = rejection_details("plain reason");
    assert_eq!(details["exception"]["description"], "plain reason");
    assert!(
        details["stackTrace"]["callFrames"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let frames = rejection_details(&format!(
        "Error: big{}",
        "\n    at f (https://a.test/x.js:1:1)".repeat(80)
    ));
    assert_eq!(
        frames["stackTrace"]["callFrames"].as_array().unwrap().len(),
        MAX_STACK_FRAMES
    );
}
