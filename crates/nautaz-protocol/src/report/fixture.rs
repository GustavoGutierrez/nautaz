//! Test fixtures shared by the report tests (a small timeline with every kind of row).

use super::super::*;
use serde_json::{Value, json};

pub(crate) const START_MS: u64 = 1_796_724_903_000;

pub(crate) fn timeline() -> Value {
    json!({
        "schema": EVIDENCE_SCHEMA,
        "schemaVersion": 1,
        "session": "11111111-2222-3333-4444-555555555555",
        "space": "s1",
        "active": false,
        "startedAt": START_MS,
        "stoppedAt": START_MS + 9_000,
        "truncated": true,
        "config": {"captureFrames": true, "captureSnapshots": true},
        "counts": {"entries": 9, "droppedEntries": 0, "frames": 2, "frameBytes": 300,
                   "droppedFrames": 1, "frameDropReasons": {"NO_FRAME": 1}, "missedEvents": 0,
                   "snapshots": 1, "droppedSnapshots": 1},
        "entries": [
            {"seq": 1, "tMs": 10, "atMs": START_MS + 10, "kind": "command", "op": "navigate",
             "args": {"url": "http://127.0.0.1:8080/login?token=[redacted]"}, "ok": true, "code": "OK",
             "durationMs": 400, "effects": true, "navigationId": 1, "frame": "frames/000001.png",
             "snapshot": {"url": "http://127.0.0.1:8080/login?token=[redacted]", "title": "Sign in",
               "text": "Sign in\n<img src=x onerror=alert(1)>\nPassword: [redacted]",
               "ax": [{"ref": "r1", "role": "textbox", "name": "Email"},
                      {"ref": "r2", "role": "button", "name": "Sign in", "states": {"disabled": true}}]}},
            {"seq": 2, "tMs": 420, "atMs": START_MS + 420, "kind": "navigation", "navigationId": 1,
             "data": {"type": "finish", "navigationId": 1, "url": "http://127.0.0.1:8080/login"}},
            {"seq": 3, "tMs": 500, "atMs": START_MS + 500, "kind": "command", "op": "fill",
             "args": {"ref": "r3"}, "ok": true, "code": "OK", "durationMs": 60, "effects": true,
             "navigationId": 1},
            {"seq": 4, "tMs": 600, "atMs": START_MS + 600, "kind": "command", "op": "upload",
             "args": {"files": ["contrato-secreto.pdf"]}, "ok": true, "code": "OK", "durationMs": 5,
             "effects": true, "navigationId": 1, "snapshot": {"dropped": "maxSnapshotBytes"}},
            {"seq": 5, "tMs": 700, "atMs": 0, "kind": "console", "data": {"level": "error",
             "message": "Uncaught <b>TypeError</b>: x is undefined", "source": "http://127.0.0.1:8080/app.js?key=abc",
             "line": 12, "monotonicMs": 99, "truncated": false,
             "stack": {"kind": "exception", "message": "TypeError: x is undefined", "frames": [
               {"url": "http://127.0.0.1:8080/app.js", "line": 1, "column": 812, "function": "t",
                "original": {"source": "src/cart/total.ts", "line": 42, "column": 9, "name": "cartTotal",
                  "snippet": {"startLine": 41, "highlight": 42,
                    "lines": ["const items = cart.items;", "return x.price * items.length; // PRIVATE-SOURCE", "}"]}}},
               {"url": "http://127.0.0.1:8080/vendor.js", "line": 3, "column": 5, "function": "",
                "unresolved": "notFound"}]}}},
            {"seq": 6, "tMs": 800, "atMs": START_MS + 800, "kind": "command", "op": "expect",
             "args": {"assert": {"kind": "screenshot", "baseline": "home"}}, "ok": false,
             "code": "EXPECT_FAILED", "durationMs": 900, "effects": false, "navigationId": 1,
             "data": {"assertion": {"passed": false, "kind": "screenshot", "not": false,
               "expected": {"baseline": "home", "baselinePath": "/home/u/.local/share/nautaz/baselines/home.png"},
               "actual": {"diffPixels": 1200, "diffRatio": 0.012,
                 "actualPath": "/home/u/.local/share/nautaz/screenshots/diffs/x-actual.png",
                 "diffPath": "/home/u/.local/share/nautaz/screenshots/diffs/x-diff.png"},
               "reason": "pixels differ"}}},
            {"seq": 7, "tMs": 1_800, "atMs": START_MS + 1_800, "kind": "command", "op": "audit",
             "args": {}, "ok": true, "code": "OK", "durationMs": 120, "effects": false, "navigationId": 1,
             "data": {"summary": {"pass": 3, "fail": 1, "review": 1, "unsupported": 0, "total": 5},
               "viewport": {"width": 1280, "height": 800, "dpr": 1.0, "touch": false},
               "findingsOmitted": 2,
               "findings": [
                 {"findingId": "f1", "fingerprint": "aa", "ruleId": "img.alt", "spaceId": "s1",
                  "viewport": {"width": 1280, "height": 800, "dpr": 1.0, "touch": false},
                  "status": "fail", "severity": "serious",
                  "locator": {"selector": "img.hero", "verified": true, "frame": "iframe#a"},
                  "summary": "Image without alt", "reason": "no alt attribute",
                  "observed": {}, "expected": {}, "coverage": "full"},
                 {"findingId": "f2", "fingerprint": "bb", "ruleId": "contrast.text", "spaceId": "s1",
                  "viewport": {"width": 1280, "height": 800, "dpr": 1.0, "touch": false},
                  "status": "review", "severity": "serious",
                  "locator": {"role": "button", "name": "Entrar"},
                  "summary": "Text over an image", "reason": "background image",
                  "observed": {}, "expected": {}, "coverage": "partial"}
               ]}},
            {"seq": 8, "tMs": 2_000, "atMs": START_MS + 2_000, "kind": "command", "op": "click",
             "args": {"x": 10, "y": 20}, "ok": false, "code": "TARGET_OBSCURED", "durationMs": 30,
             "effects": true, "navigationId": 2, "frame": "../../etc/passwd"},
            {"seq": 9, "tMs": 2_100, "atMs": START_MS + 2_100, "kind": "fileChooser",
             "data": {"files": ["contrato-secreto.pdf"], "result": "accepted"}},
            {"seq": 10, "tMs": 2_200, "atMs": START_MS + 2_200, "kind": "command", "op": "insights",
             "args": {"save": "before"}, "ok": true, "code": "OK", "durationMs": 40, "effects": false,
             "navigationId": 2,
             "data": {"traced": false, "findingsOmitted": 0,
               "attribution": {
                 "lcp": {"available": true, "lcpMs": 2610.0, "kind": "image", "cached": false,
                   "element": {"ref": "r5", "role": "img", "name": "Hero", "selector": "img.hero"},
                   "url": "http://127.0.0.1:8080/hero.jpg",
                   "phases": {"ttfbMs": 300.0, "loadDelayMs": 110.0, "loadTimeMs": 1800.0, "renderDelayMs": 400.0},
                   "dominantPhase": "loadTime"},
                 "cls": {"available": true, "value": 0.21, "shiftCount": 2, "unattributed": 0.0,
                   "elements": [{"element": {"selector": "div.promo"}, "score": 0.21, "shifts": 2}]},
                 "inp": {"available": false, "reason": "no interaction"}},
               "findings": [
                 {"id": "lcpBreakdown:0123456789ab", "rule": "lcpBreakdown", "metric": "lcp",
                  "element": {"selector": "img.hero"},
                  "evidence": {"lcpMs": 2610, "dominantPhase": "loadTime", "loadTimeMs": 1800},
                  "estimatedSavingsMs": 1200.0,
                  "hint": "The LCP resource takes long to download: serve a smaller or better compressed image (responsive sizes, AVIF/WebP) from a closer origin."},
                 {"id": "imageDelivery:ba9876543210", "rule": "imageDelivery", "metric": "lcp",
                  "element": {"role": "img", "name": "Hero"},
                  "evidence": {"natural": [3000, 2000], "displayed": [600, 400]},
                  "estimatedSavingsBytes": 412000,
                  "hint": "The image is larger than its box: serve a size close to the displayed one (srcset/sizes) in a modern format."}]}},
            {"seq": 11, "tMs": 2_300, "atMs": START_MS + 2_300, "kind": "handoff",
             "data": {"id": 1, "state": "returned", "reason": "Solve the CAPTCHA and press «Devolver al agente»",
               "requestedBy": {"client": "claude-code", "via": "mcp"}, "requestedAt": START_MS + 2_250,
               "returnedBy": {"client": "user", "via": "ui"}, "endedAt": START_MS + 2_300,
               "durationMs": 42_000, "allowHeadless": false, "timestampMs": START_MS + 2_300}}
        ]
    })
}

pub(crate) fn attachments() -> Vec<ReportAttachment> {
    vec![
        ReportAttachment::found("frame-000001", "frame", 1, "image/png", 100, "f1hash"),
        ReportAttachment::found("baseline-000006", "baseline", 6, "image/png", 120, "b6hash"),
        ReportAttachment::found("actual-000006", "actual", 6, "image/png", 110, "a6hash"),
        ReportAttachment::missing("diff-000006", "diff", 6, "image/png"),
    ]
}

pub(crate) fn inputs() -> ReportInputs {
    ReportInputs {
        timeline: timeline(),
        environment: json!({
            "product": {"name": "Nautaz Browser", "version": "0.7.0"},
            "engine": {"name": "cef", "cef": "154.5.0", "chromium": "154.0.8037.98"},
            "os": {"platform": "linux", "arch": "x86_64", "release": "6.8.0"}
        }),
        conditions: json!({
            "viewport": {"width": 1280, "height": 800, "dpr": 1.0},
            "emulation": {"timezone": "Europe/Madrid", "acceptLanguage": "es-ES"},
            "network": null,
            "cpuThrottling": null
        }),
        network: Some(json!({
            "summary": {"total": 4, "errors": 1, "byStatus": {"2xx": 2, "4xx": 1, "unknown": 1},
                        "byType": {"document": 1, "script": 2, "image": 1}, "receivedBytes": 2048},
            "records": [
                {"id": 1, "url": "http://127.0.0.1:8080/login", "method": "GET", "resourceType": "document",
                 "status": 200, "error": null, "startedAtMs": START_MS + 20, "durationMs": 30},
                {"id": 2, "url": "http://127.0.0.1:8080/missing.js", "method": "GET", "resourceType": "script",
                 "status": 404, "error": null, "startedAtMs": START_MS + 40, "durationMs": 5},
                {"id": 3, "url": "http://127.0.0.1:9/down.png", "method": "GET", "resourceType": "image",
                 "status": null, "error": "ERR_CONNECTION_REFUSED", "startedAtMs": START_MS + 41, "durationMs": 1}
            ],
            "nextCursor": null
        })),
        gherkin: None,
        attachments: attachments(),
    }
}
