//! Spec 051 (H01, H02, H04): JavaScript heap snapshots on the CEF engine.
//!
//! `heap snapshot` (lease + `policy heap:"allow"`, deny by default) runs DevTools
//! `HeapProfiler.takeHeapSnapshot` on the space's session and streams every
//! `HeapProfiler.addHeapSnapshotChunk` event straight into a 0600 `.heapsnapshot` in the
//! `heap` artifacts folder (the file opens in Chrome DevTools > Memory > Load). Above
//! [`MAX_HEAP_SNAPSHOT_BYTES`] the partial file is deleted and `HEAP_TOO_LARGE` answered.
//! The summary is pure (`nautaz_protocol::summarize_heap_snapshot`, on a worker): only
//! constructor names, counts and sizes, never a string of the page. The engine keeps the
//! summaries of the space for `compare` and `list`.

use super::devtools::DevTools;
use super::network::private_file;
use super::{CommandError, Engine, unix_time_ms};
use cef::{
    Browser, DevToolsMessageObserver, ImplBrowser, ImplBrowserHost, ImplDevToolsMessageObserver,
    WrapDevToolsMessageObserver, rc::Rc as _, wrap_dev_tools_message_observer,
};
use nautaz_protocol::{
    ArtifactKind, HeapAction, HeapQuery, HeapSummary, MAX_HEAP_SNAPSHOT_BYTES, MAX_HEAP_SNAPSHOTS,
    compare_heap_summaries, heap_allowed, heap_snapshot_file_name, heap_too_large,
    summarize_heap_snapshot,
};
use serde_json::{Value, json};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How long one snapshot may take (a large SPA heap needs seconds to serialize).
const HEAP_SNAPSHOT_TIMEOUT: Duration = Duration::from_secs(180);
const CHUNK_PREFIX: &[u8] = b"{\"method\":\"HeapProfiler.addHeapSnapshotChunk\"";

/// One snapshot of a space.
pub(super) struct HeapEntry {
    id: String,
    name: Option<String>,
    path: PathBuf,
    bytes: u64,
    taken_at_ms: u64,
    summary: HeapSummary,
}
impl HeapEntry {
    fn label(&self) -> Value {
        json!({"id": self.id, "name": self.name})
    }
    fn listing(&self) -> Value {
        json!({
            "id": self.id,
            "name": self.name,
            "path": self.path.display().to_string(),
            "bytes": self.bytes,
            "takenAtMs": self.taken_at_ms,
            "nodeCount": self.summary.node_count,
            "reachableSize": self.summary.reachable_size,
            "detached": self.summary.detached.count,
        })
    }
}

/// The snapshots of one space, oldest first (at most [`MAX_HEAP_SNAPSHOTS`]; the files of
/// forgotten ones stay in the folder for the retention rules).
#[derive(Default)]
pub(super) struct HeapSpace {
    entries: Vec<HeapEntry>,
}
impl HeapSpace {
    fn find(&self, key: &str) -> Result<&HeapEntry, CommandError> {
        self.entries
            .iter()
            .rev()
            .find(|e| e.id == key || e.name.as_deref() == Some(key))
            .ok_or_else(|| {
                CommandError::new(
                    "HEAP_NOT_FOUND",
                    format!(
                        "no heap snapshot {key:?} in this space; take one with heap snapshot first"
                    ),
                )
            })
    }
    fn add(&mut self, entry: HeapEntry) {
        if let Some(name) = &entry.name {
            self.entries.retain(|e| e.name.as_ref() != Some(name));
        }
        self.entries.push(entry);
        if self.entries.len() > MAX_HEAP_SNAPSHOTS {
            self.entries.remove(0);
        }
    }
}

/// Chunks received and not yet written.
type ChunkQueue = Arc<Mutex<Vec<String>>>;

wrap_dev_tools_message_observer! {
    struct HeapChunks {
        chunks: ChunkQueue,
    }
    impl DevToolsMessageObserver {
        // Raw messages: only the chunk events are parsed; everything else is skipped
        // unparsed (returning "handled" only spares this observer the generic parse).
        fn on_dev_tools_message(&self, _browser: Option<&mut Browser>, message: Option<&[u8]>) -> ::std::os::raw::c_int {
            if let Some(message) = message.filter(|m| m.starts_with(CHUNK_PREFIX)) {
                #[derive(serde::Deserialize)]
                struct Params { chunk: String }
                #[derive(serde::Deserialize)]
                struct Event { params: Params }
                if let Ok(event) = serde_json::from_slice::<Event>(message) {
                    self.chunks.lock().unwrap().push(event.params.chunk);
                }
            }
            1
        }
    }
}

fn heap_failed(message: impl Into<String>) -> CommandError {
    CommandError::new("HEAP_FAILED", message.into())
}

/// The new snapshot file: `<heap folder>/<uuid>.heapsnapshot`, 0600 in a 0700 folder.
fn snapshot_file(id: &str) -> Result<(PathBuf, std::fs::File), CommandError> {
    let dir = nautaz_runtime::artifact_dirs::dir(ArtifactKind::Heap);
    nautaz_runtime::retention::create_private_dir(&dir).map_err(|error| {
        CommandError::new(
            "ARTIFACT_WRITE_FAILED",
            format!("cannot create {}: {error}", dir.display()),
        )
    })?;
    let dir = std::path::absolute(&dir).unwrap_or(dir);
    let path = dir.join(heap_snapshot_file_name(id));
    let file = private_file(&path)?;
    Ok((path, file))
}

/// Run `HeapProfiler.takeHeapSnapshot` and stream its chunks to `file`. Returns the bytes
/// written, or `HEAP_TOO_LARGE` (the caller deletes the partial file).
fn stream_snapshot(browser: &Browser, file: std::fs::File) -> Result<u64, CommandError> {
    let host = browser.host().ok_or("Missing host")?;
    let chunks: ChunkQueue = Arc::default();
    let mut observer = HeapChunks::new(chunks.clone());
    let _registration = host
        .add_dev_tools_message_observer(Some(&mut observer))
        .ok_or_else(|| heap_failed("DevTools observer was rejected"))?;
    let mut devtools = DevTools::open_shared(browser).map_err(heap_failed)?;
    devtools
        .call("HeapProfiler.enable", json!({}))
        .map_err(|error| heap_failed(format!("HeapProfiler.enable: {error}")))?;
    let id = devtools
        .start(
            "HeapProfiler.takeHeapSnapshot",
            json!({"reportProgress": false, "treatGlobalObjectsAsRoots": true}),
        )
        .map_err(heap_failed)?;
    let mut writer = std::io::BufWriter::with_capacity(1 << 20, file);
    let mut written: u64 = 0;
    let mut too_large = false;
    let mut write_error: Option<String> = None;
    let deadline = Instant::now() + HEAP_SNAPSHOT_TIMEOUT;
    let mut drain = |writer: &mut std::io::BufWriter<std::fs::File>| {
        let pending = std::mem::take(&mut *chunks.lock().unwrap());
        for chunk in pending {
            if too_large || write_error.is_some() {
                continue;
            }
            if written + chunk.len() as u64 > MAX_HEAP_SNAPSHOT_BYTES {
                too_large = true;
                written += chunk.len() as u64;
                continue;
            }
            match writer.write_all(chunk.as_bytes()) {
                Ok(()) => written += chunk.len() as u64,
                Err(error) => write_error = Some(error.to_string()),
            }
        }
    };
    let outcome = loop {
        crate::pump::wait_pump();
        drain(&mut writer);
        if let Some(outcome) = devtools.poll("HeapProfiler.takeHeapSnapshot", id) {
            // Every chunk precedes the method's answer.
            drain(&mut writer);
            break outcome;
        }
        if Instant::now() >= deadline {
            break Err("HeapProfiler.takeHeapSnapshot timed out".to_string());
        }
        crate::pump::pause(Duration::from_millis(2));
    };
    let _ = devtools.notify("HeapProfiler.disable", json!({}));
    outcome.map_err(heap_failed)?;
    if let Some(error) = write_error {
        return Err(CommandError::new("ARTIFACT_WRITE_FAILED", error));
    }
    if too_large {
        return Err(heap_too_large(written));
    }
    writer
        .flush()
        .map_err(|error| CommandError::new("ARTIFACT_WRITE_FAILED", error.to_string()))?;
    Ok(written)
}

impl Engine {
    /// `heap` (spec 051 H01, H02, H04).
    pub(super) fn execute_heap(&mut self, query: HeapQuery) -> Result<Value, CommandError> {
        let page = self.pages.get(&query.space).ok_or("Unknown space")?;
        let top = query.top();
        match query.action {
            HeapAction::List => {
                let snapshots: Vec<Value> = self
                    .heap
                    .get(&query.space)
                    .map(|space| space.entries.iter().map(HeapEntry::listing).collect())
                    .unwrap_or_default();
                Ok(json!({"space": query.space, "action": "list", "snapshots": snapshots}))
            }
            HeapAction::Compare => {
                let space = self.heap.get(&query.space).ok_or_else(|| {
                    CommandError::new(
                        "HEAP_NOT_FOUND",
                        "no heap snapshot in this space; take one with heap snapshot first",
                    )
                })?;
                let before = space.find(query.before.as_deref().unwrap_or_default())?;
                let after = space.find(query.after.as_deref().unwrap_or_default())?;
                let comparison = compare_heap_summaries(&before.summary, &after.summary);
                Ok(json!({
                    "space": query.space,
                    "action": "compare",
                    "before": before.label(),
                    "after": after.label(),
                    "comparison": comparison.to_json(top),
                }))
            }
            HeapAction::Snapshot => {
                let secrets = {
                    let mut surface = page.shared.lock().unwrap();
                    surface
                        .state
                        .check_lease(query.lease.as_deref(), unix_time_ms())?;
                    heap_allowed(surface.state.policies.heap)?;
                    if let Some(error) = surface.state.renderer_crashed() {
                        return Err(error);
                    }
                    surface.state.secrets.clone()
                };
                let id = uuid::Uuid::new_v4().to_string();
                let (path, file) = snapshot_file(&id)?;
                let started = Instant::now();
                let bytes = match stream_snapshot(&page.browser, file) {
                    Ok(bytes) => bytes,
                    Err(error) => {
                        let _ = std::fs::remove_file(&path);
                        return Err(error);
                    }
                };
                let capture_ms = started.elapsed().as_millis() as u64;
                let summarized = Instant::now();
                let summary = nautaz_runtime::cooperative::offload(|| {
                    let file = std::fs::File::open(&path)
                        .map_err(|error| heap_failed(error.to_string()))?;
                    summarize_heap_snapshot(file, bytes, &secrets)
                });
                let summary_ms = summarized.elapsed().as_millis() as u64;
                let summary = match summary {
                    Ok(summary) => summary,
                    Err(error) => {
                        let _ = std::fs::remove_file(&path);
                        return Err(error);
                    }
                };
                tracing::debug!(space = %query.space, bytes, capture_ms, summary_ms, "heap snapshot");
                let entry = HeapEntry {
                    id: id.clone(),
                    name: query.name.clone(),
                    path: path.clone(),
                    bytes,
                    taken_at_ms: unix_time_ms(),
                    summary,
                };
                let result = json!({
                    "space": query.space,
                    "action": "snapshot",
                    "id": id,
                    "name": entry.name,
                    "path": path.display().to_string(),
                    "bytes": bytes,
                    "takenAtMs": entry.taken_at_ms,
                    "captureMs": capture_ms,
                    "summaryMs": summary_ms,
                    "summary": entry.summary.to_json(top),
                    "viewer": "Chrome DevTools > Memory > Load profile",
                });
                self.heap.entry(query.space.clone()).or_default().add(entry);
                Ok(result)
            }
        }
    }
}
