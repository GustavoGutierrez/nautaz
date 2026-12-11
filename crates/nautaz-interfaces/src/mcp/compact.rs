//! Spec 021: compact MCP views of large daemon results and inline screenshots.
//!
//! The daemon result stays the source of truth; these views only drop what an agent does
//! not need to act (informative CSS paths, default flags, empty buffers) so fewer tokens
//! reach the model. `detail:"full"` on the tool call returns the daemon JSON unchanged.

use serde_json::{Map, Value};

/// Largest PNG attached as MCP `image` content (`inline:true`); bigger captures keep the
/// path only and say why in `inlineSkipped`.
pub const INLINE_IMAGE_MAX_BYTES: u64 = 2 * 1024 * 1024;
/// Container nodes repeat the text of their descendants; their name is cut to this many
/// characters in the compact snapshot (the children keep the full text).
pub const CONTAINER_NAME_CHARS: usize = 80;
/// Spec 030 R2: roles whose `editable:true` goes without saying in an action row.
const TEXT_ENTRY_ROLES: [&str; 3] = ["textbox", "searchbox", "spinbutton"];

/// How the MCP layer shapes one daemon result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    /// Daemon JSON unchanged.
    Raw,
    /// Compact snapshot nodes (`observe` `snapshot`).
    Snapshot,
    /// Status without null/empty fields (`status`-backed actions).
    Status,
    /// Spec 024: `find` matches without default flags.
    Find,
    /// Screenshot; `inline` attaches the PNG as `image` content.
    Screenshot { inline: bool },
    /// Spec 051 (E01–E03): console records; a stack keeps the source snippet of its
    /// first resolved frame only (where it threw), the other frames their positions.
    Console,
    /// Spec 051 (D4/H04): a `heap` answer reduced to the summary and the file path.
    Heap,
}

/// Compact view of a `snapshot` result.
///
/// Per node: `ref`, `role`, `name`, `depth`, `rect` as `[x, y, width, height]`; `tag` only
/// without a specific role; flags only when they differ from the default (`editable:true`,
/// `visible:false`, `true` markers); every other field (value, frame ids…) as is. The
/// informative CSS `path` and `childCount` go. Paging metadata stays; `hint` says how to
/// continue when the result is truncated.
///
/// Spec 030 R2: an `interactiveOnly` result is a flat action list, so its nodes are rows:
/// `ref`, `role`, `name`, `states`, `value` and the exception flags, without `depth`,
/// `rect` or an `editable:true` implied by a text-entry role (`detail:"full"` and `find`
/// still give the geometry).
pub fn compact_snapshot(value: Value) -> Value {
    let Value::Object(mut snapshot) = value else {
        return value;
    };
    let rows = snapshot.get("interactiveOnly").and_then(Value::as_bool) == Some(true);
    let shape = |node: Value| {
        let node = compact_node(node);
        if rows { action_row(node) } else { node }
    };
    if let Some(Value::Array(nodes)) = snapshot.remove("nodes") {
        let nodes = nodes.into_iter().map(shape).collect();
        snapshot.insert("nodes".into(), Value::Array(nodes));
    }
    // Spec 024: a delta carries added nodes (compacted like any node) and changed fields.
    if let Some(Value::Object(delta)) = snapshot.get_mut("delta") {
        if let Some(Value::Array(added)) = delta.remove("added") {
            let added = added.into_iter().map(shape).collect();
            delta.insert("added".into(), Value::Array(added));
        }
        if let Some(Value::Array(changed)) = delta.get_mut("changed") {
            for entry in changed.iter_mut() {
                if rows {
                    if let Some(entry) = entry.as_object_mut() {
                        entry.remove("rect");
                    }
                } else if let Some(rect) = entry.get_mut("rect") {
                    *rect = compact_rect(rect.take());
                }
            }
        }
    }
    snapshot.retain(|_, value| !value.is_null());
    snapshot.insert("detail".into(), Value::from("compact"));
    if snapshot.get("truncated").and_then(Value::as_bool) == Some(true) {
        let hint = match snapshot.get("nextCursor").and_then(Value::as_u64) {
            Some(cursor) => format!(
                "more nodes: call again with cursor={cursor}, narrow with role/text/scopeRef/interactiveOnly, or use action find"
            ),
            None => "result truncated: narrow with role/text/scopeRef/interactiveOnly, lower maxDepth, or use action find".into(),
        };
        snapshot.insert("hint".into(), Value::from(hint));
    }
    Value::Object(snapshot)
}

/// Spec 030 R2: one compact node as an action row (see [`compact_snapshot`]).
fn action_row(node: Value) -> Value {
    let Value::Object(mut node) = node else {
        return node;
    };
    node.remove("depth");
    node.remove("rect");
    let text_entry = node
        .get("role")
        .and_then(Value::as_str)
        .is_some_and(|role| TEXT_ENTRY_ROLES.contains(&role));
    if text_entry && node.get("editable") == Some(&Value::Bool(true)) {
        node.remove("editable");
    }
    Value::Object(node)
}

fn compact_node(node: Value) -> Value {
    let Value::Object(mut node) = node else {
        return node;
    };
    let children = node
        .remove("childCount")
        .and_then(|value| value.as_u64())
        .unwrap_or(0);
    node.remove("path");
    let mut out = Map::new();
    for key in ["ref", "role"] {
        if let Some(value) = node.remove(key) {
            out.insert(key.into(), value);
        }
    }
    let role = out.get("role").and_then(Value::as_str).unwrap_or("");
    let tag = node.remove("tag");
    if (role.is_empty() || role == "generic")
        && let Some(tag) = tag
    {
        out.insert("tag".into(), tag);
    }
    if let Some(Value::String(name)) = node.remove("name") {
        if children > 0 && name.chars().count() > CONTAINER_NAME_CHARS {
            let cut: String = name.chars().take(CONTAINER_NAME_CHARS).collect();
            out.insert("name".into(), Value::from(format!("{cut}…")));
            node.insert("nameTruncated".into(), Value::Bool(true));
        } else {
            out.insert("name".into(), Value::from(name));
        }
    }
    if let Some(depth) = node.remove("depth") {
        out.insert("depth".into(), depth);
    }
    if let Some(rect) = node.remove("rect") {
        out.insert("rect".into(), compact_rect(rect));
    }
    for (key, value) in node {
        let keep = match (key.as_str(), &value) {
            (_, Value::Null) => false,
            ("visible", Value::Bool(visible)) => !visible,
            (_, Value::Bool(flag)) => *flag,
            _ => true,
        };
        if keep {
            out.insert(key, value);
        }
    }
    Value::Object(out)
}

/// Spec 024: compact view of a `find` result: rects as arrays, `visible:true` and
/// `inViewport:true` dropped (only exceptions are said).
pub fn compact_find(value: Value) -> Value {
    let Value::Object(mut found) = value else {
        return value;
    };
    if let Some(Value::Array(matches)) = found.remove("matches") {
        let matches = matches
            .into_iter()
            .map(|item| {
                let Value::Object(item) = item else {
                    return item;
                };
                let out: Map<String, Value> = item
                    .into_iter()
                    .filter(|(key, value)| match (key.as_str(), value) {
                        (_, Value::Null) => false,
                        ("visible" | "inViewport", Value::Bool(flag)) => !flag,
                        _ => true,
                    })
                    .map(|(key, value)| {
                        let value = if key == "rect" {
                            compact_rect(value)
                        } else {
                            value
                        };
                        (key, value)
                    })
                    .collect();
                Value::Object(out)
            })
            .collect();
        found.insert("matches".into(), Value::Array(matches));
    }
    found.retain(|_, value| !value.is_null());
    found.insert("detail".into(), Value::from("compact"));
    Value::Object(found)
}

/// `{x, y, width, height}` as `[x, y, width, height]`; anything else unchanged.
fn compact_rect(rect: Value) -> Value {
    if !rect.is_object() {
        return rect;
    }
    let field = |key: &str| rect.get(key).cloned().unwrap_or(Value::Null);
    Value::Array(vec![
        field("x"),
        field("y"),
        field("width"),
        field("height"),
    ])
}

/// Compact view of a `status` result: drops `null`, empty arrays and objects, and
/// `…Dropped: 0` counters, recursively. Booleans and other zeros stay.
pub fn compact_status(value: Value) -> Value {
    prune(value).unwrap_or(Value::Object(Map::new()))
}

fn prune(value: Value) -> Option<Value> {
    match value {
        Value::Null => None,
        Value::Array(items) => {
            let items: Vec<Value> = items.into_iter().filter_map(prune).collect();
            (!items.is_empty()).then_some(Value::Array(items))
        }
        Value::Object(object) => {
            let object: Map<String, Value> = object
                .into_iter()
                .filter(|(key, value)| !(key.ends_with("Dropped") && value.as_u64() == Some(0)))
                .filter_map(|(key, value)| prune(value).map(|value| (key, value)))
                .collect();
            (!object.is_empty()).then_some(Value::Object(object))
        }
        other => Some(other),
    }
}

/// MCP `image` content for a screenshot result (`path` to a PNG). Returns `None` and sets
/// `inlineSkipped` on the result when the file is unreadable or too large.
pub fn screenshot_image(result: &mut Value) -> Option<Value> {
    let path = result.get("path").and_then(Value::as_str)?.to_string();
    let skipped = |result: &mut Value, reason: String| {
        if let Some(object) = result.as_object_mut() {
            object.insert("inlineSkipped".into(), Value::from(reason));
        }
    };
    let size = match std::fs::metadata(&path) {
        Ok(metadata) => metadata.len(),
        Err(error) => {
            skipped(result, format!("capture file unreadable: {error}"));
            return None;
        }
    };
    if size > INLINE_IMAGE_MAX_BYTES {
        skipped(
            result,
            format!(
                "capture is {size} bytes (> {INLINE_IMAGE_MAX_BYTES}); read the file at path, or use mode clip/element"
            ),
        );
        return None;
    }
    match std::fs::read(&path) {
        Ok(bytes) => Some(serde_json::json!({
            "type": "image",
            "mimeType": "image/png",
            "data": base64(&bytes)
        })),
        Err(error) => {
            skipped(result, format!("capture file unreadable: {error}"));
            None
        }
    }
}

/// Standard base64 (RFC 4648, with padding).
pub fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        out.push(ALPHABET[(n >> 18) as usize & 63] as char);
        out.push(ALPHABET[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            ALPHABET[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            ALPHABET[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

/// Spec 051: compact view of a `console` result. Every frame keeps its URL, line, column,
/// function and original position; only the first frame with an original snippet keeps
/// it (the line that threw), so a deep stack does not repeat seven lines per frame.
pub fn compact_console(mut value: Value) -> Value {
    let Some(records) = value.get_mut("records").and_then(Value::as_array_mut) else {
        return value;
    };
    for record in records {
        let Some(frames) = record
            .pointer_mut("/stack/frames")
            .and_then(Value::as_array_mut)
        else {
            continue;
        };
        let mut kept = false;
        for frame in frames {
            if let Some(original) = frame.get_mut("original").and_then(Value::as_object_mut)
                && original.contains_key("snippet")
            {
                if kept {
                    original.remove("snippet");
                }
                kept = true;
            }
        }
    }
    value
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn node(reference: &str, role: &str, name: &str, depth: u32, children: u32) -> Value {
        json!({
            "childCount": children, "depth": depth, "editable": false, "name": name,
            "path": "body>header>nav>a:nth-of-type(1)",
            "rect": {"height": 17, "width": 39, "x": 8, "y": 8},
            "ref": reference, "role": role, "tag": "a", "visible": true
        })
    }

    #[test]
    fn s021_r8_compact_snapshot_keeps_what_an_agent_acts_on() {
        let snapshot = json!({
            "count": 2, "total": 194, "truncated": true, "nextCursor": 100, "revision": 0,
            "navigationId": 1, "derivation": "dom-js", "depthTruncated": false,
            "fieldsTruncated": 0, "scope": null,
            "nodes": [
                node("r3", "link", "Home", 2, 0),
                {"childCount": 0, "depth": 1, "editable": true, "name": "Query", "path": "x",
                 "rect": {"height": 20, "width": 100, "x": 1, "y": 2}, "ref": "r9", "role": "",
                 "tag": "input", "visible": false, "value": "abc", "sensitive": false,
                 "frameId": "f1", "crossOrigin": true}
            ]
        });
        let compact = compact_snapshot(snapshot);
        assert_eq!(
            compact["nodes"][0],
            json!({"ref": "r3", "role": "link", "name": "Home", "depth": 2, "rect": [8, 8, 39, 17]})
        );
        // Non-default flags and values survive; the tag stays when there is no role.
        assert_eq!(
            compact["nodes"][1],
            json!({"ref": "r9", "role": "", "tag": "input", "name": "Query", "depth": 1,
                   "rect": [1, 2, 100, 20], "editable": true, "visible": false, "value": "abc",
                   "frameId": "f1", "crossOrigin": true})
        );
        // Paging metadata stays, null scope goes, and a continuation hint is added.
        assert_eq!(compact["truncated"], true);
        assert_eq!(compact["nextCursor"], 100);
        assert_eq!(compact["revision"], 0);
        assert_eq!(compact["navigationId"], 1);
        assert_eq!(compact["detail"], "compact");
        assert!(compact.get("scope").is_none());
        let hint = compact["hint"].as_str().unwrap();
        assert!(hint.contains("cursor=100"), "{hint}");
    }

    #[test]
    fn s021_r8_compact_snapshot_cuts_container_names_not_leaf_names() {
        let long = "word ".repeat(40);
        let snapshot = json!({"count": 2, "truncated": false, "nextCursor": null, "nodes": [
            node("r1", "main", long.trim(), 0, 4),
            node("r2", "paragraph", long.trim(), 1, 0)
        ]});
        let compact = compact_snapshot(snapshot);
        let container = compact["nodes"][0]["name"].as_str().unwrap();
        assert_eq!(container.chars().count(), CONTAINER_NAME_CHARS + 1);
        assert!(container.ends_with('…'));
        assert_eq!(compact["nodes"][0]["nameTruncated"], true);
        assert_eq!(compact["nodes"][1]["name"], long.trim());
        assert!(compact["nodes"][1].get("nameTruncated").is_none());
        assert!(compact.get("hint").is_none());
        assert!(compact.get("nextCursor").is_none());
    }

    #[test]
    fn s021_r8_compact_snapshot_is_much_smaller() {
        let nodes: Vec<Value> = (0..100)
            .map(|i| node(&format!("r{i}"), "link", &format!("Item number {i}"), 3, 0))
            .collect();
        let snapshot = json!({"count": 100, "truncated": false, "nodes": nodes});
        let full = serde_json::to_string(&snapshot).unwrap().len();
        let compact = serde_json::to_string(&compact_snapshot(snapshot))
            .unwrap()
            .len();
        assert!(compact * 2 < full, "compact {compact} vs full {full}");
    }

    #[test]
    fn s021_r9_compact_status_drops_null_and_empty_fields() {
        let status = json!({
            "id": "s", "url": "http://a/", "title": "T", "phase": "loaded", "canGoForward": false,
            "cursor": null, "dialog": null, "dialogEvents": [], "dialogEventsDropped": 0,
            "downloadsDropped": 3, "downloadBytesUsed": 0,
            "emulation": {"dpr": null, "timezone": null},
            "layout": {"desktop": false, "reason": "NO_DESKTOP"},
            "navigationEvents": [{"type": "finish", "title": null}]
        });
        assert_eq!(
            compact_status(status),
            json!({
                "id": "s", "url": "http://a/", "title": "T", "phase": "loaded",
                "canGoForward": false, "downloadsDropped": 3, "downloadBytesUsed": 0,
                "layout": {"desktop": false, "reason": "NO_DESKTOP"},
                "navigationEvents": [{"type": "finish"}]
            })
        );
    }

    #[test]
    fn s021_r10_base64_matches_rfc4648_vectors() {
        for (input, expected) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("fooba", "Zm9vYmE="),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(base64(input.as_bytes()), expected);
        }
        assert_eq!(base64(&[0xff, 0xfe, 0x00]), "//4A");
    }

    #[test]
    fn s021_r10_screenshot_image_reads_the_png_or_says_why_not() {
        let dir = std::env::temp_dir().join(format!("nautaz-s021-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("shot.png");
        std::fs::write(&path, b"\x89PNG fake").unwrap();
        let mut result = json!({"path": path, "format": "png", "width": 1, "height": 1});
        let image = screenshot_image(&mut result).unwrap();
        assert_eq!(
            image,
            json!({"type": "image", "mimeType": "image/png", "data": base64(b"\x89PNG fake")})
        );
        assert!(result.get("inlineSkipped").is_none());

        let mut missing = json!({"path": dir.join("nope.png"), "format": "png"});
        assert!(screenshot_image(&mut missing).is_none());
        assert!(
            missing["inlineSkipped"]
                .as_str()
                .unwrap()
                .contains("unreadable")
        );

        let big = dir.join("big.png");
        let file = std::fs::File::create(&big).unwrap();
        file.set_len(INLINE_IMAGE_MAX_BYTES + 1).unwrap();
        let mut large = json!({"path": big, "format": "png"});
        assert!(screenshot_image(&mut large).is_none());
        assert!(large["inlineSkipped"].as_str().unwrap().contains("clip"));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn s024_compact_snapshot_keeps_states_and_points_to_find() {
        let mut ax = node("r9", "checkbox", "Recordarme", 2, 0);
        ax["states"] = json!({"checked": false});
        let snapshot = json!({"derivation": "ax", "snapshotId": "4:7", "count": 1, "total": 300,
                              "truncated": true, "nextCursor": 1, "nodes": [ax]});
        let compact = compact_snapshot(snapshot);
        assert_eq!(compact["nodes"][0]["states"], json!({"checked": false}));
        assert_eq!(compact["snapshotId"], "4:7");
        assert!(compact["hint"].as_str().unwrap().contains("find"));
    }

    #[test]
    fn s024_compact_snapshot_compacts_delta_nodes() {
        let snapshot = json!({
            "derivation": "ax", "snapshotId": "4:8", "since": "4:7", "unchanged": 57,
            "delta": {
                "added": [node("r40", "alert", "Contraseña incorrecta", 4, 0)],
                "removed": ["r11"],
                "changed": [{"ref": "r9", "states": {"checked": true}},
                            {"ref": "r5", "rect": {"x": 1, "y": 2, "width": 3, "height": 4}}]
            }
        });
        let compact = compact_snapshot(snapshot);
        assert_eq!(
            compact["delta"]["added"][0],
            json!({"ref": "r40", "role": "alert", "name": "Contraseña incorrecta", "depth": 4, "rect": [8, 8, 39, 17]})
        );
        assert_eq!(compact["delta"]["removed"], json!(["r11"]));
        assert_eq!(
            compact["delta"]["changed"][0],
            json!({"ref": "r9", "states": {"checked": true}})
        );
        assert_eq!(
            compact["delta"]["changed"][1],
            json!({"ref": "r5", "rect": [1, 2, 3, 4]})
        );
        assert_eq!(compact["unchanged"], 57);
        assert!(compact.get("hint").is_none());
    }

    #[test]
    fn s024_compact_find_drops_defaults() {
        let found = json!({"matches": [
            {"ref": "r11", "role": "button", "name": "Entrar", "rect": {"x": 1, "y": 2, "width": 3, "height": 4},
             "visible": true, "inViewport": true, "states": {"disabled": true}},
            {"ref": "r12", "role": "button", "name": "Entrar", "rect": {"x": 1, "y": 900, "width": 3, "height": 4},
             "visible": true, "inViewport": false}
        ], "total": 2, "truncated": false, "revision": 3, "navigationId": 1, "derivation": "dom-js"});
        let compact = compact_find(found);
        assert_eq!(
            compact["matches"][0],
            json!({"ref": "r11", "role": "button", "name": "Entrar", "rect": [1, 2, 3, 4], "states": {"disabled": true}})
        );
        assert_eq!(compact["matches"][1]["inViewport"], false);
        assert_eq!(compact["total"], 2);
        assert_eq!(compact["detail"], "compact");
    }

    #[test]
    fn s030_r2_interactive_only_compact_rows_are_an_action_list() {
        // `interactiveOnly` is a flat list of controls: `depth` says nothing there, `rect`
        // is not needed to act by ref (scroll-into-view is automatic), and `editable` is
        // implied by a text-entry role. What the model acts on stays: ref, role, name,
        // states, value and every exception flag.
        let mut field = node("r7", "textbox", "Field 1", 2, 0);
        field["editable"] = json!(true);
        let mut select = node("r8", "combobox", "Idioma", 2, 0);
        select["editable"] = json!(true);
        let mut checkbox = node("r9", "checkbox", "Recordarme", 3, 0);
        checkbox["states"] = json!({"checked": false});
        let mut hidden = node("r10", "button", "Oculto", 1, 0);
        hidden["visible"] = json!(false);
        let mut secret = node("r11", "textbox", "Clave", 2, 0);
        secret["value"] = json!("[redacted]");
        let snapshot = json!({"derivation": "ax", "interactiveOnly": true, "snapshotId": "1:2",
                              "count": 5, "total": 5, "truncated": false,
                              "nodes": [field, select, checkbox, hidden, secret]});
        let compact = compact_snapshot(snapshot);
        assert_eq!(
            compact["nodes"],
            json!([
                {"ref": "r7", "role": "textbox", "name": "Field 1"},
                {"ref": "r8", "role": "combobox", "name": "Idioma", "editable": true},
                {"ref": "r9", "role": "checkbox", "name": "Recordarme", "states": {"checked": false}},
                {"ref": "r10", "role": "button", "name": "Oculto", "visible": false},
                {"ref": "r11", "role": "textbox", "name": "Clave", "value": "[redacted]"}
            ])
        );
        assert_eq!(compact["interactiveOnly"], true);
        // Delta nodes of an interactive snapshot are rows too; a changed rect is layout.
        let delta = json!({"derivation": "ax", "interactiveOnly": true, "snapshotId": "1:3",
            "since": "1:2", "unchanged": 4, "delta": {
                "added": [node("r40", "button", "Nuevo", 2, 0)],
                "removed": [], "moved": ["r7"],
                "changed": [{"ref": "r9", "states": {"checked": true},
                             "rect": {"x": 1, "y": 2, "width": 3, "height": 4}}]}});
        let compact = compact_snapshot(delta);
        assert_eq!(
            compact["delta"]["added"],
            json!([{"ref": "r40", "role": "button", "name": "Nuevo"}])
        );
        assert_eq!(
            compact["delta"]["changed"],
            json!([{"ref": "r9", "states": {"checked": true}}])
        );
        // Without `interactiveOnly` nothing changes (depth and rect stay).
        let full = compact_snapshot(json!({"nodes": [node("r3", "link", "Home", 2, 0)]}));
        assert_eq!(full["nodes"][0]["depth"], 2);
        assert_eq!(full["nodes"][0]["rect"], json!([8, 8, 39, 17]));
    }

    #[test]
    fn s030_r2_interactive_rows_are_much_smaller() {
        // A long form: 80 labelled fields. Rows must be well under 60 % of the full
        // compact nodes (the bench measures the real pages).
        let nodes: Vec<Value> = (0..80)
            .map(|index| {
                let mut field = node(
                    &format!("r{}", 7 + 4 * index),
                    "textbox",
                    &format!("Field {index}"),
                    2,
                    0,
                );
                field["editable"] = json!(true);
                field
            })
            .collect();
        let full =
            serde_json::to_string(&compact_snapshot(json!({"nodes": nodes.clone()}))).unwrap();
        let rows = serde_json::to_string(&compact_snapshot(
            json!({"interactiveOnly": true, "nodes": nodes}),
        ))
        .unwrap();
        assert!(
            rows.len() * 100 <= full.len() * 60,
            "{} vs {}",
            rows.len(),
            full.len()
        );
    }
}
