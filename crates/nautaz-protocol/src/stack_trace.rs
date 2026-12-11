//! Spec 051 (E01–E03): JavaScript errors with their stack trace, resolved to the original
//! source through source maps.
//!
//! The engine's renderer forwards uncaught exceptions and unhandled promise rejections as
//! CDP-shaped `exceptionDetails` (no DevTools domain enabled) and they become an [`ExceptionReport`]
//! here: 1-based positions, the first line of the message, URLs and messages redacted like
//! `console` and known secrets scrubbed. Each frame can then be resolved with a source map
//! ([`resolve_stack`]): the map is read only from the same origin as the script, from an
//! inline `data:` URL, or from a local folder the user names (`sourceMaps:{dir}`), and up
//! to [`MAX_SOURCE_MAP_BYTES`]. A code snippet (±3 lines) comes only from the map's
//! `sourcesContent` or from that local folder: Nautaz never downloads a source file.
//!
//! D2: decoding (VLQ, index maps with `sections`, `sourceRoot`) is the `sourcemap` crate
//! (getsentry, BSD-3-Clause), which passes `scripts/audit.sh`; this module owns the rules
//! around it (origin, size, boundaries, redaction).

use super::*;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};

/// Frames kept per stack (DevTools sends up to 200; the rest is counted as truncated).
pub const MAX_STACK_FRAMES: usize = 32;
/// Largest source map read (the file, or the decoded `data:` URL).
pub const MAX_SOURCE_MAP_BYTES: u64 = 32 * 1024 * 1024;
/// Lines of context around the original line (E03).
pub const SNIPPET_CONTEXT_LINES: u32 = 3;
/// Longest snippet line kept.
pub const MAX_SNIPPET_LINE_CHARS: usize = 240;
/// Longest function name kept.
pub const MAX_FUNCTION_NAME_CHARS: usize = 200;
/// Longest exception message kept (first line only).
pub const MAX_EXCEPTION_MESSAGE_CHARS: usize = 1024;

/// What raised the error.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ExceptionKind {
    /// An uncaught exception.
    Exception,
    /// A promise rejected without a handler.
    UnhandledRejection,
}

/// Why a frame has no original position.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MapUnresolved {
    /// The script declares no `sourceMappingURL` (and no local map), or the map is missing.
    NotFound,
    /// The map is larger than [`MAX_SOURCE_MAP_BYTES`].
    TooLarge,
    /// The map is on another origin than the script (and not in the local folder).
    CrossOrigin,
    /// The map does not parse as a source map v3.
    Invalid,
    /// The map has no mapping for this generated position.
    Unmapped,
}
impl MapUnresolved {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NotFound => "notFound",
            Self::TooLarge => "tooLarge",
            Self::CrossOrigin => "crossOrigin",
            Self::Invalid => "invalid",
            Self::Unmapped => "unmapped",
        }
    }
}

/// Lines of the original source around a position (E03).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snippet {
    /// 1-based number of `lines[0]`.
    pub start_line: u32,
    /// 1-based line of the position.
    pub highlight: u32,
    pub lines: Vec<String>,
}

/// A position in the original source (1-based line and column).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OriginalPosition {
    pub source: String,
    pub line: u32,
    pub column: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub snippet: Option<Snippet>,
}

/// One frame of a stack trace (1-based line and column, as DevTools shows them).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StackFrame {
    pub url: String,
    pub line: u32,
    pub column: u32,
    pub function: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub original: Option<OriginalPosition>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unresolved: Option<MapUnresolved>,
}

/// An uncaught exception or unhandled rejection, for `console` and the evidence.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExceptionReport {
    pub kind: ExceptionKind,
    pub message: String,
    pub frames: Vec<StackFrame>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub frames_truncated: bool,
}

fn bounded(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_string()
    } else {
        let mut cut: String = text.chars().take(max).collect();
        cut.push('…');
        cut
    }
}

fn frame_url(url: &str, secrets: &SecretValues) -> String {
    secrets.scrub(&redact_display_url(url))
}

/// Spec 051 (E01): CDP-shaped `exceptionDetails` of an unhandled rejection from the
/// reason's V8 `stack` text (`Error: msg` then `    at fn (url:line:col)` lines), as the
/// renderer reads it without a DevTools session. Frames that cannot be parsed are skipped;
/// a reason that is not an `Error` keeps its text and no frames.
pub fn rejection_details(stack: &str) -> Value {
    let mut message = Vec::new();
    let mut frames = Vec::new();
    for line in stack.lines() {
        let Some(frame) = line.trim_start().strip_prefix("at ") else {
            if frames.is_empty() {
                message.push(line);
            }
            continue;
        };
        if frames.len() < MAX_STACK_FRAMES
            && let Some(frame) = v8_frame(frame)
        {
            frames.push(frame);
        }
    }
    serde_json::json!({
        "text": "Uncaught (in promise)",
        "exception": {"description": message.join("\n")},
        "stackTrace": {"callFrames": frames},
    })
}

/// One `at …` line of a V8 stack: `fn (location)` or a bare location, where location is
/// `url:line:col` (1-based). An `eval` location keeps the function and no URL.
fn v8_frame(text: &str) -> Option<Value> {
    let text = text.trim();
    let (function, location) = match text.find(" (") {
        Some(open) if text.ends_with(')') => (&text[..open], &text[open + 2..text.len() - 1]),
        _ => ("", text),
    };
    let function = function.strip_prefix("async ").unwrap_or(function);
    let function = function.strip_prefix("new ").unwrap_or(function);
    let function = match function.find(" [as ") {
        Some(alias) => &function[..alias],
        None => function,
    };
    if location.starts_with("eval at ") {
        return Some(serde_json::json!({
            "functionName": function, "url": "", "lineNumber": 0, "columnNumber": 0,
        }));
    }
    let mut parts = location.rsplitn(3, ':');
    let column: u32 = parts.next()?.parse().ok()?;
    let line: u32 = parts.next()?.parse().ok()?;
    let url = parts.next()?;
    Some(serde_json::json!({
        "functionName": function,
        "url": url,
        "lineNumber": line.saturating_sub(1),
        "columnNumber": column.saturating_sub(1),
    }))
}

fn cdp_number(value: &Value) -> u32 {
    value.as_u64().unwrap_or(0).min(u32::MAX as u64 - 1) as u32
}

/// E01: an [`ExceptionReport`] from CDP-shaped `exceptionDetails` (as the renderer sends them)
/// (0-based positions there, 1-based here). Without a stack trace, the top-level position
/// is the only frame.
pub fn exception_from_cdp(
    details: &Value,
    kind: ExceptionKind,
    secrets: &SecretValues,
) -> ExceptionReport {
    let exception = &details["exception"];
    let raw = exception["description"]
        .as_str()
        .map(str::to_string)
        .or_else(|| match &exception["value"] {
            Value::Null => None,
            Value::String(text) => Some(text.clone()),
            other => Some(other.to_string()),
        })
        .or_else(|| details["text"].as_str().map(str::to_string))
        .unwrap_or_default();
    let first_line = raw.lines().next().unwrap_or_default();
    let message = bounded(
        &secrets.scrub(&redact_console_message(first_line)),
        MAX_EXCEPTION_MESSAGE_CHARS,
    );
    let call_frames = details["stackTrace"]["callFrames"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let mut frames: Vec<StackFrame> = call_frames
        .iter()
        .take(MAX_STACK_FRAMES)
        .map(|frame| {
            let function = frame["functionName"].as_str().unwrap_or_default();
            StackFrame {
                url: frame_url(frame["url"].as_str().unwrap_or_default(), secrets),
                line: cdp_number(&frame["lineNumber"]) + 1,
                column: cdp_number(&frame["columnNumber"]) + 1,
                function: if function.is_empty() {
                    "(anonymous)".to_string()
                } else {
                    bounded(&secrets.scrub(function), MAX_FUNCTION_NAME_CHARS)
                },
                original: None,
                unresolved: None,
            }
        })
        .collect();
    if frames.is_empty()
        && let Some(url) = details["url"].as_str()
    {
        frames.push(StackFrame {
            url: frame_url(url, secrets),
            line: cdp_number(&details["lineNumber"]) + 1,
            column: cdp_number(&details["columnNumber"]) + 1,
            function: "(anonymous)".to_string(),
            original: None,
            unresolved: None,
        });
    }
    ExceptionReport {
        kind,
        message,
        frames,
        frames_truncated: call_frames.len() > MAX_STACK_FRAMES,
    }
}

/// A decoded source map (index maps are flattened into one map).
pub struct ParsedSourceMap {
    map: sourcemap::SourceMap,
}
impl std::fmt::Debug for ParsedSourceMap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "ParsedSourceMap({} sources, {} tokens)",
            self.map.get_source_count(),
            self.map.get_token_count()
        )
    }
}
impl ParsedSourceMap {
    /// E02: the original position of a generated 1-based line and column. A line without
    /// mappings resolves to `None` (never to a segment of an earlier line); a column after
    /// the last segment of its line takes that segment.
    pub fn resolve(&self, line: u32, column: u32) -> Option<OriginalPosition> {
        if line == 0 || column == 0 {
            return None;
        }
        let token = self.map.lookup_token(line - 1, column - 1)?;
        if token.get_dst_line() != line - 1 || !token.has_source() {
            return None;
        }
        Some(OriginalPosition {
            source: token.get_source()?.to_string(),
            line: token.get_src_line().saturating_add(1),
            column: token.get_src_col().saturating_add(1),
            name: token.get_name().map(str::to_string),
            snippet: None,
        })
    }
    /// E03: ±3 lines from the map's `sourcesContent` (`None` without it).
    pub fn snippet(&self, position: &OriginalPosition, secrets: &SecretValues) -> Option<Snippet> {
        let index = (0..self.map.get_source_count())
            .find(|&i| self.map.get_source(i) == Some(position.source.as_str()))?;
        let text = self.map.get_source_contents(index)?;
        snippet_from_text(text, position.line, secrets)
    }
}

/// E02: size rule of a map before reading it (`tooLarge`).
pub fn check_source_map_size(bytes: u64) -> Result<(), MapUnresolved> {
    if bytes > MAX_SOURCE_MAP_BYTES {
        Err(MapUnresolved::TooLarge)
    } else {
        Ok(())
    }
}

/// E02: decode a source map v3 (regular or index map with embedded `sections`).
pub fn parse_source_map(bytes: &[u8]) -> Result<ParsedSourceMap, MapUnresolved> {
    check_source_map_size(bytes.len() as u64)?;
    let shape: Value = serde_json::from_slice(bytes).map_err(|_| MapUnresolved::Invalid)?;
    let regular = shape["mappings"].is_string() && shape["sources"].is_array();
    let index = shape["sections"].is_array();
    if shape["version"] != 3 || !(regular || index) {
        return Err(MapUnresolved::Invalid);
    }
    let decoded = sourcemap::decode_slice(bytes).map_err(|_| MapUnresolved::Invalid)?;
    let map = match decoded {
        sourcemap::DecodedMap::Regular(map) => map,
        sourcemap::DecodedMap::Index(index) => {
            index.flatten().map_err(|_| MapUnresolved::Invalid)?
        }
        _ => return Err(MapUnresolved::Invalid),
    };
    Ok(ParsedSourceMap { map })
}

/// Where to read a script's map from, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MapSource {
    /// Same origin as the script (the engine fetches it with the space's context).
    Url(String),
    /// `data:` URL in the `sourceMappingURL` itself (decode with
    /// [`decode_inline_source_map`]).
    Inline(String),
    /// A file in the user's local folder (`sourceMaps:{dir}`), by file name only.
    Local(PathBuf),
}

fn file_name_of(url_path: &str) -> Option<String> {
    let path = url_path.split(['?', '#']).next().unwrap_or_default();
    let name = path.rsplit(['/', '\\']).next().unwrap_or_default();
    (!name.is_empty() && name != "." && name != "..").then(|| name.to_string())
}

/// E02: the origin rule. A map is read from the same origin as the script (scheme, host
/// and port), from an inline `data:` URL, or from the user's local folder (tried first,
/// by the map's file name, or `<script file>.map` when the script declares none).
pub fn source_map_sources(
    script_url: &str,
    mapping_url: Option<&str>,
    local_dir: Option<&Path>,
) -> Result<Vec<MapSource>, MapUnresolved> {
    let mapping = mapping_url.map(str::trim).filter(|m| !m.is_empty());
    if let Some(mapping) = mapping
        && mapping.starts_with("data:")
    {
        return Ok(vec![MapSource::Inline(mapping.to_string())]);
    }
    let mut sources = Vec::new();
    if let Some(dir) = local_dir {
        let name = match mapping {
            Some(mapping) => file_name_of(mapping),
            None => file_name_of(script_url).map(|name| format!("{name}.map")),
        };
        if let Some(name) = name {
            sources.push(MapSource::Local(dir.join(name)));
        }
    }
    let Some(mapping) = mapping else {
        return if sources.is_empty() {
            Err(MapUnresolved::NotFound)
        } else {
            Ok(sources)
        };
    };
    let resolved = url::Url::parse(script_url)
        .ok()
        .and_then(|script| script.join(mapping).ok().map(|map| (script, map)));
    match resolved {
        Some((script, map))
            if matches!(map.scheme(), "http" | "https") && map.origin() == script.origin() =>
        {
            sources.push(MapSource::Url(map.to_string()));
        }
        Some(_) if sources.is_empty() => return Err(MapUnresolved::CrossOrigin),
        None if sources.is_empty() => return Err(MapUnresolved::NotFound),
        _ => {}
    }
    Ok(sources)
}

/// Decode an inline `data:application/json[;charset=…][;base64],…` source map.
pub fn decode_inline_source_map(url: &str) -> Result<Vec<u8>, MapUnresolved> {
    use base64::Engine as _;
    let rest = url.strip_prefix("data:").ok_or(MapUnresolved::Invalid)?;
    let (meta, data) = rest.split_once(',').ok_or(MapUnresolved::Invalid)?;
    let mut parts = meta.split(';').map(str::trim);
    let mime = parts.next().unwrap_or_default().to_ascii_lowercase();
    if mime != "application/json" {
        return Err(MapUnresolved::Invalid);
    }
    let base64 = parts.any(|p| p.eq_ignore_ascii_case("base64"));
    let estimate = if base64 {
        data.len() / 4 * 3
    } else {
        data.len()
    };
    check_source_map_size(estimate as u64)?;
    let bytes = if base64 {
        base64::engine::general_purpose::STANDARD
            .decode(data.trim())
            .map_err(|_| MapUnresolved::Invalid)?
    } else {
        url::form_urlencoded::parse(format!("x={}", data.replace('+', "%2B")).as_bytes())
            .next()
            .map(|(_, v)| v.into_owned().into_bytes())
            .unwrap_or_default()
    };
    check_source_map_size(bytes.len() as u64)?;
    Ok(bytes)
}

/// `sourceMaps:{dir}`: a local folder the user names to read maps and sources from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SourceMapOptions {
    pub dir: String,
}
impl SourceMapOptions {
    pub fn validate(&self) -> Result<(), CommandError> {
        let dir = self.dir.as_str();
        let absolute = Path::new(dir).is_absolute() || dir.starts_with('/');
        let parent = Path::new(dir)
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir));
        if dir.is_empty() || dir.len() > MAX_ARTIFACT_DIR_LEN || !absolute || parent {
            return Err(CommandError::invalid_argument(format!(
                "sourceMaps.dir must be an absolute folder without `..` (1..={MAX_ARTIFACT_DIR_LEN} bytes)"
            )));
        }
        Ok(())
    }
}

/// E03: ±[`SNIPPET_CONTEXT_LINES`] lines around a 1-based line, bounded and scrubbed.
pub fn snippet_from_text(text: &str, line: u32, secrets: &SecretValues) -> Option<Snippet> {
    let all: Vec<&str> = text.lines().collect();
    if line == 0 || line as usize > all.len() {
        return None;
    }
    let start = line.saturating_sub(SNIPPET_CONTEXT_LINES).max(1);
    let end = (line + SNIPPET_CONTEXT_LINES).min(all.len() as u32);
    let lines = (start..=end)
        .map(|n| bounded(&secrets.scrub(all[n as usize - 1]), MAX_SNIPPET_LINE_CHARS))
        .collect();
    Some(Snippet {
        start_line: start,
        highlight: line,
        lines,
    })
}

/// E03: the file of an original `source` inside the user's local folder, or `None` when it
/// would leave it (`..`) or is a network URL. Bundler schemes (`webpack://`) are dropped.
pub fn local_source_path(dir: &Path, source: &str) -> Option<PathBuf> {
    let path = match source.split_once("://") {
        Some((scheme, rest)) => {
            if matches!(
                scheme.to_ascii_lowercase().as_str(),
                "http" | "https" | "data" | "blob"
            ) {
                return None;
            }
            rest
        }
        None => source,
    };
    let mut out = dir.to_path_buf();
    let mut any = false;
    for part in path.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => return None,
            part if part.contains(':') => return None,
            part => {
                out.push(part);
                any = true;
            }
        }
    }
    any.then_some(out)
}

/// E02: resolve every frame with the map `lookup` gives for it (or the reason it has none).
pub fn resolve_stack<'a, F>(report: &mut ExceptionReport, lookup: F, secrets: &SecretValues)
where
    F: Fn(&StackFrame) -> Result<&'a ParsedSourceMap, MapUnresolved>,
{
    for frame in &mut report.frames {
        match lookup(frame) {
            Ok(map) => match map.resolve(frame.line, frame.column) {
                Some(mut position) => {
                    position.snippet = map.snippet(&position, secrets);
                    position.source = secrets.scrub(&position.source);
                    frame.original = Some(position);
                    frame.unresolved = None;
                }
                None => frame.unresolved = Some(MapUnresolved::Unmapped),
            },
            Err(reason) => frame.unresolved = Some(reason),
        }
    }
}

#[cfg(test)]
#[path = "stack_trace_tests.rs"]
mod tests;
