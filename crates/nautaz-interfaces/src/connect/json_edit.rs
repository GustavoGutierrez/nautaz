//! Spec 042 C02: textual edit of one member of `mcpServers` in a JSON config file.
//!
//! Only the edited member changes; every other byte of the file stays as it was. The
//! result is parsed again and must equal the original document with exactly that change,
//! otherwise nothing is returned (and nothing is written). Comments are not JSON: such a
//! file is invalid and is never touched.

use serde_json::Value;

/// Container of the MCP servers in Claude Code and Cursor files.
pub const SERVERS_KEY: &str = "mcpServers";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditError {
    /// Not a JSON object, malformed, or an ambiguous structure (`CONFIG_INVALID`).
    Invalid(String),
    /// The spliced text did not parse to the expected document (never written).
    Mismatch,
}

/// The current value of `mcpServers.<name>`; `None` for an empty file or a missing member.
pub fn read_member(text: &str, name: &str) -> Result<Option<Value>, EditError> {
    let Some(document) = parse_document(text)? else {
        return Ok(None);
    };
    let servers = match document.get(SERVERS_KEY) {
        None => return Ok(None),
        Some(servers) => servers,
    };
    let servers = servers
        .as_object()
        .ok_or_else(|| EditError::Invalid(format!("{SERVERS_KEY} is not a JSON object")))?;
    // Structural checks (duplicates) are shared with the editors.
    let _ = locate(text, name)?;
    Ok(servers.get(name).cloned())
}

/// How many members of `mcpServers` other than `name` the document has (`0` for an empty
/// file or no `mcpServers`). Only the count: the window never shows their contents
/// (other servers' entries often carry tokens). `None` when the text is not valid JSON.
pub fn count_others(text: &str, name: &str) -> Option<usize> {
    let document = parse_document(text).ok()?;
    let Some(document) = document else {
        return Some(0);
    };
    let servers = match document.get(SERVERS_KEY) {
        None => return Some(0),
        Some(servers) => servers.as_object()?,
    };
    Some(servers.keys().filter(|key| *key != name).count())
}

/// Text with `mcpServers.<name>` set to `entry` (created, replaced or inserted).
pub fn set_member(text: &str, name: &str, entry: &Value) -> Result<String, EditError> {
    let Some(document) = parse_document(text)? else {
        let fresh = serde_json::json!({ SERVERS_KEY: { name: entry } });
        let mut out = render(&fresh, "  ", "", "\n", true);
        out.push('\n');
        return verify(out, fresh);
    };
    let mut expected = document;
    let servers = expected
        .as_object_mut()
        .expect("parse_document returns objects")
        .entry(SERVERS_KEY)
        .or_insert_with(|| Value::Object(Default::default()));
    servers
        .as_object_mut()
        .ok_or_else(|| EditError::Invalid(format!("{SERVERS_KEY} is not a JSON object")))?
        .insert(name.to_string(), entry.clone());

    let style = Style::detect(text);
    let found = locate(text, name)?;
    let out = match found {
        Located::NoServers(root) => insert_member(
            text,
            &root,
            SERVERS_KEY,
            &serde_json::json!({ name: entry }),
            &style,
        ),
        Located::NoEntry(servers) => insert_member(text, &servers, name, entry, &style),
        Located::Entry(servers, index) => {
            let member = &servers.members[index];
            let multiline = servers.is_multiline(text);
            let base = line_indent(text, member.key_start);
            let rendered = render(entry, &style.unit, base, &style.newline, multiline);
            splice(text, member.value_start, member.value_end, &rendered)
        }
    };
    verify(out, expected)
}

/// Text without `mcpServers.<name>`; the same text when there is no such member.
pub fn remove_member(text: &str, name: &str) -> Result<String, EditError> {
    let Some(document) = parse_document(text)? else {
        return Ok(text.to_string());
    };
    let found = locate(text, name)?;
    let Located::Entry(servers, index) = found else {
        if let Some(servers) = document.get(SERVERS_KEY)
            && !servers.is_object()
        {
            return Err(EditError::Invalid(format!(
                "{SERVERS_KEY} is not a JSON object"
            )));
        }
        return Ok(text.to_string());
    };
    let mut expected = document;
    expected[SERVERS_KEY]
        .as_object_mut()
        .expect("located servers is an object")
        .remove(name);
    let members = &servers.members;
    let out = if members.len() == 1 {
        // The only member: the object becomes `{}`.
        splice(text, servers.open + 1, servers.close, "")
    } else if index == 0 {
        // First of several: up to the next key, so its indentation is kept.
        splice(text, members[0].key_start, members[1].key_start, "")
    } else {
        // Otherwise from the end of the previous value (drops the comma before it).
        splice(
            text,
            members[index - 1].value_end,
            members[index].value_end,
            "",
        )
    };
    verify(out, expected)
}

/// `None` for an empty or blank file; an object otherwise.
fn parse_document(text: &str) -> Result<Option<Value>, EditError> {
    if text.trim_matches([' ', '\t', '\n', '\r']).is_empty() {
        return Ok(None);
    }
    let value: Value = serde_json::from_str(text)
        .map_err(|error| EditError::Invalid(format!("not valid JSON: {error}")))?;
    if !value.is_object() {
        return Err(EditError::Invalid(
            "the top level is not a JSON object".into(),
        ));
    }
    Ok(Some(value))
}

fn verify(out: String, expected: Value) -> Result<String, EditError> {
    match serde_json::from_str::<Value>(&out) {
        Ok(value) if value == expected => Ok(out),
        _ => Err(EditError::Mismatch),
    }
}

fn splice(text: &str, start: usize, end: usize, with: &str) -> String {
    let mut out = String::with_capacity(text.len() + with.len());
    out.push_str(&text[..start]);
    out.push_str(with);
    out.push_str(&text[end..]);
    out
}

#[derive(Debug)]
struct Member {
    key: String,
    key_start: usize,
    value_start: usize,
    value_end: usize,
}

#[derive(Debug)]
struct ObjectSpan {
    open: usize,
    close: usize,
    members: Vec<Member>,
}

impl ObjectSpan {
    /// Members on their own lines (a newline before the first key or, when empty, inside).
    fn is_multiline(&self, text: &str) -> bool {
        let end = self
            .members
            .first()
            .map_or(self.close, |member| member.key_start);
        text[self.open..end].contains('\n')
    }

    fn find_unique(&self, key: &str) -> Result<Option<usize>, EditError> {
        let mut found = None;
        for (index, member) in self.members.iter().enumerate() {
            if member.key == key {
                if found.is_some() {
                    return Err(EditError::Invalid(format!("duplicate key {key:?}")));
                }
                found = Some(index);
            }
        }
        Ok(found)
    }
}

enum Located {
    NoServers(ObjectSpan),
    NoEntry(ObjectSpan),
    Entry(ObjectSpan, usize),
}

/// Where `mcpServers.<name>` is in a valid, non-empty object document.
fn locate(text: &str, name: &str) -> Result<Located, EditError> {
    let mut scanner = Scanner::new(text);
    scanner.whitespace();
    let root = scanner.object()?;
    let Some(index) = root.find_unique(SERVERS_KEY)? else {
        return Ok(Located::NoServers(root));
    };
    let member = &root.members[index];
    let mut inner = Scanner::new(text);
    inner.pos = member.value_start;
    if inner.peek() != Some(b'{') {
        return Err(EditError::Invalid(format!(
            "{SERVERS_KEY} is not a JSON object"
        )));
    }
    let servers = inner.object()?;
    Ok(match servers.find_unique(name)? {
        Some(index) => Located::Entry(servers, index),
        None => Located::NoEntry(servers),
    })
}

/// Insert `"key": value` as the last member of `object`.
fn insert_member(
    text: &str,
    object: &ObjectSpan,
    key: &str,
    value: &Value,
    style: &Style,
) -> String {
    let key_json = serde_json::to_string(key).expect("strings serialize");
    let multiline = object.is_multiline(text);
    match object.members.last() {
        Some(last) => {
            let (separator, base) = if multiline {
                let indent = line_indent(text, object.members[0].key_start);
                (format!("{}{indent}", style.newline), indent)
            } else {
                (" ".to_string(), "")
            };
            let rendered = render(value, &style.unit, base, &style.newline, multiline);
            let member = format!(",{separator}{key_json}: {rendered}");
            splice(text, last.value_end, last.value_end, &member)
        }
        None => {
            // Empty object: open it on its own lines, one unit deeper than its line.
            let outer = line_indent(text, object.open);
            let inner = format!("{outer}{}", style.unit);
            let rendered = render(value, &style.unit, &inner, &style.newline, true);
            let nl = &style.newline;
            let body = format!("{{{nl}{inner}{key_json}: {rendered}{nl}{outer}}}");
            splice(text, object.open, object.close + 1, &body)
        }
    }
}

/// Indentation unit and newline of the file.
struct Style {
    unit: String,
    newline: String,
}

impl Style {
    fn detect(text: &str) -> Self {
        let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
        let unit = text
            .split('\n')
            .skip(1)
            .map(|line| {
                let trimmed = line.trim_start_matches([' ', '\t']);
                (&line[..line.len() - trimmed.len()], trimmed)
            })
            .find(|(indent, rest)| !indent.is_empty() && !rest.trim().is_empty())
            .map(|(indent, _)| indent.to_string())
            .unwrap_or_else(|| "  ".to_string());
        Self {
            unit,
            newline: newline.to_string(),
        }
    }
}

/// Leading spaces/tabs of the line that contains `pos`.
fn line_indent(text: &str, pos: usize) -> &str {
    let start = text[..pos].rfind('\n').map_or(0, |index| index + 1);
    let line = &text[start..];
    let trimmed = line.trim_start_matches([' ', '\t']);
    &line[..line.len() - trimmed.len()]
}

/// Pretty JSON with `unit` per level, continuation lines prefixed by `base`; compact JSON
/// when the surrounding object is on one line.
fn render(value: &Value, unit: &str, base: &str, newline: &str, pretty: bool) -> String {
    if !pretty {
        return serde_json::to_string(value).expect("values serialize");
    }
    use serde::Serialize;
    let mut out = Vec::new();
    let formatter = serde_json::ser::PrettyFormatter::with_indent(unit.as_bytes());
    let mut serializer = serde_json::Serializer::with_formatter(&mut out, formatter);
    value.serialize(&mut serializer).expect("values serialize");
    let pretty = String::from_utf8(out).expect("serde_json writes UTF-8");
    // JSON strings never contain a raw newline, so splitting lines is safe.
    pretty.replace('\n', &format!("{newline}{base}"))
}

/// Byte scanner over a document that `serde_json` already accepted.
struct Scanner<'a> {
    text: &'a str,
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Scanner<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            text,
            bytes: text.as_bytes(),
            pos: 0,
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn whitespace(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.pos += 1;
        }
    }

    fn malformed(&self) -> EditError {
        EditError::Invalid(format!("unexpected structure at byte {}", self.pos))
    }

    fn expect(&mut self, byte: u8) -> Result<(), EditError> {
        if self.peek() == Some(byte) {
            self.pos += 1;
            Ok(())
        } else {
            Err(self.malformed())
        }
    }

    /// At `"`: moves past the closing quote.
    fn string(&mut self) -> Result<(), EditError> {
        self.expect(b'"')?;
        loop {
            match self.peek() {
                None => return Err(self.malformed()),
                Some(b'\\') => self.pos += 2,
                Some(b'"') => {
                    self.pos += 1;
                    return Ok(());
                }
                Some(_) => self.pos += 1,
            }
        }
    }

    fn value(&mut self) -> Result<(), EditError> {
        match self.peek() {
            Some(b'{') => self.object().map(|_| ()),
            Some(b'[') => {
                self.pos += 1;
                self.whitespace();
                if self.peek() == Some(b']') {
                    self.pos += 1;
                    return Ok(());
                }
                loop {
                    self.whitespace();
                    self.value()?;
                    self.whitespace();
                    match self.peek() {
                        Some(b',') => self.pos += 1,
                        Some(b']') => {
                            self.pos += 1;
                            return Ok(());
                        }
                        _ => return Err(self.malformed()),
                    }
                }
            }
            Some(b'"') => self.string(),
            Some(_) => {
                let start = self.pos;
                while let Some(byte) = self.peek() {
                    if matches!(byte, b',' | b'}' | b']' | b' ' | b'\t' | b'\n' | b'\r') {
                        break;
                    }
                    self.pos += 1;
                }
                if self.pos == start {
                    Err(self.malformed())
                } else {
                    Ok(())
                }
            }
            None => Err(self.malformed()),
        }
    }

    /// At `{`: the object's span and members, moving past `}`.
    fn object(&mut self) -> Result<ObjectSpan, EditError> {
        let open = self.pos;
        self.expect(b'{')?;
        let mut members = Vec::new();
        self.whitespace();
        if self.peek() == Some(b'}') {
            let close = self.pos;
            self.pos += 1;
            return Ok(ObjectSpan {
                open,
                close,
                members,
            });
        }
        loop {
            self.whitespace();
            let key_start = self.pos;
            self.string()?;
            let key: String = serde_json::from_str(&self.text[key_start..self.pos])
                .map_err(|_| self.malformed())?;
            self.whitespace();
            self.expect(b':')?;
            self.whitespace();
            let value_start = self.pos;
            self.value()?;
            members.push(Member {
                key,
                key_start,
                value_start,
                value_end: self.pos,
            });
            self.whitespace();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    let close = self.pos;
                    self.pos += 1;
                    return Ok(ObjectSpan {
                        open,
                        close,
                        members,
                    });
                }
                _ => return Err(self.malformed()),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn entry() -> Value {
        json!({"command": "/opt/My Apps/nautaz", "args": ["mcp"]})
    }

    fn parsed(text: &str) -> Value {
        serde_json::from_str(text).unwrap()
    }

    #[test]
    fn s042_c01_other_servers_are_only_counted() {
        assert_eq!(count_others("", "nautaz"), Some(0));
        assert_eq!(count_others("{}", "nautaz"), Some(0));
        assert_eq!(
            count_others(
                r#"{"mcpServers": {"nautaz": {}, "github": {"env": {"T": "secret"}}, "fs": {}}}"#,
                "nautaz"
            ),
            Some(2)
        );
        assert_eq!(
            count_others(r#"{"mcpServers": {"github": {}}}"#, "nautaz"),
            Some(1)
        );
        assert_eq!(count_others("{not json", "nautaz"), None);
        assert_eq!(count_others(r#"{"mcpServers": []}"#, "nautaz"), None);
    }

    #[test]
    fn s042_c02_empty_or_blank_file_gets_a_fresh_document() {
        let expected = "{\n  \"mcpServers\": {\n    \"nautaz\": {\n      \"args\": [\n        \"mcp\"\n      ],\n      \"command\": \"/opt/My Apps/nautaz\"\n    }\n  }\n}\n";
        assert_eq!(set_member("", "nautaz", &entry()).unwrap(), expected);
        assert_eq!(set_member(" \n\t", "nautaz", &entry()).unwrap(), expected);
        assert_eq!(read_member("", "nautaz").unwrap(), None);
        assert_eq!(read_member("  \n", "nautaz").unwrap(), None);
    }

    #[test]
    fn s042_c02_insert_into_existing_servers_keeps_other_bytes() {
        let original = "{\n    \"theme\": \"dark\",\n    \"mcpServers\": {\n        \"other\": {\"command\": \"x\", \"args\": [\"--token\", \"s3cr{e}t\\\"\"]}\n    },\n    \"z\": [1, 2]\n}";
        let edited = set_member(original, "nautaz", &entry()).unwrap();
        let mut expected = parsed(original);
        expected["mcpServers"]["nautaz"] = entry();
        assert_eq!(parsed(&edited), expected);
        // Prefix up to the end of the sibling value and the tail are byte-identical.
        let sibling_end = original.find("]}").unwrap() + 2;
        assert!(edited.starts_with(&original[..sibling_end]));
        let tail = &original[sibling_end..];
        assert!(edited.ends_with(tail));
        // Four-space indentation detected from the siblings.
        assert!(
            edited.contains("\n        \"nautaz\": {\n            \"args\""),
            "{edited}"
        );
        assert!(!edited.ends_with('\n'), "no trailing newline was added");
    }

    #[test]
    fn s042_c02_missing_servers_object_is_added_to_the_root() {
        let original = "{\n  \"a\": 1\n}\n";
        let edited = set_member(original, "nautaz", &entry()).unwrap();
        let mut expected = parsed(original);
        expected["mcpServers"] = json!({"nautaz": entry()});
        assert_eq!(parsed(&edited), expected);
        assert!(edited.starts_with("{\n  \"a\": 1,\n  \"mcpServers\": {\n    \"nautaz\": {"));
        assert!(edited.ends_with("\n}\n"));
    }

    #[test]
    fn s042_c02_empty_objects_get_indented_members() {
        let edited = set_member("{}", "nautaz", &entry()).unwrap();
        assert_eq!(parsed(&edited), json!({"mcpServers": {"nautaz": entry()}}));
        let original = "{\n  \"mcpServers\": {}\n}\n";
        let edited = set_member(original, "nautaz", &entry()).unwrap();
        assert_eq!(parsed(&edited), json!({"mcpServers": {"nautaz": entry()}}));
        assert!(
            edited.starts_with("{\n  \"mcpServers\": {\n    \"nautaz\": {\n      \"args\""),
            "{edited}"
        );
        assert!(edited.ends_with("\n  }\n}\n"));
    }

    #[test]
    fn s042_c02_replace_changes_only_the_member_value() {
        let original = "{\"mcpServers\": {\n\t\"a\": {},\n\t\"nautaz\": {\"command\": \"old\"},\n\t\"b\": {\"command\": \"y\"}\n}}";
        let edited = set_member(original, "nautaz", &entry()).unwrap();
        let mut expected = parsed(original);
        expected["mcpServers"]["nautaz"] = entry();
        assert_eq!(parsed(&edited), expected);
        let value_start = original.find("{\"command\": \"old\"}").unwrap();
        assert!(edited.starts_with(&original[..value_start]));
        let value_end = value_start + "{\"command\": \"old\"}".len();
        assert!(edited.ends_with(&original[value_end..]));
        // Tabs detected as the indentation unit.
        assert!(edited.contains("\n\t\t\"args\": ["), "{edited}");
    }

    #[test]
    fn s042_c02_compact_documents_stay_compact() {
        let original = r#"{"mcpServers":{"a":{"command":"x"}}}"#;
        let edited = set_member(original, "nautaz", &entry()).unwrap();
        assert!(!edited.contains('\n'), "{edited}");
        let mut expected = parsed(original);
        expected["mcpServers"]["nautaz"] = entry();
        assert_eq!(parsed(&edited), expected);
        assert!(edited.starts_with(r#"{"mcpServers":{"a":{"command":"x"}"#));
    }

    #[test]
    fn s042_c02_crlf_files_keep_crlf() {
        let original = "{\r\n  \"mcpServers\": {\r\n    \"a\": {}\r\n  }\r\n}\r\n";
        let edited = set_member(original, "nautaz", &entry()).unwrap();
        assert!(!edited.replace("\r\n", "").contains('\n'), "{edited:?}");
        let mut expected = parsed(original);
        expected["mcpServers"]["nautaz"] = entry();
        assert_eq!(parsed(&edited), expected);
    }

    #[test]
    fn s042_c02_escaped_key_is_the_same_member() {
        let original = r#"{"mcpServers": {"nautaz": {"command": "old"}}}"#;
        assert_eq!(
            read_member(original, "nautaz").unwrap(),
            Some(json!({"command": "old"}))
        );
        let edited = set_member(original, "nautaz", &entry()).unwrap();
        assert_eq!(parsed(&edited), json!({"mcpServers": {"nautaz": entry()}}));
    }

    #[test]
    fn s042_c02_remove_first_middle_last_and_only() {
        let original = "{\n  \"mcpServers\": {\n    \"nautaz\": {\"command\": \"n\"},\n    \"a\": {\"command\": \"a\"},\n    \"b\": {\"command\": \"b\"}\n  }\n}\n";
        let edited = remove_member(original, "nautaz").unwrap();
        assert_eq!(
            edited,
            "{\n  \"mcpServers\": {\n    \"a\": {\"command\": \"a\"},\n    \"b\": {\"command\": \"b\"}\n  }\n}\n"
        );
        let middle = "{\n  \"mcpServers\": {\n    \"a\": {\"command\": \"a\"},\n    \"nautaz\": {\"command\": \"n\"},\n    \"b\": {\"command\": \"b\"}\n  }\n}\n";
        assert_eq!(
            remove_member(middle, "nautaz").unwrap(),
            "{\n  \"mcpServers\": {\n    \"a\": {\"command\": \"a\"},\n    \"b\": {\"command\": \"b\"}\n  }\n}\n"
        );
        let last = "{\"mcpServers\": {\"a\": 1, \"nautaz\": 2}, \"k\": true}";
        assert_eq!(
            remove_member(last, "nautaz").unwrap(),
            "{\"mcpServers\": {\"a\": 1}, \"k\": true}"
        );
        let only = "{\n  \"mcpServers\": {\n    \"nautaz\": {}\n  }\n}\n";
        assert_eq!(
            remove_member(only, "nautaz").unwrap(),
            "{\n  \"mcpServers\": {}\n}\n"
        );
        // Nothing to remove: the same text.
        assert_eq!(
            remove_member(last.replace("nautaz", "x").as_str(), "nautaz").unwrap(),
            last.replace("nautaz", "x")
        );
        assert_eq!(remove_member("", "nautaz").unwrap(), "");
    }

    #[test]
    fn s042_c02_invalid_documents_are_refused() {
        for text in [
            "{\"mcpServers\": {}",
            "// comment\n{}",
            "{\"a\": 1, /* x */ \"b\": 2}",
            "[1, 2]",
            "\"text\"",
            "{\"mcpServers\": []}",
            "{\"mcpServers\": null}",
            "{\"mcpServers\": {\"nautaz\": 1, \"nautaz\": 2}}",
            "{\"mcpServers\": {}, \"mcpServers\": {}}",
            "\u{feff}{}",
        ] {
            assert!(
                matches!(
                    set_member(text, "nautaz", &entry()),
                    Err(EditError::Invalid(_))
                ),
                "{text:?}"
            );
            assert!(
                matches!(remove_member(text, "nautaz"), Err(EditError::Invalid(_))),
                "{text:?}"
            );
            assert!(
                matches!(read_member(text, "nautaz"), Err(EditError::Invalid(_))),
                "{text:?}"
            );
        }
    }

    #[test]
    fn s042_c02_strings_with_structure_characters_do_not_confuse_the_scanner() {
        let original = "{\"x\": \"}{,\\\"[]\", \"mcpServers\": {\"y\": \"\\\\\"}, \"w\": [\"{\", {\"nautaz\": 1}]}";
        let edited = set_member(original, "nautaz", &entry()).unwrap();
        let mut expected = parsed(original);
        expected["mcpServers"]["nautaz"] = entry();
        assert_eq!(parsed(&edited), expected);
        assert_eq!(read_member(original, "nautaz").unwrap(), None);
    }

    #[test]
    fn s042_c02_second_set_is_byte_identical() {
        let once = set_member("{\n  \"a\": 1\n}\n", "nautaz", &entry()).unwrap();
        let twice = set_member(&once, "nautaz", &entry()).unwrap();
        assert_eq!(once, twice);
        let removed = remove_member(&once, "nautaz").unwrap();
        assert_eq!(parsed(&removed), json!({"a": 1, "mcpServers": {}}));
    }
}
