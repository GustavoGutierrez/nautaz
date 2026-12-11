use super::*;

use serde::Serialize;

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "kebab-case")]
pub enum Phase {
    Created,
    Loading,
    Loaded,
    Failed,
    /// B7: the renderer process terminated; navigate/reload recovers.
    Crashed,
    Closing,
    Closed,
}
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum NavigationEventType {
    Start,
    Commit,
    Finish,
    Fail,
}

/// One bounded navigation event. `navigation_id` is the id allocated by the engine; a
/// redirect stays inside the same id. `title`/`error` are omitted until known.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct NavigationEvent {
    /// Spec 014: when the engine recorded the event (Unix milliseconds).
    pub at_ms: u64,
    pub navigation_id: u64,
    #[serde(rename = "type")]
    pub event_type: NavigationEventType,
    pub url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Wire view of one space, built by the runtime from its internal state.
///
/// Serialized through `serde_json::Value` by `status`, exactly like the payload it
/// replaces, so the object keeps the wire shape (including `serde_json`'s sorted keys)
/// while the internal model stays free of serialization attributes.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct StatusView {
    pub can_go_back: bool,
    pub can_go_forward: bool,
    pub consent_events: Vec<ConsentEvent>,
    pub consent_events_dropped: u64,
    /// Spec 017: cookie imports into this space (source, domains, counts; never values).
    pub cookie_sessions: Vec<CookieSession>,
    /// Spec 042-B: the QA profile the space was opened on (absent = ephemeral).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    /// Spec 052 (C13): the latest `login` of the space with a stored credential (name,
    /// origin, result; never a value). Absent until one ran.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub credential_session: Option<CredentialSession>,
    pub cursor: Option<(i32, i32)>,
    pub dialog: Option<PendingDialog>,
    pub dialog_events: Vec<DialogEvent>,
    pub dialog_events_dropped: u64,
    pub download_bytes_used: u64,
    pub downloads: Vec<DownloadRecord>,
    pub downloads_dropped: u64,
    pub emulation: EmulationState,
    pub error: Option<String>,
    pub file_chooser_events: Vec<FileChooserEvent>,
    pub file_chooser_events_dropped: u64,
    pub frame_generation: u64,
    /// Spec 053: handoff transitions of the space (pushed by the host; absent until one),
    /// harvested into the evidence timeline as `handoff` events.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub handoff_events: Vec<serde_json::Value>,
    #[serde(skip_serializing_if = "is_zero")]
    pub handoff_events_dropped: u64,
    pub id: String,
    pub lease_expires_at: Option<u64>,
    pub lease_owner: Option<String>,
    /// Spec 011: memory of the processes of this space (`available:false` until measured).
    pub memory: SpaceMemoryView,
    pub navigation_events: Vec<NavigationEvent>,
    pub navigation_id: u64,
    pub opener_space: Option<String>,
    pub phase: Phase,
    pub policies: PagePolicies,
    pub popup_events: Vec<PopupEvent>,
    pub popup_events_dropped: u64,
    /// F31: active or last stopped recording of this space (`null` if none).
    pub recording: Option<RecordingStatus>,
    pub redirects: Vec<String>,
    pub requested_url: String,
    /// Spec 026: intercepted requests (rule, action, redacted URL; never a body).
    pub route_events: Vec<RouteEvent>,
    pub route_events_dropped: u64,
    /// Spec 026: `{policy, active, hits}` of the space's `route` rules.
    pub routes: RouteStatus,
    pub title: String,
    pub upload_armed: Vec<String>,
    pub url: String,
    pub viewport: Viewport,
}

fn is_zero(value: &u64) -> bool {
    *value == 0
}

/// One latest BGRA frame, never an unbounded video queue. Input buffer is copied
/// before the CEF callback returns. Popup surfaces are intentionally separate.
#[derive(Default)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub generation: u64,
    pub bgra: Vec<u8>,
}
impl Frame {
    pub fn replace(&mut self, width: u32, height: u32, bytes: &[u8]) -> Result<(), String> {
        let n = (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(4))
            .ok_or("Frame size overflow")?;
        if width == 0 || height == 0 || width > 3840 || height > 2160 || bytes.len() != n {
            return Err("Invalid frame dimensions or byte count".into());
        }
        self.bgra.clear();
        self.bgra.extend_from_slice(bytes);
        self.width = width;
        self.height = height;
        self.generation += 1;
        Ok(())
    }
    /// Gate a capture on the freshness protocol (see `StatusView::frame_generation`).
    pub fn require_generation(&self, min: Option<u64>) -> Result<(), String> {
        if self.generation == 0 {
            return Err("NO_FRAME: wait for first paint".into());
        }
        match min {
            Some(g) if self.generation < g => Err(format!(
                "STALE_FRAME: frame generation {} < required {g}",
                self.generation
            )),
            _ => Ok(()),
        }
    }
    pub fn rgba(&self) -> Vec<u8> {
        let mut b = self.bgra.clone();
        for px in b.as_chunks_mut::<4>().0 {
            px.swap(0, 2);
        }
        b
    }
}
