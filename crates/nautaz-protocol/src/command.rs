use super::*;

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Viewport {
    pub width: u32,
    pub height: u32,
}
impl Default for Viewport {
    fn default() -> Self {
        Self {
            width: 1280,
            height: 800,
        }
    }
}
impl Viewport {
    pub fn validate(&self) -> Result<(), String> {
        if !(240..=3840).contains(&self.width) || !(200..=2160).contains(&self.height) {
            Err("Viewport outside 240..3840 × 200..2160".into())
        } else {
            Ok(())
        }
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "method", content = "params", deny_unknown_fields)]
pub enum Command {
    #[serde(rename = "capabilities")]
    Capabilities,
    #[serde(rename = "space.list")]
    List,
    #[serde(rename = "space.create")]
    Create {
        #[serde(default)]
        viewport: Viewport,
        /// Spec 042-B (C05): open the space on a named persistent QA profile.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        profile: Option<String>,
        /// Spec 053 (N01): a readable name, unique among open spaces (host-level).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        /// Spec 053 (N02): return the open space with that name instead of a new one.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        reuse: bool,
        /// Spec 056 (M01): the browser engine of the space, fixed until it closes.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        engine: Option<String>,
        /// Spec 056 (M02): one installed build of `engine`, by its exact id.
        #[serde(
            default,
            rename = "engineBuild",
            skip_serializing_if = "Option::is_none"
        )]
        engine_build: Option<String>,
    },
    #[serde(rename = "space.close")]
    Close {
        space: String,
        #[serde(default)]
        lease: Option<String>,
    },
    #[serde(rename = "navigate")]
    Navigate {
        space: String,
        url: String,
        #[serde(default)]
        lease: Option<String>,
    },
    #[serde(rename = "status")]
    Status { space: String },
    #[serde(rename = "viewport")]
    Resize {
        space: String,
        viewport: Viewport,
        #[serde(default)]
        lease: Option<String>,
    },
    #[serde(rename = "click")]
    Click {
        space: String,
        #[serde(default)]
        x: Option<i32>,
        #[serde(default)]
        y: Option<i32>,
        #[serde(rename = "ref", default)]
        reference: Option<String>,
        #[serde(default)]
        revision: Option<u64>,
        #[serde(default)]
        button: MouseButton,
        #[serde(rename = "clickCount", default = "default_click_count")]
        click_count: u32,
        #[serde(default)]
        modifiers: KeyModifiers,
        /// Spec 041 R3: target by the shared locator instead of `ref`/`x`,`y`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        locator: Option<Locator>,
        #[serde(default)]
        lease: Option<String>,
    },
    #[serde(rename = "type")]
    Type {
        space: String,
        text: String,
        #[serde(rename = "ref", default)]
        reference: Option<String>,
        #[serde(default)]
        revision: Option<u64>,
        #[serde(default)]
        lease: Option<String>,
    },
    #[serde(rename = "press")]
    Press {
        space: String,
        key: String,
        #[serde(default)]
        lease: Option<String>,
    },
    #[serde(rename = "fill")]
    Fill {
        space: String,
        /// The text to write; absent when the value comes from a `credential` (spec 052).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        /// Spec 052 (C06/C07): write a value of this stored credential (never a raw one).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        credential: Option<String>,
        /// Spec 052: which value of `credential`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        field: Option<CredentialField>,
        #[serde(rename = "ref", default)]
        reference: Option<String>,
        #[serde(default)]
        revision: Option<u64>,
        #[serde(default)]
        lease: Option<String>,
    },
    #[serde(rename = "clear")]
    Clear {
        space: String,
        #[serde(rename = "ref", default)]
        reference: Option<String>,
        #[serde(default)]
        revision: Option<u64>,
        #[serde(default)]
        lease: Option<String>,
    },
    #[serde(rename = "hover")]
    Hover {
        space: String,
        #[serde(default)]
        x: Option<i32>,
        #[serde(default)]
        y: Option<i32>,
        #[serde(rename = "ref", default)]
        reference: Option<String>,
        #[serde(default)]
        revision: Option<u64>,
        /// Spec 041 R3: target by the shared locator instead of `ref`/`x`,`y`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        locator: Option<Locator>,
        #[serde(default)]
        lease: Option<String>,
    },
    #[serde(rename = "mouseMove")]
    MouseMove {
        space: String,
        x: i32,
        y: i32,
        #[serde(default)]
        modifiers: KeyModifiers,
        #[serde(default)]
        lease: Option<String>,
    },
    #[serde(rename = "wheel")]
    Wheel {
        space: String,
        x: i32,
        y: i32,
        #[serde(rename = "deltaX", default)]
        delta_x: i32,
        #[serde(rename = "deltaY", default)]
        delta_y: i32,
        #[serde(default)]
        modifiers: KeyModifiers,
        #[serde(default)]
        lease: Option<String>,
    },
    /// F23 touch OSR: one gesture through `SendTouchEvent` (`pointerType:"touch"`).
    #[serde(rename = "touch")]
    Touch {
        space: String,
        gesture: TouchGesture,
        #[serde(default)]
        lease: Option<String>,
    },
    #[serde(rename = "drag")]
    Drag {
        space: String,
        from: DragPoint,
        to: DragPoint,
        #[serde(default = "default_drag_steps")]
        steps: u32,
        #[serde(default)]
        button: MouseButton,
        #[serde(default)]
        modifiers: KeyModifiers,
        #[serde(default)]
        revision: Option<u64>,
        #[serde(default)]
        lease: Option<String>,
    },
    #[serde(rename = "select")]
    Select {
        space: String,
        #[serde(rename = "ref")]
        reference: String,
        #[serde(default)]
        revision: Option<u64>,
        #[serde(default)]
        value: Option<String>,
        #[serde(default)]
        label: Option<String>,
        #[serde(default)]
        lease: Option<String>,
    },
    #[serde(rename = "scrollTo")]
    ScrollTo {
        space: String,
        #[serde(default)]
        x: Option<i32>,
        #[serde(default)]
        y: Option<i32>,
        #[serde(rename = "ref", default)]
        reference: Option<String>,
        #[serde(default)]
        edge: Option<ScrollEdge>,
        #[serde(default)]
        revision: Option<u64>,
        /// Spec 041 R3: target by the shared locator instead of `ref`/`x`,`y`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        locator: Option<Locator>,
        #[serde(default)]
        lease: Option<String>,
    },
    #[serde(rename = "scrollBy")]
    ScrollBy {
        space: String,
        /// `deltaX`/`deltaY` (DOM wheel names, same sign: positive = right/down) are aliases.
        #[serde(default, alias = "deltaX")]
        dx: i32,
        #[serde(default, alias = "deltaY")]
        dy: i32,
        #[serde(default)]
        lease: Option<String>,
    },
    #[serde(rename = "space.claim")]
    Claim {
        space: String,
        owner: String,
        #[serde(rename = "ttlMs", default = "default_lease_ttl")]
        ttl_ms: u64,
    },
    #[serde(rename = "space.release")]
    Release { space: String, lease: String },
    #[serde(rename = "back")]
    Back {
        space: String,
        #[serde(default)]
        lease: Option<String>,
    },
    #[serde(rename = "forward")]
    Forward {
        space: String,
        #[serde(default)]
        lease: Option<String>,
    },
    #[serde(rename = "reload")]
    Reload {
        space: String,
        #[serde(default)]
        lease: Option<String>,
    },
    #[serde(rename = "scroll")]
    Scroll {
        space: String,
        delta_y: i32,
        #[serde(default)]
        lease: Option<String>,
    },
    #[serde(rename = "screenshot")]
    Screenshot {
        space: String,
        #[serde(default)]
        mode: CaptureMode,
        #[serde(rename = "ref", default)]
        reference: Option<String>,
        #[serde(default)]
        revision: Option<u64>,
        #[serde(default)]
        clip: Option<CaptureClip>,
        #[serde(default)]
        cursor: bool,
        #[serde(default = "default_capture_format")]
        format: String,
        /// Viewport-only freshness gate; the latest painted frame must be at least this generation.
        #[serde(rename = "minGeneration", alias = "min_generation", default)]
        min_generation: Option<u64>,
        /// Spec 015: hide Canopy overlays for this capture (they are visible by default).
        #[serde(rename = "hideOverlays", default)]
        hide_overlays: bool,
    },
    #[serde(rename = "cancel")]
    Cancel {
        #[serde(default)]
        space: Option<String>,
        #[serde(default)]
        reason: Option<String>,
    },
    /// Spec 014: bounded, redacted activity of a space (commands answered + page events).
    #[serde(rename = "activity")]
    Activity {
        space: String,
        #[serde(default)]
        limit: Option<u32>,
        #[serde(default)]
        since: Option<u64>,
        #[serde(default)]
        kinds: Option<Vec<String>>,
        /// Spec 042-B: only commands sent by these labels, channels or connection ids.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from: Option<Vec<String>>,
    },
    /// Spec 011: memory of the app process tree and of each space (read-only).
    #[serde(rename = "memory")]
    Memory {
        #[serde(default)]
        space: Option<String>,
    },
    #[serde(rename = "crux")]
    Crux {
        #[serde(default)]
        url: Option<String>,
        #[serde(default)]
        origin: Option<String>,
        #[serde(rename = "formFactor", default = "default_crux_form_factor")]
        form_factor: String,
        #[serde(default)]
        metrics: Vec<String>,
        #[serde(rename = "allowInternal", default)]
        allow_internal: bool,
    },
    #[serde(rename = "metrics")]
    Metrics {
        space: String,
        #[serde(default = "default_metric_scope")]
        scope: String,
        #[serde(default = "default_metrics_limit")]
        limit: u32,
        #[serde(default)]
        since: Option<u64>,
    },
    #[serde(rename = "consent")]
    Consent {
        space: String,
        action: String,
        #[serde(rename = "ref", default)]
        reference: Option<String>,
        #[serde(default)]
        selector: Option<String>,
        #[serde(default)]
        text: Option<String>,
        #[serde(rename = "acceptMarketing", default)]
        accept_marketing: bool,
        #[serde(default)]
        revision: Option<u64>,
        #[serde(default)]
        lease: Option<String>,
    },
    #[serde(rename = "dialog")]
    Dialog {
        space: String,
        action: String,
        #[serde(rename = "promptText", default)]
        prompt_text: Option<String>,
        #[serde(default)]
        lease: Option<String>,
    },
    #[serde(rename = "policy")]
    Policy {
        space: String,
        #[serde(default)]
        dialogs: Option<String>,
        #[serde(rename = "dialogTimeoutMs", default)]
        dialog_timeout_ms: Option<u64>,
        #[serde(default)]
        popups: Option<String>,
        #[serde(default)]
        downloads: Option<String>,
        #[serde(rename = "downloadMaxBytes", default)]
        download_max_bytes: Option<u64>,
        #[serde(rename = "downloadQuotaBytes", default)]
        download_quota_bytes: Option<u64>,
        /// Spec 026: `deny` (default) | `allow` network interception (`route`).
        #[serde(default)]
        routes: Option<String>,
        /// Spec 027: `deny` (default) | `allow` restricted `evaluate`; `allow` needs the
        /// process switch `--allow-evaluate`. Never settable over MCP.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        evaluate: Option<String>,
        /// Spec 027: `allow` (default) | `deny` `state save/load`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        state: Option<String>,
        /// Spec 051 (H04): `deny` (default) | `allow` heap snapshots. Never over MCP.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        heap: Option<String>,
        /// Spec 052 (C10): `deny` (default) | `allow` signing in with stored credentials.
        /// Never over MCP.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        credentials: Option<String>,
        #[serde(default)]
        lease: Option<String>,
    },
    /// F35: arm the next file chooser with files under the uploads directory.
    /// An empty list disarms it.
    #[serde(rename = "upload")]
    Upload {
        space: String,
        files: Vec<String>,
        #[serde(default)]
        lease: Option<String>,
    },
    /// F31: on-demand recording of one space (`start`/`stop`/`status`); spec 019 adds
    /// `format` (webm/mp4), H.264 through the system ffmpeg and the action overlay.
    #[serde(rename = "record")]
    Record {
        space: String,
        action: String,
        #[serde(default)]
        fps: Option<u32>,
        #[serde(default)]
        format: Option<String>,
        #[serde(default)]
        codec: Option<String>,
        #[serde(rename = "maxDurationMs", default)]
        max_duration_ms: Option<u64>,
        #[serde(rename = "maxBytes", default)]
        max_bytes: Option<u64>,
        #[serde(default)]
        cursor: Option<bool>,
        #[serde(default)]
        actions: Option<bool>,
        /// Spec 019: `skip` (default) cuts idle pauses from the video, `keep` keeps them.
        #[serde(default)]
        idle: Option<String>,
        #[serde(rename = "idleThresholdMs", default)]
        idle_threshold_ms: Option<u64>,
        /// Spec 019: recording continues this long after `stop` (start default, stop override).
        #[serde(rename = "tailMs", default)]
        tail_ms: Option<u64>,
        #[serde(default)]
        lease: Option<String>,
    },
    #[serde(rename = "emulation")]
    Emulation {
        space: String,
        #[serde(default)]
        dpr: Option<f64>,
        #[serde(rename = "userAgent", default)]
        user_agent: Option<String>,
        #[serde(rename = "acceptLanguage", default)]
        accept_language: Option<String>,
        #[serde(default)]
        timezone: Option<String>,
        #[serde(rename = "colorScheme", default)]
        color_scheme: Option<String>,
        #[serde(rename = "reducedMotion", default)]
        reduced_motion: Option<String>,
        #[serde(default)]
        touch: Option<bool>,
        /// Spec 043 R05: review simulations (see `SIMULATIONS`).
        #[serde(rename = "forcedColors", default)]
        forced_colors: Option<String>,
        #[serde(default)]
        contrast: Option<String>,
        #[serde(rename = "reducedTransparency", default)]
        reduced_transparency: Option<String>,
        #[serde(rename = "visionDeficiency", default)]
        vision_deficiency: Option<String>,
        /// Spec 043 R05: simulation fields to remove (the rest of the emulation stays).
        #[serde(default)]
        clear: Vec<String>,
        /// Spec 026: `"offline"|"slow3g"|"fast3g"|"none"` or explicit conditions.
        #[serde(default)]
        network: Option<NetworkSpec>,
        #[serde(rename = "cpuThrottling", default)]
        cpu_throttling: Option<f64>,
        #[serde(default)]
        geolocation: Option<Geolocation>,
        #[serde(default)]
        permissions: Option<BTreeMap<String, String>>,
        #[serde(default)]
        reset: bool,
        #[serde(default)]
        lease: Option<String>,
    },
    #[serde(rename = "resources")]
    Resources {
        space: String,
        #[serde(default)]
        since: Option<u64>,
        #[serde(default)]
        cursor: u32,
        #[serde(default = "default_resource_limit")]
        limit: u32,
        #[serde(rename = "type", default)]
        resource_type: Option<String>,
        #[serde(default)]
        status: Option<i32>,
        #[serde(rename = "urlContains", default)]
        url_contains: Option<String>,
        #[serde(rename = "summaryOnly", default)]
        summary_only: bool,
    },
    #[serde(rename = "console")]
    Console {
        space: String,
        #[serde(default)]
        level: Option<String>,
        #[serde(default)]
        since: Option<u64>,
        #[serde(default = "default_console_limit")]
        limit: u32,
        #[serde(default)]
        clear: bool,
        /// Spec 051 (E02/E03): a local folder to read source maps and original sources
        /// from for the stacks of this reading (absolute; files directly in it).
        #[serde(
            rename = "sourceMaps",
            default,
            skip_serializing_if = "Option::is_none"
        )]
        source_maps: Option<SourceMapOptions>,
    },
    #[serde(rename = "assets")]
    Assets { space: String },
    #[serde(rename = "snapshot")]
    Snapshot {
        space: String,
        #[serde(default)]
        scope: Option<String>,
        #[serde(default)]
        role: Option<String>,
        #[serde(default)]
        text: Option<String>,
        #[serde(default = "default_snapshot_limit")]
        limit: u32,
        #[serde(rename = "maxDepth", default = "default_snapshot_depth")]
        max_depth: u32,
        #[serde(rename = "includeValues", default)]
        include_values: bool,
        #[serde(default)]
        cursor: u32,
        #[serde(rename = "crossOriginFrames", default)]
        cross_origin_frames: bool,
        #[serde(rename = "valueMaxChars", default = "default_snapshot_value_chars")]
        value_max_chars: u32,
        /// Spec 024: `dom` (default) or `ax`.
        #[serde(default)]
        mode: SnapshotMode,
        #[serde(rename = "interactiveOnly", default)]
        interactive_only: bool,
        #[serde(rename = "scopeRef", default)]
        scope_ref: Option<String>,
        #[serde(default)]
        delta: bool,
        #[serde(default)]
        since: Option<String>,
    },
    /// Spec 024: refs of the elements a locator matches (role + name, text or selector),
    /// without a full snapshot. Read-only.
    #[serde(rename = "find")]
    Find(FindElementsQuery),
    /// Full visible text of a scope (plain or Markdown), paged by character offset.
    #[serde(rename = "text")]
    Text(TextQuery),
    /// Serialized HTML of one block (selector or ref), stripped/redacted and paged.
    #[serde(rename = "html")]
    Html(HtmlQuery),
    /// Structured page metadata (SEO, head, robots, JSON-LD) with factual issue codes.
    #[serde(rename = "meta")]
    Meta(MetaQuery),
    /// Spec 008: print the whole document to `<artifacts>/pdf/<uuid>.pdf` (print pipeline).
    #[serde(rename = "pdf")]
    Pdf(PdfQuery),
    /// Spec 023: one deterministic assertion, retried until `timeoutMs`.
    #[serde(rename = "expect")]
    Expect(Box<ExpectQuery>),
    /// Spec 015: Canopy design tools (inspect, measure, rulers, grid, X-Ray, drawings…).
    #[serde(rename = "canopy")]
    Canopy(Box<CanopyQuery>),
    /// Spec 043: local accessibility/responsive audit of one space (read-only).
    #[serde(rename = "audit")]
    Audit(Box<AuditQuery>),
    /// Spec 043-A: responsive review groups (presets, members, leader, scroll/URL sync).
    /// Host-level: answered by `HostEngine`, never by the engine.
    #[serde(rename = "group")]
    Group(Box<GroupQuery>),
    /// Spec 053: hand the space to a person and get it back (host-level state; the engine
    /// only checks the lease of the agent side).
    #[serde(rename = "handoff")]
    Handoff(Box<HandoffQuery>),
    /// Spec 017: import cookies from an installed Chromium-based browser; list/clear the
    /// space's cookies (never values) and manage the default source.
    #[serde(rename = "cookies")]
    Cookies(Box<CookiesQuery>),
    /// Spec 019: output folders of screenshots/recordings/pdf/evidence and the default
    /// recording format, read and changed at runtime (host-level, no space, no lease).
    #[serde(rename = "artifacts")]
    Artifacts(Box<ArtifactsQuery>),
    /// Spec 042-B (C04): connections seen by the host; pause, resume or revoke one
    /// (host-level, no space, no lease; never over MCP).
    #[serde(rename = "connections")]
    Connections(Box<ConnectionsQuery>),
    /// Spec 042-B (C05): named persistent QA profiles (host-level: list, create, delete).
    #[serde(rename = "profiles")]
    Profiles(Box<ProfilesQuery>),
    /// Spec 026: per-space network interception rules (opt-in by `policy.routes`).
    #[serde(rename = "route")]
    Route(Box<RouteQuery>),
    /// Spec 026: HAR 1.2 export of the space's `resources` buffer (no bodies).
    #[serde(rename = "har")]
    Har(Box<HarQuery>),
    /// Spec 026: Chromium performance trace of one space with a summary.
    #[serde(rename = "trace")]
    Trace(Box<TraceQuery>),
    /// Spec 027: `localStorage`/`sessionStorage` of one origin and the IndexedDB listing.
    #[serde(rename = "storage")]
    Storage(Box<StorageQuery>),
    /// Spec 027: save or load a portable `nautaz.state/v1` file (cookies + localStorage).
    #[serde(rename = "state")]
    State(Box<StateQuery>),
    /// Spec 027: restricted JavaScript in an isolated world (double key, deny by default).
    #[serde(rename = "evaluate")]
    Evaluate(Box<EvaluateQuery>),
    /// Spec 051 (I04): performance insights of one space (read-only, no lease).
    #[serde(rename = "insights")]
    Insights(Box<InsightsQuery>),
    /// Spec 051 (H01/H02): JavaScript heap snapshots (`snapshot` needs `policy heap`).
    #[serde(rename = "heap")]
    Heap(Box<HeapQuery>),
    /// Spec 052 (C05–C10): sign in with a stored credential by name (`policy credentials`).
    #[serde(rename = "login")]
    Login(Box<LoginQuery>),
    /// Spec 052 (C03/C04): `credentials {action:"list"}`, names and origins only.
    #[serde(rename = "credentials")]
    Credentials(CredentialsQuery),
    /// F24: list the frame tree (ids, parent, redacted URL, origin, cross-origin flag).
    #[serde(rename = "frames")]
    Frames { space: String },
    /// F38: per-space evidence timeline (start/stop/status/export).
    #[serde(rename = "evidence")]
    Evidence {
        space: String,
        action: String,
        #[serde(rename = "captureFrames", default)]
        capture_frames: bool,
        #[serde(rename = "maxEntries", default)]
        max_entries: Option<u32>,
        #[serde(rename = "maxFrames", default)]
        max_frames: Option<u32>,
        #[serde(rename = "maxFrameBytes", default)]
        max_frame_bytes: Option<u64>,
        /// Spec 050 (V01): visible text + compact AX rows after each mutating command.
        #[serde(
            rename = "captureSnapshots",
            default,
            skip_serializing_if = "std::ops::Not::not"
        )]
        capture_snapshots: bool,
        #[serde(
            rename = "maxSnapshots",
            default,
            skip_serializing_if = "Option::is_none"
        )]
        max_snapshots: Option<u32>,
        #[serde(
            rename = "maxSnapshotBytes",
            default,
            skip_serializing_if = "Option::is_none"
        )]
        max_snapshot_bytes: Option<u64>,
        #[serde(default)]
        lease: Option<String>,
        /// Spec 044-A: `export`/`exportPreview` report options (absent = the 038 export).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        format: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        profile: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        locale: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        exclude: Option<Vec<String>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sections: Option<serde_json::Value>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expect: Option<String>,
        #[serde(
            rename = "maxHtmlBytes",
            default,
            skip_serializing_if = "Option::is_none"
        )]
        max_html_bytes: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        brand: Option<serde_json::Value>,
        /// Spec 044-C: compare lab metrics with this earlier exported evidence session.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        compare: Option<String>,
    },
    #[serde(rename = "wait")]
    Wait {
        space: String,
        condition: WaitCondition,
        #[serde(rename = "timeoutMs", default = "default_timeout_ms")]
        timeout_ms: u64,
        #[serde(rename = "pollMs", default)]
        poll_ms: Option<u64>,
    },
    #[serde(rename = "plan")]
    Plan {
        space: String,
        #[serde(default)]
        lease: Option<String>,
        #[serde(rename = "deadlineMs", default = "default_plan_deadline")]
        deadline_ms: u64,
        #[serde(rename = "stopOnError", default = "default_true")]
        stop_on_error: bool,
        #[serde(default)]
        variables: BTreeMap<String, String>,
        steps: Vec<PlanStep>,
        /// Spec 027: opt-in for `evaluate` steps (the space policy must allow it too).
        #[serde(
            rename = "allowEvaluate",
            default,
            skip_serializing_if = "std::ops::Not::not"
        )]
        allow_evaluate: bool,
    },
    #[serde(rename = "act")]
    Act {
        space: String,
        action: ActAction,
        #[serde(default)]
        wait: Option<WaitCondition>,
        #[serde(rename = "timeoutMs", default = "default_timeout_ms")]
        timeout_ms: u64,
        #[serde(default)]
        include: ActInclude,
        #[serde(default)]
        lease: Option<String>,
    },
    /// Desktop mosaic: maximize one space, restore the grid or report the mode.
    /// Presentation only unless `fitViewport:true` (lease-gated); no-op without desktop.
    #[serde(rename = "layout")]
    Layout {
        action: String,
        #[serde(default)]
        space: Option<String>,
        #[serde(rename = "fitViewport", default)]
        fit_viewport: Option<bool>,
        #[serde(default)]
        lease: Option<String>,
    },
    #[serde(rename = "shutdown")]
    Shutdown,
}
impl Command {
    /// Spec 044-A: the report options of `evidence` (`None` for other commands).
    pub fn report_export_request(&self) -> Option<ReportExportRequest> {
        match self {
            Self::Evidence {
                format,
                profile,
                locale,
                exclude,
                sections,
                expect,
                max_html_bytes,
                brand,
                compare,
                ..
            } => Some(ReportExportRequest {
                format: format.clone(),
                profile: profile.clone(),
                locale: locale.clone(),
                exclude: exclude.clone(),
                sections: sections.clone(),
                expect: expect.clone(),
                max_html_bytes: *max_html_bytes,
                brand: brand.clone(),
                compare: compare.clone(),
            }),
            _ => None,
        }
    }

    pub fn validate(&self) -> Result<(), CommandError> {
        match self {
            Self::Create {
                viewport,
                profile,
                name,
                reuse,
                engine,
                engine_build,
            } => {
                viewport.validate()?;
                if let Some(engine) = engine {
                    parse_engine(engine)?;
                }
                if engine_build.is_some() && engine.is_none() {
                    return Err(CommandError::invalid_argument("engineBuild needs engine"));
                }
                if let Some(profile) = profile {
                    validate_qa_profile_name(profile)?;
                }
                match name {
                    Some(name) => validate_space_name(name)?,
                    None if *reuse => {
                        return Err(CommandError::invalid_argument("reuse needs a name"));
                    }
                    None => {}
                }
            }
            Self::Handoff(query) => query.validate()?,
            Self::Resize { viewport, .. } => viewport.validate()?,
            Self::Navigate { url, .. } => validate_navigation_url(url)?,
            Self::Type {
                text,
                reference,
                revision,
                ..
            } => {
                validate_text(text)?;
                validate_optional_reference(reference, *revision)?;
            }
            Self::Fill {
                text,
                credential,
                field,
                reference,
                revision,
                ..
            } => {
                validate_fill_source(
                    text.as_deref(),
                    credential.as_deref(),
                    *field,
                    reference.as_deref(),
                )?;
                validate_optional_reference(reference, *revision)?;
            }
            Self::Clear {
                reference,
                revision,
                ..
            } => validate_optional_reference(reference, *revision)?,
            Self::Press { key, .. } => {
                KeyChord::parse(key)?;
            }
            Self::Click {
                x,
                y,
                reference,
                revision,
                click_count,
                locator,
                ..
            } => {
                validate_pointer_target(*x, *y, reference, *revision, locator.as_ref())?;
                if !(1..=3).contains(click_count) {
                    return Err(CommandError::invalid_argument("clickCount must be 1..=3"));
                }
            }
            Self::Hover {
                x,
                y,
                reference,
                revision,
                locator,
                ..
            } => validate_pointer_target(*x, *y, reference, *revision, locator.as_ref())?,
            Self::MouseMove { x, y, .. } => validate_viewport_point(*x, *y)?,
            Self::Wheel {
                x,
                y,
                delta_x,
                delta_y,
                ..
            } => {
                validate_viewport_point(*x, *y)?;
                if delta_x.unsigned_abs() > 10_000 || delta_y.unsigned_abs() > 10_000 {
                    return Err(CommandError::invalid_argument("wheel delta exceeds 10000"));
                }
            }
            Self::Drag {
                from,
                to,
                steps,
                revision,
                ..
            } => {
                validate_drag_point(from)?;
                validate_drag_point(to)?;
                if !(1..=64).contains(steps) {
                    return Err(CommandError::invalid_argument("steps must be 1..=64"));
                }
                if revision.is_some() && from.reference.is_none() && to.reference.is_none() {
                    return Err(CommandError::invalid_argument(
                        "revision requires at least one ref in drag",
                    ));
                }
            }
            Self::Touch { gesture, .. } => gesture.validate()?,
            Self::Select {
                reference,
                value,
                label,
                ..
            } => {
                validate_reference(reference)?;
                let has_value = value.as_deref().is_some_and(|value| !value.is_empty());
                let has_label = label.as_deref().is_some_and(|label| !label.is_empty());
                if has_value == has_label {
                    return Err(CommandError::invalid_argument(
                        "select requires exactly one of value or label",
                    ));
                }
                for option in [value, label].into_iter().flatten() {
                    if option.len() > 1_000 {
                        return Err(CommandError::invalid_argument("select option is too long"));
                    }
                }
            }
            Self::ScrollTo {
                x,
                y,
                reference,
                edge,
                revision,
                locator,
                ..
            } => {
                if let Some(locator) = locator {
                    validate_target_locator(locator)?;
                    if reference.is_some()
                        || revision.is_some()
                        || x.is_some()
                        || y.is_some()
                        || edge.is_some()
                    {
                        return Err(CommandError::invalid_argument(
                            "scrollTo locator cannot be combined with ref/revision/x/y/edge",
                        ));
                    }
                }
                validate_optional_reference(reference, *revision)?;
                if reference.is_some() && (x.is_some() || y.is_some() || edge.is_some()) {
                    return Err(CommandError::invalid_argument(
                        "scrollTo ref cannot be combined with x/y/edge",
                    ));
                }
                if edge.is_some() && (x.is_some() || y.is_some()) {
                    return Err(CommandError::invalid_argument(
                        "scrollTo edge cannot be combined with x/y",
                    ));
                }
                if reference.is_none()
                    && locator.is_none()
                    && edge.is_none()
                    && x.is_none()
                    && y.is_none()
                {
                    return Err(CommandError::invalid_argument(
                        "scrollTo requires ref, locator, edge, x or y",
                    ));
                }
                for coordinate in [x, y].into_iter().flatten() {
                    if *coordinate < 0 {
                        return Err(CommandError::invalid_argument(
                            "scrollTo coordinates must be >= 0",
                        ));
                    }
                }
            }
            Self::ScrollBy { dx, dy, .. } => {
                if dx.unsigned_abs() > 10_000 || dy.unsigned_abs() > 10_000 {
                    return Err(CommandError::invalid_argument(
                        "scrollBy delta exceeds 10000",
                    ));
                }
            }
            Self::Snapshot { .. } => {
                if let Some(query) = self.snapshot_query() {
                    query.validate()?;
                }
            }
            Self::Find(query) => {
                require_command_space(&query.space, &query.as_var)?;
                query.validate()?;
            }
            Self::Text(query) => {
                require_command_space(&query.space, &query.as_var)?;
                query.validate()?;
            }
            Self::Html(query) => {
                require_command_space(&query.space, &query.as_var)?;
                query.validate()?;
            }
            Self::Meta(query) => {
                require_command_space(&query.space, &query.as_var)?;
                query.validate()?;
            }
            Self::Pdf(query) => {
                require_command_space(&query.space, &query.as_var)?;
                query.validate()?;
            }
            Self::Expect(query) => {
                require_command_space(&query.space, &query.as_var)?;
                query.validate()?;
            }
            Self::Canopy(query) => {
                require_command_space(&query.space, &query.as_var)?;
                query.validate()?;
            }
            Self::Audit(query) => query.validate()?,
            Self::Group(query) => query.validate()?,
            Self::Cookies(query) => query.validate()?,
            Self::Artifacts(query) => query.validate()?,
            Self::Connections(query) => query.validate()?,
            Self::Profiles(query) => query.validate()?,
            Self::Route(query) => query.validate()?,
            Self::Har(query) => query.validate()?,
            Self::Trace(query) => query.validate()?,
            Self::Storage(query) => query.validate()?,
            Self::State(query) => query.validate()?,
            Self::Evaluate(query) => {
                require_command_space(&query.space, &query.as_var)?;
                query.validate()?;
            }
            Self::Insights(query) => query.validate()?,
            Self::Heap(query) => query.validate()?,
            Self::Login(query) => query.validate()?,
            Self::Credentials(query) => query.validate()?,
            Self::Wait {
                condition,
                timeout_ms,
                poll_ms,
                ..
            } => {
                // Spec 053 (H04): a person may take up to 30 minutes.
                if matches!(condition, WaitCondition::Handoff) {
                    validate_handoff_wait_timeout(*timeout_ms)?;
                } else {
                    validate_timeout(*timeout_ms)?;
                }
                if let Some(poll) = poll_ms
                    && !(10..=2_000).contains(poll)
                {
                    return Err(CommandError::invalid_argument("pollMs must be 10..=2000"));
                }
                condition.validate()?;
            }
            Self::Act {
                action,
                wait,
                timeout_ms,
                ..
            } => {
                validate_timeout(*timeout_ms)?;
                action.validate()?;
                if let Some(condition) = wait {
                    condition.validate()?;
                }
            }
            Self::Claim { owner, ttl_ms, .. } => {
                if owner.trim().is_empty() || owner.len() > 200 {
                    return Err(CommandError::invalid_argument(
                        "lease owner must be 1..=200 bytes",
                    ));
                }
                if !(1..=MAX_LEASE_TTL_MS).contains(ttl_ms) {
                    return Err(CommandError::invalid_argument(format!(
                        "lease ttlMs must be 1..={MAX_LEASE_TTL_MS}"
                    )));
                }
            }
            Self::Release { lease, .. } => {
                if lease.is_empty() {
                    return Err(CommandError::invalid_argument(
                        "lease token cannot be empty",
                    ));
                }
            }
            Self::Activity {
                space,
                limit,
                since,
                kinds,
                from,
            } => {
                if space.is_empty() || space.len() > 128 {
                    return Err(CommandError::invalid_argument(
                        "activity space must be 1-128 characters",
                    ));
                }
                ActivityQuery::new(*limit, *since, kinds.clone())?.with_from(from.clone())?;
            }
            Self::Memory { space: Some(space) } if space.is_empty() || space.len() > 128 => {
                return Err(CommandError::invalid_argument(
                    "memory space must be 1-128 characters",
                ));
            }
            Self::Cancel { space, reason } => {
                if let Some(space) = space
                    && (space.is_empty() || space.len() > 128)
                {
                    return Err(CommandError::invalid_argument(
                        "cancel space must be non-empty and at most 128 bytes",
                    ));
                }
                if reason.as_ref().is_some_and(|reason| reason.len() > 1024) {
                    return Err(CommandError::invalid_argument(
                        "cancel reason must be at most 1024 bytes",
                    ));
                }
            }
            Self::Crux {
                url,
                origin,
                form_factor,
                metrics,
                allow_internal,
            } => {
                CruxRequest::new(
                    url.clone(),
                    origin.clone(),
                    form_factor,
                    metrics.clone(),
                    *allow_internal,
                )?;
            }
            Self::Metrics { scope, limit, .. } => {
                validate_metric_scope(scope)?;
                if !(1..=MAX_METRICS_LIMIT).contains(limit) {
                    return Err(CommandError::invalid_argument(format!(
                        "metrics limit must be 1..={MAX_METRICS_LIMIT}"
                    )));
                }
            }
            Self::Consent {
                action,
                reference,
                selector,
                text,
                accept_marketing,
                ..
            } => validate_consent(
                action,
                reference.as_deref(),
                selector.as_deref(),
                text.as_deref(),
                *accept_marketing,
            )?,
            Self::Dialog {
                action,
                prompt_text,
                ..
            } => {
                validate_dialog_answer(action, prompt_text.as_deref())?;
            }
            Self::Policy {
                dialogs,
                dialog_timeout_ms,
                popups,
                downloads,
                download_max_bytes,
                download_quota_bytes,
                routes,
                evaluate,
                state,
                heap,
                credentials,
                ..
            } => {
                if let Some(heap) = heap {
                    HeapPolicy::parse(heap)?;
                }
                if let Some(credentials) = credentials {
                    CredentialsPolicy::parse(credentials)?;
                }
                if let Some(routes) = routes {
                    RoutePolicy::parse(routes)?;
                }
                if let Some(evaluate) = evaluate {
                    EvaluatePolicy::parse(evaluate)?;
                }
                if let Some(state) = state {
                    StatePolicy::parse(state)?;
                }
                let only_routes = (routes.is_some()
                    || evaluate.is_some()
                    || state.is_some()
                    || heap.is_some()
                    || credentials.is_some())
                    && dialogs.is_none()
                    && dialog_timeout_ms.is_none()
                    && popups.is_none()
                    && downloads.is_none()
                    && download_max_bytes.is_none()
                    && download_quota_bytes.is_none();
                if !only_routes {
                    validate_policy_patch(
                        dialogs.as_deref(),
                        *dialog_timeout_ms,
                        popups.as_deref(),
                        downloads.as_deref(),
                        *download_max_bytes,
                        *download_quota_bytes,
                    )?;
                }
            }
            Self::Upload { files, .. } => validate_upload_request(files)?,
            Self::Evidence {
                action,
                capture_frames,
                max_entries,
                max_frames,
                max_frame_bytes,
                capture_snapshots,
                max_snapshots,
                max_snapshot_bytes,
                ..
            } => {
                validate_evidence(
                    action,
                    *capture_frames,
                    *max_entries,
                    *max_frames,
                    *max_frame_bytes,
                )?;
                validate_evidence_snapshots(
                    action,
                    *capture_snapshots,
                    *max_snapshots,
                    *max_snapshot_bytes,
                )?;
                let request = self.report_export_request().unwrap_or_default();
                if !request.is_empty() && !matches!(action.as_str(), "export" | "exportPreview") {
                    return Err(CommandError::invalid_argument(
                        "format/profile/locale/exclude/sections/expect/maxHtmlBytes/brand/compare are only valid with export or exportPreview",
                    ));
                }
                if matches!(action.as_str(), "export" | "exportPreview") {
                    parse_report_export_options(action, &request)?;
                }
            }
            Self::Record { action, .. } => {
                // Built-in defaults: the saved ones are applied by the engine (spec 019).
                parse_record_request(action, self.record_params(), RecordDefaults::default())?;
            }
            Self::Emulation {
                dpr,
                user_agent,
                accept_language,
                timezone,
                color_scheme,
                reduced_motion,
                touch,
                forced_colors,
                contrast,
                reduced_transparency,
                vision_deficiency,
                clear,
                network,
                cpu_throttling,
                geolocation,
                permissions,
                reset,
                ..
            } => {
                let patch = EmulationState {
                    dpr: *dpr,
                    user_agent: user_agent.clone(),
                    accept_language: accept_language.clone(),
                    timezone: timezone.clone(),
                    color_scheme: color_scheme.clone(),
                    reduced_motion: reduced_motion.clone(),
                    touch: *touch,
                    forced_colors: forced_colors.clone(),
                    contrast: contrast.clone(),
                    reduced_transparency: reduced_transparency.clone(),
                    vision_deficiency: vision_deficiency.clone(),
                    ..Default::default()
                };
                let environment = EnvironmentPatch {
                    network: network.clone(),
                    cpu_throttling: *cpu_throttling,
                    geolocation: *geolocation,
                    permissions: permissions.clone(),
                };
                validate_emulation_clear(&patch, clear, *reset)?;
                // A clear-only request needs no other field.
                if clear.is_empty() || !patch.is_empty() || !environment.is_empty() {
                    validate_emulation_request(&patch, &environment, *reset)?;
                }
            }
            Self::Resources {
                limit,
                resource_type,
                url_contains,
                ..
            } => {
                if !(1..=MAX_RESOURCE_LIMIT).contains(limit) {
                    return Err(CommandError::invalid_argument(format!(
                        "resources limit must be 1..={MAX_RESOURCE_LIMIT}"
                    )));
                }
                if resource_type
                    .as_deref()
                    .is_some_and(|value| value.trim().is_empty())
                {
                    return Err(CommandError::invalid_argument(
                        "resources type cannot be empty",
                    ));
                }
                if url_contains
                    .as_deref()
                    .is_some_and(|value| value.len() > 500)
                {
                    return Err(CommandError::invalid_argument(
                        "resources urlContains exceeds 500 bytes",
                    ));
                }
            }
            Self::Console {
                level,
                limit,
                source_maps,
                ..
            } => {
                if let Some(options) = source_maps {
                    options.validate()?;
                }
                if !(1..=MAX_CONSOLE_MESSAGES as u32).contains(limit) {
                    return Err(CommandError::invalid_argument(format!(
                        "console limit must be 1..={MAX_CONSOLE_MESSAGES}"
                    )));
                }
                if let Some(level) = level
                    && !matches!(
                        level.to_ascii_lowercase().as_str(),
                        "debug" | "log" | "info" | "warning" | "error" | "verbose" | "fatal"
                    )
                {
                    return Err(CommandError::invalid_argument(format!(
                        "unknown console level {level:?}"
                    )));
                }
            }
            Self::Assets { .. } | Self::Frames { .. } => {}
            Self::Screenshot {
                mode,
                reference,
                revision,
                clip,
                format,
                min_generation,
                ..
            } => {
                if !format.eq_ignore_ascii_case("png") {
                    return Err(CommandError::unsupported_format(format));
                }
                match mode {
                    CaptureMode::Viewport => {
                        if reference.is_some() || revision.is_some() || clip.is_some() {
                            return Err(CommandError::invalid_argument(
                                "viewport capture does not accept ref, revision or clip",
                            ));
                        }
                    }
                    CaptureMode::FullPage => {
                        if reference.is_some() || revision.is_some() || clip.is_some() {
                            return Err(CommandError::invalid_argument(
                                "fullPage capture does not accept ref, revision or clip",
                            ));
                        }
                        if min_generation.is_some() {
                            return Err(CommandError::invalid_argument(
                                "minGeneration is only supported for viewport captures",
                            ));
                        }
                    }
                    CaptureMode::Element => {
                        if clip.is_some() {
                            return Err(CommandError::invalid_argument(
                                "element capture does not accept clip",
                            ));
                        }
                        if min_generation.is_some() {
                            return Err(CommandError::invalid_argument(
                                "minGeneration is only supported for viewport captures",
                            ));
                        }
                        let Some(reference) = reference else {
                            return Err(CommandError::invalid_argument(
                                "element capture requires ref",
                            ));
                        };
                        validate_reference(reference)?;
                    }
                    CaptureMode::Clip => {
                        if reference.is_some() || revision.is_some() {
                            return Err(CommandError::invalid_argument(
                                "clip capture does not accept ref or revision",
                            ));
                        }
                        if min_generation.is_some() {
                            return Err(CommandError::invalid_argument(
                                "minGeneration is only supported for viewport captures",
                            ));
                        }
                        let Some(clip) = clip else {
                            return Err(CommandError::invalid_argument(
                                "clip capture requires clip",
                            ));
                        };
                        clip.validate()?;
                    }
                }
            }
            Self::Plan {
                deadline_ms,
                stop_on_error: _,
                variables,
                steps,
                allow_evaluate,
                ..
            } => {
                // Spec 027 R13: evaluate steps only with the plan's explicit opt-in.
                if let Some(index) = steps
                    .iter()
                    .position(|step| matches!(step, PlanStep::Evaluate(_)))
                    && !allow_evaluate
                {
                    return Err(CommandError::invalid_argument(format!(
                        "plan step {index} is evaluate: set allowEvaluate:true on the plan (the space policy and the process switch must allow evaluate too)"
                    )));
                }
                if !(1..=MAX_PLAN_DEADLINE_MS).contains(deadline_ms) {
                    return Err(CommandError::invalid_argument(format!(
                        "plan deadlineMs must be 1..={MAX_PLAN_DEADLINE_MS}"
                    )));
                }
                if steps.is_empty() || steps.len() > MAX_PLAN_STEPS {
                    return Err(CommandError::invalid_argument(format!(
                        "plan requires 1..={MAX_PLAN_STEPS} steps"
                    )));
                }
                if variables.len() > MAX_PLAN_VARIABLES {
                    return Err(CommandError::invalid_argument(format!(
                        "plan variables exceed {MAX_PLAN_VARIABLES}"
                    )));
                }
                for (name, value) in variables {
                    validate_variable_name(name)?;
                    if value.len() > 10_000 {
                        return Err(CommandError::invalid_argument(format!(
                            "plan variable {name:?} exceeds 10000 bytes"
                        )));
                    }
                }
                for step in steps {
                    step.validate()?;
                }
            }
            Self::Layout {
                action,
                space,
                fit_viewport,
                ..
            } => {
                parse_layout_request(action, space.as_deref(), *fit_viewport)?;
            }
            Self::Scroll { delta_y, .. } if delta_y.unsigned_abs() > 10000 => {
                return Err("Scroll exceeds limit".into());
            }
            _ => {}
        }
        Ok(())
    }
    /// Spec 024: the query of a `snapshot` command (`None` for other commands).
    pub fn snapshot_query(&self) -> Option<SnapshotQuery> {
        match self {
            Self::Snapshot {
                scope,
                role,
                text,
                limit,
                max_depth,
                include_values,
                cursor,
                cross_origin_frames,
                value_max_chars,
                mode,
                interactive_only,
                scope_ref,
                delta,
                since,
                ..
            } => Some(SnapshotQuery {
                scope: scope.clone(),
                role: role.clone(),
                text: text.clone(),
                limit: *limit,
                max_depth: *max_depth,
                include_values: *include_values,
                cursor: *cursor,
                cross_origin_frames: *cross_origin_frames,
                value_max_chars: *value_max_chars,
                mode: *mode,
                interactive_only: *interactive_only,
                scope_ref: scope_ref.clone(),
                delta: *delta,
                since: since.clone(),
            }),
            _ => None,
        }
    }
    /// Mutating commands are gated only when a lease is active. Claim/release and read-only
    /// commands are never gated.
    pub fn requires_lease(&self) -> bool {
        !matches!(
            self,
            Self::Capabilities
                | Self::List
                | Self::Create { .. }
                | Self::Status { .. }
                | Self::Screenshot { .. }
                | Self::Cancel { .. }
                | Self::Crux { .. }
                | Self::Memory { .. }
                | Self::Activity { .. }
                | Self::Artifacts(_)
                | Self::Connections(_)
                | Self::Profiles(_)
                | Self::Metrics { .. }
                | Self::Resources { .. }
                | Self::Console { .. }
                | Self::Assets { .. }
                | Self::Frames { .. }
                | Self::Snapshot { .. }
                | Self::Find(_)
                | Self::Audit(_)
                | Self::Insights(_)
                | Self::Credentials(_)
                | Self::Group(_)
                | Self::Text(_)
                | Self::Html(_)
                | Self::Meta(_)
                | Self::Wait { .. }
                | Self::Claim { .. }
                | Self::Release { .. }
                | Self::Shutdown
        ) && !matches!(self, Self::Evidence { action, .. } if action == "status" || action == "exportPreview")
            && !matches!(self, Self::Layout { action, fit_viewport, .. }
                if !layout_requires_lease(action, *fit_viewport))
            && !matches!(self, Self::Canopy(query) if !query.requires_lease())
            && !matches!(self, Self::Expect(query) if !query.requires_lease())
            && !matches!(self, Self::Cookies(query) if !query.requires_lease())
            && !matches!(self, Self::Route(query) if !query.requires_lease())
            && !matches!(self, Self::Trace(query) if !query.requires_lease())
            && !matches!(self, Self::Har(_))
            && !matches!(self, Self::Storage(query) if !query.requires_lease())
            && !matches!(self, Self::State(query) if !query.requires_lease())
            && !matches!(self, Self::Heap(query) if !query.requires_lease())
            && !matches!(self, Self::Handoff(query) if !query.requires_lease())
    }
    /// Spec 019: the wire options of a `record` command (`None` for other commands).
    pub fn record_params(&self) -> RecordParams<'_> {
        match self {
            Self::Record {
                fps,
                format,
                codec,
                max_duration_ms,
                max_bytes,
                cursor,
                actions,
                idle,
                idle_threshold_ms,
                tail_ms,
                ..
            } => RecordParams {
                fps: *fps,
                format: format.as_deref(),
                codec: codec.as_deref(),
                max_duration_ms: *max_duration_ms,
                max_bytes: *max_bytes,
                cursor: *cursor,
                actions: *actions,
                idle: idle.as_deref(),
                idle_threshold_ms: *idle_threshold_ms,
                tail_ms: *tail_ms,
            },
            _ => RecordParams::default(),
        }
    }
    pub fn lease_token(&self) -> Option<&str> {
        match self {
            Self::Close { lease, .. }
            | Self::Navigate { lease, .. }
            | Self::Resize { lease, .. }
            | Self::Click { lease, .. }
            | Self::Type { lease, .. }
            | Self::Press { lease, .. }
            | Self::Fill { lease, .. }
            | Self::Clear { lease, .. }
            | Self::Hover { lease, .. }
            | Self::MouseMove { lease, .. }
            | Self::Wheel { lease, .. }
            | Self::Drag { lease, .. }
            | Self::Touch { lease, .. }
            | Self::Select { lease, .. }
            | Self::ScrollTo { lease, .. }
            | Self::ScrollBy { lease, .. }
            | Self::Back { lease, .. }
            | Self::Forward { lease, .. }
            | Self::Reload { lease, .. }
            | Self::Consent { lease, .. }
            | Self::Dialog { lease, .. }
            | Self::Policy { lease, .. }
            | Self::Upload { lease, .. }
            | Self::Evidence { lease, .. }
            | Self::Record { lease, .. }
            | Self::Emulation { lease, .. }
            | Self::Scroll { lease, .. }
            | Self::Plan { lease, .. }
            | Self::Act { lease, .. }
            | Self::Layout { lease, .. } => lease.as_deref(),
            Self::Pdf(query) => query.lease.as_deref(),
            Self::Expect(query) => query.lease.as_deref(),
            Self::Canopy(query) => query.lease.as_deref(),
            Self::Cookies(query) => query.lease.as_deref(),
            Self::Route(query) => query.lease.as_deref(),
            Self::Trace(query) => query.lease.as_deref(),
            Self::Storage(query) => query.lease.as_deref(),
            Self::State(query) => query.lease.as_deref(),
            Self::Evaluate(query) => query.lease.as_deref(),
            Self::Heap(query) => query.lease.as_deref(),
            Self::Login(query) => query.lease.as_deref(),
            Self::Handoff(query) => query.lease.as_deref(),
            _ => None,
        }
    }
}
fn default_lease_ttl() -> u64 {
    DEFAULT_LEASE_TTL_MS
}
fn default_plan_deadline() -> u64 {
    DEFAULT_PLAN_DEADLINE_MS
}
pub(crate) fn default_capture_format() -> String {
    "png".to_string()
}
fn default_resource_limit() -> u32 {
    DEFAULT_RESOURCE_LIMIT
}
fn default_console_limit() -> u32 {
    100
}
fn default_crux_form_factor() -> String {
    "PHONE".to_string()
}
fn default_metric_scope() -> String {
    "all".to_string()
}
fn default_metrics_limit() -> u32 {
    DEFAULT_METRICS_LIMIT
}
fn default_true() -> bool {
    true
}
/// `text`/`html`/`meta` share their parameter structs with plan steps: as a command they
/// need a `space` and never take `as`.
fn require_command_space(space: &str, as_var: &Option<String>) -> Result<(), CommandError> {
    if space.is_empty() {
        return Err(CommandError::invalid_argument("space is required"));
    }
    if as_var.is_some() {
        return Err(CommandError::invalid_argument(
            "`as` is only valid inside a plan step",
        ));
    }
    Ok(())
}
/// The space of a per-space command, from its wire shape.
pub fn content_command_space(command: &Command) -> Option<&str> {
    match command {
        Command::Find(query) => Some(&query.space),
        Command::Text(query) => Some(&query.space),
        Command::Html(query) => Some(&query.space),
        Command::Meta(query) => Some(&query.space),
        Command::Pdf(query) => Some(&query.space),
        Command::Expect(query) => Some(&query.space),
        Command::Canopy(query) => Some(&query.space),
        Command::Audit(query) => Some(&query.space),
        Command::Cookies(query) => query.space.as_deref(),
        Command::Route(query) => Some(&query.space),
        Command::Har(query) => Some(&query.space),
        Command::Trace(query) => Some(&query.space),
        Command::Storage(query) => Some(&query.space),
        Command::State(query) => query.space(),
        Command::Evaluate(query) => Some(&query.space),
        Command::Insights(query) => Some(&query.space),
        Command::Heap(query) => Some(&query.space),
        Command::Login(query) => Some(&query.space),
        _ => None,
    }
}
fn validate_viewport_point(x: i32, y: i32) -> Result<(), CommandError> {
    if x < 0 || y < 0 {
        return Err(CommandError::invalid_argument("coordinates must be >= 0"));
    }
    Ok(())
}
fn validate_optional_reference(
    reference: &Option<String>,
    revision: Option<u64>,
) -> Result<(), CommandError> {
    if let Some(reference) = reference {
        validate_reference(reference)?;
    } else if revision.is_some() {
        return Err(CommandError::invalid_argument("revision requires a ref"));
    }
    Ok(())
}
pub(crate) fn validate_point_or_ref(
    x: Option<i32>,
    y: Option<i32>,
    reference: &Option<String>,
    revision: Option<u64>,
) -> Result<(), CommandError> {
    validate_optional_reference(reference, revision)?;
    match (reference, x, y) {
        (Some(_), None, None) => Ok(()),
        (Some(_), _, _) => Err(CommandError::invalid_argument(
            "use either ref or x/y, not both",
        )),
        (None, Some(x), Some(y)) => validate_viewport_point(x, y),
        _ => Err(CommandError::invalid_argument("x and y are required")),
    }
}
/// Spec 041 R3: a pointer target is exactly one of `ref` (+ `revision`), `x`/`y` or
/// `locator` (the shared locator of `find`/`expect`, resolved host-side to one visible
/// element; a `ref` goes in `ref`, not inside the locator).
pub(crate) fn validate_pointer_target(
    x: Option<i32>,
    y: Option<i32>,
    reference: &Option<String>,
    revision: Option<u64>,
    locator: Option<&Locator>,
) -> Result<(), CommandError> {
    let Some(locator) = locator else {
        return validate_point_or_ref(x, y, reference, revision);
    };
    validate_target_locator(locator)?;
    if reference.is_some() || revision.is_some() || x.is_some() || y.is_some() {
        return Err(CommandError::invalid_argument(
            "use exactly one of ref, x/y or locator",
        ));
    }
    Ok(())
}
pub(crate) fn validate_target_locator(locator: &Locator) -> Result<(), CommandError> {
    if locator.reference.is_some() || locator.revision.is_some() {
        return Err(CommandError::invalid_argument(
            "put a ref in `ref`, not inside `locator` (locator takes role/name, text or selector)",
        ));
    }
    locator.validate()
}
fn validate_drag_point(point: &DragPoint) -> Result<(), CommandError> {
    validate_pointer_target(
        point.x,
        point.y,
        &point.reference,
        None,
        point.locator.as_deref(),
    )
}
fn validate_timeout(timeout_ms: u64) -> Result<(), CommandError> {
    if !(1..=MAX_TIMEOUT_MS).contains(&timeout_ms) {
        return Err(CommandError::invalid_argument(format!(
            "timeoutMs must be 1..={MAX_TIMEOUT_MS}"
        )));
    }
    Ok(())
}
pub(crate) fn validate_navigation_url(url: &str) -> Result<(), CommandError> {
    let parsed = url::Url::parse(url).map_err(|_| "Invalid URL")?;
    if !["http", "https"].contains(&parsed.scheme())
        || !parsed.username().is_empty()
        || parsed.password().is_some()
    {
        return Err("Only HTTP(S) without credentials".into());
    }
    Ok(())
}
/// Text commands insert literal text, never control keys. Control characters are
/// rejected instead of being silently typed; use `press` for Enter/Tab/Escape.
pub(crate) fn validate_text(text: &str) -> Result<(), CommandError> {
    if text.len() > MAX_TEXT_BYTES {
        return Err(format!("Text exceeds {MAX_TEXT_BYTES} bytes").into());
    }
    if let Some(character) = text.chars().find(|c| c.is_ascii_control()) {
        return Err(CommandError::use_press(character));
    }
    Ok(())
}
