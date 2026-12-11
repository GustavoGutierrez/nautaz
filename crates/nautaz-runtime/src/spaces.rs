//! Internal browser space model and lease policy.
//!
//! These types are runtime state, not the wire contract: `status` is served through
//! [`StatusView`]. Keeping them out of `nautaz-protocol` prevents the protocol from
//! owning buffers, lease tokens and navigation bookkeeping.

use nautaz_protocol::{
    CommandError, ConsentTimeline, ConsoleBuffer, CookieSessions, DialogEvent, DownloadLedger,
    EmulationState, EventTimeline, FileChooserEvent, MAX_LEASE_TTL_MS, MAX_NAVIGATION_EVENTS,
    MAX_REDIRECTS, NavigationEvent, NavigationEventType, NetworkActivity, PagePolicies,
    PendingDialog, Phase, PopupEvent, RecordingStatus, ResourceBuffer, RouteEvent, RouteTable,
    SecretValues, SpaceMemory, StatusView, Viewport, redact_display_url, unix_time_ms,
    validate_reference,
};
use serde_json::Value;

#[derive(Debug, Clone)]
struct Lease {
    token: String,
    owner: String,
    expires_at_ms: u64,
}

/// Spec 033 (R1): the navigation facts of a space (see `SpaceState::navigation_facts`).
#[derive(Debug, Clone)]
pub struct NavigationFacts {
    phase: Phase,
    url: String,
    requested_url: String,
    title: String,
    error: Option<String>,
    redirects: Vec<String>,
    navigation_events: Vec<NavigationEvent>,
}

#[derive(Debug, Clone)]
pub struct SpaceState {
    pub id: String,
    pub viewport: Viewport,
    pub phase: Phase,
    /// URL last observed from CEF (address change / load end), not merely the request.
    pub url: String,
    pub error: Option<String>,
    pub cursor: Option<(i32, i32)>,
    /// Spec 016: last point of any agent pointer input (click, mouseMove, hover, wheel,
    /// drag). Only the window draws it (the agent cursor follows the agent's moves);
    /// `status.cursor` keeps its contract (last click) and this is never serialized.
    pub pointer: Option<(i32, i32)>,
    pub resources: ResourceBuffer,
    /// B05 pending requests and last activity for `wait networkQuiet`.
    pub network: NetworkActivity,
    pub console: ConsoleBuffer,
    /// B4: values known to be secret in this space (memory only; cleared on close).
    pub secrets: SecretValues,
    pub emulation: EmulationState,
    pub consent: ConsentTimeline,
    /// F36 per-space dialog/popup policies (children inherit the opener's).
    pub policies: PagePolicies,
    /// The JavaScript dialog currently blocking the page, if any.
    pub dialog: Option<PendingDialog>,
    pub dialog_events: EventTimeline<DialogEvent>,
    pub popup_events: EventTimeline<PopupEvent>,
    /// Space whose popup created this one (`window.opener` is not preserved).
    pub opener_space: Option<String>,
    /// F35 bounded download records and quota accounting.
    pub downloads: DownloadLedger,
    /// F35 canonical upload paths armed for the next file chooser.
    pub upload_armed: Option<Vec<std::path::PathBuf>>,
    pub file_chooser_events: EventTimeline<FileChooserEvent>,
    /// Spec 053: handoff transitions pushed by the host (evidence `handoff` events).
    pub handoff_events: EventTimeline<Value>,
    /// F31 latest recording view (active or last stopped), refreshed by the engine.
    pub recording: Option<RecordingStatus>,
    /// Spec 011: memory of the processes this space uses, refreshed by the engine.
    pub memory: SpaceMemory,
    /// Spec 017: cookie import sessions of this space (memory only; dropped on close).
    pub cookie_sessions: CookieSessions,
    /// Spec 042-B: QA profile of the space (persistent request context), if any.
    pub profile: Option<String>,
    /// Spec 052 (C13): the latest `login` with a stored credential (never a value).
    pub credential_session: Option<nautaz_protocol::CredentialSession>,
    /// Spec 024: the latest snapshot baselines for `delta` (memory only, never values).
    pub snapshot_baselines: nautaz_protocol::SnapshotBaselines,
    /// Spec 026: network interception rules (`policy.routes` must be `allow`).
    pub routes: RouteTable,
    /// Spec 026: intercepted requests (redacted URL, never a body).
    pub route_events: EventTimeline<RouteEvent>,
    /// Monotonic id: allocated exactly once per top-level navigation by a CEF callback.
    pub navigation_id: u64,
    /// Last URL requested by the `navigate` command. Click/form/back/forward/reload do not
    /// rewrite it.
    pub requested_url: String,
    pub title: String,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    /// Bounded redirect chain for the current navigation, captured from main-frame
    /// `on_before_browse(is_redirect=1)`.
    pub redirects: Vec<String>,
    /// Newest-last bounded navigation timeline.
    pub navigation_events: Vec<NavigationEvent>,
    /// A main-frame navigation was requested (command or on_before_browse) and no id has
    /// been allocated for it yet. Prevents duplicates when both callbacks race.
    navigation_requested: bool,
    /// A top-level navigation currently owns `navigation_id`.
    navigation_active: bool,
    /// A commit event was already appended for the current navigation.
    commit_recorded: bool,
    failed_navigation_id: Option<u64>,
    /// Redirects observed before `on_load_start` allocates the new navigation.
    pending_redirects: Vec<String>,
    snapshot_revision: u64,
    snapshot_navigation_id: u64,
    snapshot_known: bool,
    /// Spec 007: lowest ref number a new page registry may issue (monotonic per space).
    ref_floor: u64,
    lease: Option<Lease>,
}
impl SpaceState {
    pub fn new(viewport: Viewport) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            viewport,
            phase: Phase::Created,
            url: String::new(),
            error: None,
            cursor: None,
            pointer: None,
            resources: ResourceBuffer::default(),
            network: NetworkActivity::default(),
            console: ConsoleBuffer::default(),
            secrets: SecretValues::default(),
            emulation: EmulationState::default(),
            consent: ConsentTimeline::default(),
            policies: PagePolicies::default(),
            dialog: None,
            dialog_events: EventTimeline::default(),
            popup_events: EventTimeline::default(),
            opener_space: None,
            downloads: DownloadLedger::default(),
            upload_armed: None,
            file_chooser_events: EventTimeline::default(),
            handoff_events: EventTimeline::default(),
            recording: None,
            memory: SpaceMemory::default(),
            cookie_sessions: CookieSessions::default(),
            profile: None,
            credential_session: None,
            snapshot_baselines: nautaz_protocol::SnapshotBaselines::default(),
            routes: RouteTable::default(),
            route_events: EventTimeline::default(),
            navigation_id: 0,
            requested_url: String::new(),
            title: String::new(),
            can_go_back: false,
            can_go_forward: false,
            redirects: Vec::new(),
            navigation_events: Vec::new(),
            navigation_requested: false,
            navigation_active: false,
            commit_recorded: false,
            failed_navigation_id: None,
            pending_redirects: Vec::new(),
            snapshot_revision: 0,
            snapshot_navigation_id: 0,
            snapshot_known: false,
            ref_floor: 1,
            lease: None,
        }
    }
    /// State as JSON plus the generation of the latest painted frame (0 = none yet).
    ///
    /// Freshness protocol: read `frameGeneration` before an action, then wait for it to exceed
    /// that baseline and capture with `min_generation = baseline + 1`. CEF coalesces paints, so
    /// one action may yield a single frame: do not require more than one. The guarantee is only
    /// "a frame was painted after the baseline was read"; that frame may have been in flight and
    /// predate the action. For stability also wait until the generation stops changing, and prove
    /// the effect itself through the page (server callback, later DOM snapshot), not pixels.
    pub fn to_json(&self, frame_generation: u64) -> Value {
        self.to_json_at(frame_generation, unix_time_ms())
    }
    pub fn to_json_at(&self, frame_generation: u64, now_ms: u64) -> Value {
        serde_json::to_value(self.status_view(frame_generation, now_ms))
            .expect("StatusView serializes")
    }
    /// Explicit wire DTO for `status`. Internal fields (buffers, lease token, navigation
    /// bookkeeping) never cross this boundary.
    pub fn status_view(&self, frame_generation: u64, now_ms: u64) -> StatusView {
        let (owner, expires) = self.lease_status(now_ms);
        // B5: every URL leaves through the same redaction as `resources`, then the
        // value-based scrub of this space's tracked secrets.
        let url = |raw: &str| self.secrets.scrub(&redact_display_url(raw));
        let text = |raw: &str| self.secrets.scrub(raw);
        let mut dialog = self.dialog.clone();
        if let Some(dialog) = dialog.as_mut() {
            dialog.url = url(&dialog.url);
            dialog.message = text(&dialog.message);
            dialog.default_prompt = dialog.default_prompt.as_deref().map(text);
        }
        let mut dialog_events = self.dialog_events.events().to_vec();
        for event in &mut dialog_events {
            event.url = url(&event.url);
            event.message = text(&event.message);
        }
        let mut popup_events = self.popup_events.events().to_vec();
        for event in &mut popup_events {
            event.url = url(&event.url);
        }
        let mut route_events = self.route_events.events().to_vec();
        for event in &mut route_events {
            event.url = url(&event.url);
        }
        let mut navigation_events = self.navigation_events.clone();
        for event in &mut navigation_events {
            event.url = url(&event.url);
            event.title = event.title.as_deref().map(text);
            event.error = event.error.as_deref().map(text);
        }
        StatusView {
            can_go_back: self.can_go_back,
            can_go_forward: self.can_go_forward,
            consent_events: self.consent.events().to_vec(),
            consent_events_dropped: self.consent.dropped(),
            cookie_sessions: self.cookie_sessions.sessions().to_vec(),
            profile: self.profile.clone(),
            credential_session: self.credential_session.clone(),
            cursor: self.cursor,
            dialog,
            dialog_events,
            dialog_events_dropped: self.dialog_events.dropped(),
            download_bytes_used: self.downloads.used_bytes(),
            downloads: self.downloads.records().to_vec(),
            downloads_dropped: self.downloads.dropped(),
            emulation: self.emulation.clone(),
            error: self.error.as_deref().map(text),
            file_chooser_events: self.file_chooser_events.events().to_vec(),
            file_chooser_events_dropped: self.file_chooser_events.dropped(),
            frame_generation,
            handoff_events: {
                let mut events = self.handoff_events.events().to_vec();
                for event in &mut events {
                    self.secrets.scrub_value(event);
                }
                events
            },
            handoff_events_dropped: self.handoff_events.dropped(),
            id: self.id.clone(),
            lease_expires_at: expires,
            lease_owner: owner.map(str::to_string),
            memory: self.memory.view(now_ms),
            navigation_events,
            navigation_id: self.navigation_id,
            opener_space: self.opener_space.clone(),
            phase: self.phase.clone(),
            policies: self.policies,
            recording: self.recording.clone(),
            popup_events,
            popup_events_dropped: self.popup_events.dropped(),
            redirects: self.redirects.iter().map(|raw| url(raw)).collect(),
            requested_url: url(&self.requested_url),
            route_events,
            route_events_dropped: self.route_events.dropped(),
            routes: self.routes.status(self.policies.routes),
            title: text(&self.title),
            upload_armed: self
                .upload_armed
                .iter()
                .flatten()
                .map(|path| path.display().to_string())
                .collect(),
            url: url(&self.url),
            viewport: self.viewport.clone(),
        }
    }
    pub fn lease_status(&self, now_ms: u64) -> (Option<&str>, Option<u64>) {
        match &self.lease {
            Some(lease) if lease.expires_at_ms > now_ms => {
                (Some(lease.owner.as_str()), Some(lease.expires_at_ms))
            }
            _ => (None, None),
        }
    }
    /// Spec 053 (H07): the live lease token, for the host only (never serialized).
    pub fn lease_token(&self, now_ms: u64) -> Option<&str> {
        self.lease
            .as_ref()
            .filter(|lease| lease.expires_at_ms > now_ms)
            .map(|lease| lease.token.as_str())
    }
    /// Claim an opt-in lease. Returns the absolute expiry in Unix milliseconds. The token is
    /// returned only to the claimer and never serialized in status/list.
    pub fn claim_lease(
        &mut self,
        owner: &str,
        ttl_ms: u64,
        now_ms: u64,
        token: &str,
    ) -> Result<u64, CommandError> {
        if owner.trim().is_empty() || owner.len() > 200 {
            return Err(CommandError::invalid_argument(
                "lease owner must be 1..=200 bytes",
            ));
        }
        if !(1..=MAX_LEASE_TTL_MS).contains(&ttl_ms) {
            return Err(CommandError::invalid_argument(format!(
                "lease ttlMs must be 1..={MAX_LEASE_TTL_MS}"
            )));
        }
        if let Some(lease) = &self.lease
            && lease.expires_at_ms > now_ms
        {
            return Err(CommandError::lease_busy(&lease.owner));
        }
        let expires_at_ms = now_ms.saturating_add(ttl_ms);
        self.lease = Some(Lease {
            token: token.to_string(),
            owner: owner.to_string(),
            expires_at_ms,
        });
        Ok(expires_at_ms)
    }
    pub fn release_lease(&mut self, token: &str, now_ms: u64) -> Result<(), CommandError> {
        if self
            .lease
            .as_ref()
            .is_some_and(|lease| lease.expires_at_ms <= now_ms)
        {
            self.lease = None;
        }
        match &self.lease {
            Some(lease) if lease.token == token => {
                self.lease = None;
                Ok(())
            }
            _ => Err(CommandError::lease_mismatch()),
        }
    }
    /// Check the optional token before a mutation. If no lease is active (or it expired),
    /// mutations remain open, preserving pre-F20 behavior.
    pub fn check_lease(&mut self, token: Option<&str>, now_ms: u64) -> Result<(), CommandError> {
        if self
            .lease
            .as_ref()
            .is_some_and(|lease| lease.expires_at_ms <= now_ms)
        {
            self.lease = None;
        }
        match (&self.lease, token) {
            (None, _) => Ok(()),
            (Some(_), None) => Err(CommandError::lease_required()),
            (Some(lease), Some(token)) if lease.token == token => Ok(()),
            (Some(_), Some(_)) => Err(CommandError::lease_mismatch()),
        }
    }
    /// E3: typed `OUT_OF_VIEWPORT` (with the point and viewport) instead of a generic error.
    pub fn point(&self, x: i32, y: i32) -> Result<(), CommandError> {
        if x < 0 || y < 0 || x as u32 >= self.viewport.width || y as u32 >= self.viewport.height {
            Err(CommandError::new(
                "OUT_OF_VIEWPORT",
                format!(
                    "point ({x},{y}) is outside the {}x{} viewport",
                    self.viewport.width, self.viewport.height
                ),
            )
            .with_details(serde_json::json!({
                "point": {"x": x, "y": y},
                "viewport": {"width": self.viewport.width, "height": self.viewport.height}
            })))
        } else {
            Ok(())
        }
    }
    /// Record a `navigate` command. The navigation id is allocated by the first CEF start
    /// callback (`on_load_start` or `on_loading_state_change`), so a navigation that never
    /// starts does not consume an id. `url` keeps the last observed URL until CEF reports the
    /// new one; `requestedUrl` is the command intent.
    pub fn begin_navigation(&mut self, url: String) {
        self.requested_url = url;
        self.phase = Phase::Loading;
        self.error = None;
        self.cursor = None;
        self.pointer = None;
        self.navigation_requested = true;
        self.redirects.clear();
        self.pending_redirects.clear();
    }
    /// B7: CEF `on_render_process_terminated`. The page is gone: phase `crashed`, an error
    /// and a `fail` navigation event; probes fail fast until a navigation starts.
    pub fn observe_renderer_terminated(&mut self, reason: &str) {
        let error = format!("RENDERER_CRASHED: {reason}");
        self.navigation_active = false;
        self.navigation_requested = false;
        self.phase = Phase::Crashed;
        self.error = Some(error.clone());
        let title = self.optional_title();
        self.push_navigation_event(
            NavigationEventType::Fail,
            self.url.clone(),
            title,
            Some(error),
        );
    }
    /// B7: `Some(RENDERER_CRASHED)` while the renderer is dead.
    pub fn renderer_crashed(&self) -> Option<CommandError> {
        (self.phase == Phase::Crashed).then(|| {
            let reason = self
                .error
                .as_deref()
                .and_then(|error| error.strip_prefix("RENDERER_CRASHED: "))
                .unwrap_or("terminated");
            CommandError::renderer_crashed(reason)
        })
    }
    /// Main-frame `on_before_browse` with `is_redirect = false`: a new navigation is about to
    /// start, even if another one is still active.
    pub fn mark_navigation_requested(&mut self) {
        self.navigation_requested = true;
        self.error = None;
        self.redirects.clear();
        self.pending_redirects.clear();
    }
    /// Remember the page-side document revision that produced the latest snapshot refs.
    pub fn record_snapshot(&mut self, revision: u64) {
        self.snapshot_revision = revision;
        self.snapshot_navigation_id = self.navigation_id;
        self.snapshot_known = true;
    }
    /// Spec 007: a probe reported its registry's next ref number. The floor only grows, so
    /// a registry created for a new document never re-issues a number from an older one.
    pub fn observe_ref_next(&mut self, next: u64) {
        self.ref_floor = self.ref_floor.max(next);
    }
    /// Spec 007: first ref number a newly created page registry issues.
    pub fn ref_floor(&self) -> u64 {
        self.ref_floor
    }
    /// Host-side validation for a ref action that carries a revision. Page-side resolve also
    /// validates `isConnected` and the live document revision; this catches stale clients
    /// before any event is sent.
    pub fn validate_ref_revision(
        &self,
        reference: &str,
        revision: Option<u64>,
    ) -> Result<(), CommandError> {
        validate_reference(reference)?;
        if let Some(revision) = revision
            && (!self.snapshot_known
                || revision != self.snapshot_revision
                || self.snapshot_navigation_id != self.navigation_id)
        {
            return Err(CommandError::stale_reference(
                reference,
                revision,
                self.snapshot_revision,
            ));
        }
        Ok(())
    }
    /// Main-frame `on_load_start`. Allocates the navigation id unless this start belongs to
    /// the navigation already active (a redirect or a repeated callback).
    /// Spec 033 (R1): what a space shows of its navigation, saved before `state load`
    /// seeds `localStorage` through an internal page and put back afterwards, so the seed
    /// URL never shows up in `status`, the window or the navigation events.
    pub fn navigation_facts(&self) -> NavigationFacts {
        NavigationFacts {
            phase: self.phase.clone(),
            url: self.url.clone(),
            requested_url: self.requested_url.clone(),
            title: self.title.clone(),
            error: self.error.clone(),
            redirects: self.redirects.clone(),
            navigation_events: self.navigation_events.clone(),
        }
    }
    /// Puts back [`Self::navigation_facts`]. `navigation_id` keeps its value: ids stay
    /// monotonic, so a later navigation never reuses the seed's id.
    pub fn restore_navigation_facts(&mut self, facts: NavigationFacts) {
        self.phase = facts.phase;
        self.url = facts.url;
        self.requested_url = facts.requested_url;
        self.title = facts.title;
        self.error = facts.error;
        self.redirects = facts.redirects;
        self.navigation_events = facts.navigation_events;
        self.navigation_active = false;
        self.navigation_requested = false;
        self.commit_recorded = false;
        self.failed_navigation_id = None;
        self.pending_redirects.clear();
    }
    pub fn observe_navigation_start(&mut self, url: &str) {
        if url.is_empty() || url == "about:blank" {
            return;
        }
        if self.navigation_active && !self.navigation_requested {
            if self.url != url {
                self.url = url.to_string();
            }
            self.merge_pending_redirects();
            return;
        }
        self.start_navigation(url);
    }
    /// Main-frame address change. While a navigation is active this confirms its commit;
    /// while idle it is a same-document navigation (fragment/history) and gets its own id.
    pub fn observe_address_change(&mut self, url: &str) {
        if url.is_empty() || url == "about:blank" {
            return;
        }
        if self.navigation_active {
            self.url = url.to_string();
            self.ensure_commit();
            return;
        }
        if self.phase == Phase::Loading {
            // The command requested a document navigation but on_load_start has not arrived.
            self.start_navigation(url);
            self.ensure_commit();
            return;
        }
        if self.url == url {
            return;
        }
        self.navigation_id += 1;
        self.navigation_requested = false;
        self.failed_navigation_id = None;
        self.redirects.clear();
        self.url = url.to_string();
        let title = self.optional_title();
        self.push_navigation_event(NavigationEventType::Start, self.url.clone(), None, None);
        self.push_navigation_event(
            NavigationEventType::Commit,
            self.url.clone(),
            title.clone(),
            None,
        );
        self.push_navigation_event(NavigationEventType::Finish, self.url.clone(), title, None);
    }
    pub fn observe_title(&mut self, title: &str) {
        self.title = title.to_string();
        if self.navigation_active {
            self.ensure_commit();
        }
        if title.is_empty() {
            return;
        }
        // CEF may report the title after load_end; fill events that had no title yet.
        for event in self.navigation_events.iter_mut().filter(|event| {
            event.navigation_id == self.navigation_id
                && event.event_type != NavigationEventType::Fail
                && event.title.is_none()
        }) {
            event.title = Some(title.to_string());
        }
    }
    /// Main-frame `on_load_end`: final URL and finish event.
    pub fn observe_load_end(&mut self, url: &str) {
        self.finish_navigation(Some(url));
    }
    /// Main-frame `on_load_error`. A real failure gets a `fail` event and closes the
    /// navigation; Chromium's later internal error page must not allocate another id.
    pub fn observe_load_failure(&mut self, url: &str, error: &str) {
        if self.error.is_some() && !self.navigation_requested && self.failed_navigation_id.is_some()
        {
            return;
        }
        if !self.navigation_active {
            let start_url = if url.is_empty() {
                self.url.clone()
            } else {
                url.to_string()
            };
            self.start_navigation(&start_url);
        }
        if !url.is_empty() && url != "about:blank" {
            self.url = url.to_string();
        }
        let title = self.optional_title();
        self.push_navigation_event(
            NavigationEventType::Fail,
            self.url.clone(),
            title,
            Some(error.to_string()),
        );
        self.failed_navigation_id = Some(self.navigation_id);
        self.navigation_active = false;
        self.navigation_requested = false;
        self.phase = Phase::Failed;
        self.error = Some(error.to_string());
    }
    /// Main-frame `on_before_browse(is_redirect=1)`. Redirects stay in the same navigation id.
    /// CEF calls this before `on_load_start`, so the list may be pending until the id exists.
    pub fn observe_redirect(&mut self, url: &str) {
        if url.is_empty() || url == "about:blank" {
            return;
        }
        let in_flight =
            self.navigation_active || self.navigation_requested || self.phase == Phase::Loading;
        if !in_flight {
            return;
        }
        let target = if self.navigation_active {
            &mut self.redirects
        } else {
            &mut self.pending_redirects
        };
        if target.last().is_some_and(|last| last == url) {
            return;
        }
        if target.len() >= MAX_REDIRECTS {
            target.remove(0);
        }
        target.push(url.to_string());
    }
    /// `on_loading_state_change`. Only updates history flags and phase: `on_load_start` is
    /// the single allocation point for document navigations, so this callback cannot create
    /// phantom ids when it arrives first.
    pub fn observe_loading_state(
        &mut self,
        loading: bool,
        can_go_back: bool,
        can_go_forward: bool,
    ) {
        self.can_go_back = can_go_back;
        self.can_go_forward = can_go_forward;
        if loading {
            if self.error.is_some() && !self.navigation_requested {
                // Chromium's internal error page: keep `failed` and the failed id.
                return;
            }
            if !self.navigation_active && self.phase != Phase::Loading {
                self.phase = Phase::Loading;
            }
        } else if self.navigation_active {
            self.finish_navigation(None);
        } else if self.phase == Phase::Loading {
            self.phase = if self.error.is_some() {
                Phase::Failed
            } else {
                Phase::Loaded
            };
        }
    }

    fn start_navigation(&mut self, url: &str) {
        self.navigation_id += 1;
        self.navigation_active = true;
        self.navigation_requested = false;
        self.commit_recorded = false;
        self.failed_navigation_id = None;
        self.redirects.clear();
        self.merge_pending_redirects();
        self.phase = Phase::Loading;
        self.error = None;
        self.cursor = None;
        self.pointer = None;
        if !url.is_empty() {
            self.url = url.to_string();
        }
        self.push_navigation_event(NavigationEventType::Start, self.url.clone(), None, None);
    }
    fn merge_pending_redirects(&mut self) {
        for url in std::mem::take(&mut self.pending_redirects) {
            if self.redirects.len() >= MAX_REDIRECTS {
                self.redirects.remove(0);
            }
            if !self.redirects.contains(&url) {
                self.redirects.push(url);
            }
        }
    }
    fn finish_navigation(&mut self, url: Option<&str>) {
        if !self.navigation_active {
            return;
        }
        if let Some(url) = url
            && !url.is_empty()
            && url != "about:blank"
        {
            self.url = url.to_string();
        }
        if self.failed_navigation_id == Some(self.navigation_id) {
            self.navigation_active = false;
            self.navigation_requested = false;
            return;
        }
        self.ensure_commit();
        let title = self.optional_title();
        self.push_navigation_event(NavigationEventType::Finish, self.url.clone(), title, None);
        self.navigation_active = false;
        self.navigation_requested = false;
        self.phase = if self.error.is_some() {
            Phase::Failed
        } else {
            Phase::Loaded
        };
    }
    fn ensure_commit(&mut self) {
        if !self.navigation_active || self.commit_recorded {
            return;
        }
        self.commit_recorded = true;
        self.push_navigation_event(NavigationEventType::Commit, self.url.clone(), None, None);
    }
    fn optional_title(&self) -> Option<String> {
        (!self.title.is_empty()).then(|| self.title.clone())
    }
    fn push_navigation_event(
        &mut self,
        event_type: NavigationEventType,
        url: String,
        title: Option<String>,
        error: Option<String>,
    ) {
        if self.navigation_events.len() >= MAX_NAVIGATION_EVENTS {
            self.navigation_events.remove(0);
        }
        self.navigation_events.push(NavigationEvent {
            at_ms: unix_time_ms(),
            navigation_id: self.navigation_id,
            event_type,
            url,
            title,
            error,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn s033_r1_state_seed_leaves_no_navigation_behind() {
        let mut space = SpaceState::new(Viewport::default());
        let before = space.navigation_facts();
        // `state load` seeds localStorage through an internal page, then about:blank.
        space.observe_navigation_start("http://tienda.test/__nautaz_state__");
        space.observe_address_change("http://tienda.test/__nautaz_state__");
        space.title = "about:blank".into();
        space.observe_load_end("http://tienda.test/__nautaz_state__");
        let seeded_id = space.navigation_id;
        assert!(seeded_id > 0);
        space.restore_navigation_facts(before);
        assert_eq!(space.url, "");
        assert_eq!(space.title, "");
        assert_eq!(space.phase, Phase::Created);
        assert!(space.navigation_events.is_empty());
        // Ids stay monotonic: the next navigation never reuses the seed's id.
        space.observe_navigation_start("http://tienda.test/account");
        assert_eq!(space.navigation_id, seeded_id + 1);
        assert_eq!(space.url, "http://tienda.test/account");
    }
}
