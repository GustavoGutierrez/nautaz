//! Spec 051 (E01–E03): JavaScript errors with their stack trace, resolved by source maps.
//!
//! The renderer forwards every uncaught exception with its call frames
//! (`crate::renderer_errors`, no DevTools domain enabled: `Runtime.enable` delays the first
//! paint of cross-process navigations). [`receive_exception`] turns each into a redacted
//! [`ExceptionReport`] (pure, `nautaz_protocol::exception_from_cdp`) and attaches it to its
//! `Uncaught …` console message. Exceptions of Nautaz's own probes (`nautaz://…`) are
//! ignored.
//!
//! Frames are resolved lazily, when the stack is read (`console`, evidence): the script's
//! `sourceMappingURL` (or `SourceMap` header) gives the map, which is read only from an
//! inline `data:` URL, from the same origin as the script (fetched with the page's own
//! network context through DevTools `Network.loadNetworkResource`, bounded) or from the
//! local folder of `console {sourceMaps:{dir}}`. Maps are cached per space. Original
//! source files are never fetched: a snippet comes from `sourcesContent` or that folder.

use super::devtools::DevTools;
use super::{CommandError, Engine, Shared};
use crate::renderer_errors::EXCEPTION_MESSAGE;
use cef::{CefString, ImplListValue, ImplProcessMessage, ProcessMessage};
use nautaz_protocol::{
    ExceptionKind, MAX_SOURCE_MAP_BYTES, MAX_STACK_FRAMES, MapSource, MapUnresolved,
    ParsedSourceMap, check_source_map_size, decode_inline_source_map, exception_from_cdp,
    local_source_path, monotonic_ms, parse_source_map, resolve_stack, snippet_from_text,
    source_map_sources,
};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::os::raw::c_int;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Maps (and script lookups) kept per space.
const MAX_CACHED_MAPS: usize = 64;
/// Largest original source read from the local folder for a snippet.
const MAX_LOCAL_SOURCE_BYTES: u64 = 8 * 1024 * 1024;

/// Spec 051 (E01): the browser side of `renderer_errors`: one uncaught exception of the
/// space's page (any frame), as CDP-shaped `exceptionDetails`. Returns 1 when handled.
pub(super) fn receive_exception(shared: &Shared, message: Option<&mut ProcessMessage>) -> c_int {
    let Some(message) = message else {
        return 0;
    };
    if CefString::from(&message.name()).to_string() != EXCEPTION_MESSAGE {
        return 0;
    }
    if let Some(arguments) = message.argument_list()
        && let Ok(details) =
            serde_json::from_str::<Value>(&CefString::from(&arguments.string(0)).to_string())
    {
        record_exception(shared, &details);
    }
    1
}

fn record_exception(shared: &Shared, details: &Value) {
    let raw_urls: Vec<String> = match details["stackTrace"]["callFrames"].as_array() {
        Some(frames) if !frames.is_empty() => frames
            .iter()
            .take(MAX_STACK_FRAMES)
            .map(|f| f["url"].as_str().unwrap_or_default().to_string())
            .collect(),
        _ => details["url"]
            .as_str()
            .map(|url| vec![url.to_string()])
            .unwrap_or_default(),
    };
    // Nautaz's own probes and Canopy runtime are not the page's errors.
    if raw_urls.iter().any(|url| url.starts_with("nautaz:")) {
        return;
    }
    let kind = if details["text"]
        .as_str()
        .is_some_and(|text| text.contains("(in promise)"))
    {
        ExceptionKind::UnhandledRejection
    } else {
        ExceptionKind::Exception
    };
    let mut surface = shared.lock().unwrap();
    let report = exception_from_cdp(details, kind, &surface.state.secrets);
    surface
        .state
        .console
        .attach_stack(report, raw_urls, monotonic_ms());
}

/// Source maps of one space by (script URL, local folder).
#[derive(Default)]
pub(super) struct MapCache {
    maps: HashMap<(String, Option<PathBuf>), Result<Arc<ParsedSourceMap>, MapUnresolved>>,
}

/// The `sourceMappingURL` of a script's text (the last one; `//#` or the legacy `//@`).
fn mapping_comment(text: &str) -> Option<String> {
    let tail_start = text.len().saturating_sub(64 * 1024);
    let mut start = tail_start;
    while !text.is_char_boundary(start) {
        start += 1;
    }
    let tail = &text[start..];
    tail.lines().rev().find_map(|line| {
        let line = line.trim();
        let rest = line
            .strip_prefix("//# sourceMappingURL=")
            .or_else(|| line.strip_prefix("//@ sourceMappingURL="))?;
        let url = rest.split_whitespace().next()?;
        (!url.is_empty()).then(|| url.to_string())
    })
}

/// One resource loaded with the page's own network context, at most `cap` bytes
/// (`TooLarge` above), with its response headers.
fn load_resource(
    devtools: &mut DevTools,
    frame_id: &str,
    url: &str,
    cap: u64,
) -> Result<(Vec<u8>, Value), MapUnresolved> {
    let answer = devtools
        .call_for(
            "Network.loadNetworkResource",
            json!({"frameId": frame_id, "url": url,
                   "options": {"disableCache": false, "includeCredentials": true}}),
            std::time::Duration::from_secs(10),
        )
        .map_err(|_| MapUnresolved::NotFound)?;
    let resource = &answer["resource"];
    let status = resource["httpStatusCode"].as_u64().unwrap_or(0);
    let handle = match resource["stream"].as_str() {
        Some(handle) if resource["success"] == true && (200..300).contains(&status) => handle,
        Some(handle) => {
            let _ = devtools.notify("IO.close", json!({"handle": handle}));
            return Err(MapUnresolved::NotFound);
        }
        None => return Err(MapUnresolved::NotFound),
    };
    let headers = resource["headers"].clone();
    let mut bytes = Vec::new();
    let result = loop {
        let chunk = match devtools.call("IO.read", json!({"handle": handle, "size": 1 << 20})) {
            Ok(chunk) => chunk,
            Err(_) => break Err(MapUnresolved::NotFound),
        };
        let data = chunk["data"].as_str().unwrap_or_default();
        if chunk["base64Encoded"] == true {
            match nautaz_protocol::decode_base64(data) {
                Some(decoded) => bytes.extend_from_slice(&decoded),
                None => break Err(MapUnresolved::Invalid),
            }
        } else {
            bytes.extend_from_slice(data.as_bytes());
        }
        if bytes.len() as u64 > cap {
            break Err(MapUnresolved::TooLarge);
        }
        if chunk["eof"] != false {
            break Ok(());
        }
    };
    let _ = devtools.notify("IO.close", json!({"handle": handle}));
    result.map(|()| (bytes, headers))
}

fn header(headers: &Value, name: &str) -> Option<String> {
    headers.as_object().and_then(|map| {
        map.iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .and_then(|(_, value)| value.as_str().map(str::to_string))
    })
}

fn read_local_map(path: &Path) -> Result<Vec<u8>, MapUnresolved> {
    let metadata = std::fs::metadata(path).map_err(|_| MapUnresolved::NotFound)?;
    if !metadata.is_file() {
        return Err(MapUnresolved::NotFound);
    }
    check_source_map_size(metadata.len())?;
    std::fs::read(path).map_err(|_| MapUnresolved::NotFound)
}

/// The map of one script, in the order of `source_map_sources` (first that works).
fn load_map(
    devtools: &mut DevTools,
    frame_id: &str,
    script_url: &str,
    local_dir: Option<&Path>,
) -> Result<ParsedSourceMap, MapUnresolved> {
    let http = script_url.starts_with("http://") || script_url.starts_with("https://");
    // The script names its map in a trailing comment or a `SourceMap` header.
    let mapping = if http {
        match load_resource(devtools, frame_id, script_url, MAX_SOURCE_MAP_BYTES) {
            Ok((bytes, headers)) => header(&headers, "SourceMap")
                .or_else(|| header(&headers, "X-SourceMap"))
                .or_else(|| mapping_comment(&String::from_utf8_lossy(&bytes))),
            Err(_) => None,
        }
    } else {
        None
    };
    let sources = source_map_sources(script_url, mapping.as_deref(), local_dir)?;
    let mut last = MapUnresolved::NotFound;
    for source in sources {
        let bytes = match &source {
            MapSource::Inline(url) => decode_inline_source_map(url),
            MapSource::Local(path) => nautaz_runtime::cooperative::offload(|| read_local_map(path)),
            MapSource::Url(url) => {
                load_resource(devtools, frame_id, url, MAX_SOURCE_MAP_BYTES).map(|(b, _)| b)
            }
        };
        match bytes
            .and_then(|bytes| nautaz_runtime::cooperative::offload(|| parse_source_map(&bytes)))
        {
            Ok(map) => return Ok(map),
            Err(reason) => last = reason,
        }
    }
    Err(last)
}

/// E03: ±3 lines of an original source from the local folder (never from the network).
fn local_snippet(
    dir: &Path,
    source: &str,
    line: u32,
    secrets: &nautaz_protocol::SecretValues,
) -> Option<nautaz_protocol::Snippet> {
    let path = local_source_path(dir, source)?;
    let metadata = std::fs::metadata(&path).ok()?;
    if !metadata.is_file() || metadata.len() > MAX_LOCAL_SOURCE_BYTES {
        return None;
    }
    let text = std::fs::read_to_string(&path).ok()?;
    snippet_from_text(&text, line, secrets)
}

impl Engine {
    /// E02/E03: resolve the stacks of a space's console with their source maps. Without
    /// a local folder only stacks never tried are resolved; with one, every stack with an
    /// unresolved frame is tried again (the folder may have what the network had not).
    pub(super) fn resolve_console_stacks(&mut self, space: &str, local_dir: Option<&Path>) {
        let Some(page) = self.pages.get(space) else {
            return;
        };
        let wanted: Vec<String> = {
            let mut surface = page.shared.lock().unwrap();
            surface.state.console.flush_stacks(monotonic_ms());
            let mut urls = Vec::new();
            for record in surface.state.console.stacks_mut() {
                let retry = local_dir.is_some()
                    && record
                        .stack
                        .as_ref()
                        .is_some_and(|s| s.frames.iter().any(|f| f.original.is_none()));
                if record.stack_resolved && !retry {
                    continue;
                }
                for url in &record.stack_urls {
                    if !urls.contains(url) {
                        urls.push(url.clone());
                    }
                }
            }
            urls
        };
        if wanted.is_empty() {
            return;
        }
        let cache = self.source_maps.entry(space.to_string()).or_default();
        let local = local_dir.map(Path::to_path_buf);
        let missing: Vec<&String> = wanted
            .iter()
            .filter(|url| !cache.maps.contains_key(&((*url).clone(), local.clone())))
            .collect();
        if !missing.is_empty() {
            let mut devtools = DevTools::open_shared(&page.browser).ok();
            let frame_id = devtools.as_mut().and_then(|tools| {
                tools
                    .call("Page.getFrameTree", json!({}))
                    .ok()
                    .and_then(|tree| {
                        tree["frameTree"]["frame"]["id"]
                            .as_str()
                            .map(str::to_string)
                    })
            });
            for url in missing {
                let result = match (devtools.as_mut(), frame_id.as_deref()) {
                    _ if url.is_empty() => Err(MapUnresolved::NotFound),
                    (Some(tools), Some(frame)) => load_map(tools, frame, url, local_dir),
                    _ => Err(MapUnresolved::NotFound),
                };
                if cache.maps.len() >= MAX_CACHED_MAPS {
                    cache.maps.clear();
                }
                cache
                    .maps
                    .insert((url.clone(), local.clone()), result.map(Arc::new));
            }
        }
        let mut surface = page.shared.lock().unwrap();
        let secrets = surface.state.secrets.clone();
        for record in surface.state.console.stacks_mut() {
            let retry = local_dir.is_some()
                && record
                    .stack
                    .as_ref()
                    .is_some_and(|s| s.frames.iter().any(|f| f.original.is_none()));
            if record.stack_resolved && !retry {
                continue;
            }
            let lookups: Vec<Result<Arc<ParsedSourceMap>, MapUnresolved>> = record
                .stack_urls
                .iter()
                .map(|url| {
                    cache
                        .maps
                        .get(&(url.clone(), local.clone()))
                        .cloned()
                        .unwrap_or(Err(MapUnresolved::NotFound))
                })
                .collect();
            let Some(stack) = record.stack.as_mut() else {
                continue;
            };
            let next = std::cell::Cell::new(0usize);
            resolve_stack(
                stack,
                |_| {
                    let index = next.get();
                    next.set(index + 1);
                    match lookups.get(index) {
                        Some(Ok(map)) => Ok(map.as_ref()),
                        Some(Err(reason)) => Err(*reason),
                        None => Err(MapUnresolved::NotFound),
                    }
                },
                &secrets,
            );
            if let Some(dir) = local_dir {
                for frame in &mut stack.frames {
                    if let Some(original) = frame.original.as_mut()
                        && original.snippet.is_none()
                    {
                        original.snippet =
                            local_snippet(dir, &original.source, original.line, &secrets);
                    }
                }
            }
            record.stack_resolved = true;
        }
    }

    /// `console {sourceMaps}` reads its folder: validated by the protocol, checked here.
    pub(super) fn source_map_dir(dir: &str) -> Result<PathBuf, CommandError> {
        let path = PathBuf::from(dir);
        if !path.is_dir() {
            return Err(CommandError::invalid_argument(format!(
                "sourceMaps.dir is not a folder: {dir}"
            )));
        }
        Ok(path)
    }
}
