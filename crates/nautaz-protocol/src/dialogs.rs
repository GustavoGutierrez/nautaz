//! F36: JavaScript dialogs and popups as bounded, policy-driven page events.
//!
//! Pure model only: policies, decisions, pending dialog view and bounded timelines. The
//! CEF engine owns the callbacks; this module decides what they do.

use super::*;

use serde::Serialize;

/// What to do with a JavaScript dialog (alert/confirm/prompt/beforeunload).
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub enum DialogPolicy {
    /// Hold the dialog until a `dialog` command answers it or the timeout dismisses it.
    #[default]
    Manual,
    Accept,
    Dismiss,
}
impl DialogPolicy {
    pub fn parse(value: &str) -> Result<Self, CommandError> {
        match value {
            "manual" => Ok(Self::Manual),
            "accept" => Ok(Self::Accept),
            "dismiss" => Ok(Self::Dismiss),
            other => Err(CommandError::invalid_argument(format!(
                "dialogs must be manual, accept or dismiss, got {other:?}"
            ))),
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Manual => "manual",
            Self::Accept => "accept",
            Self::Dismiss => "dismiss",
        }
    }
}

/// What to do with `window.open` / `target=_blank`. The native popup window is always
/// cancelled; `window.opener` scripting is never preserved.
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub enum PopupPolicy {
    /// Open the URL in a new child space (subject to `MAX_SPACES`).
    #[default]
    Child,
    /// Navigate the opener space to the popup URL.
    SameSpace,
    /// Only record the event.
    Block,
}
impl PopupPolicy {
    pub fn parse(value: &str) -> Result<Self, CommandError> {
        match value {
            "child" => Ok(Self::Child),
            "sameSpace" => Ok(Self::SameSpace),
            "block" => Ok(Self::Block),
            other => Err(CommandError::invalid_argument(format!(
                "popups must be child, sameSpace or block, got {other:?}"
            ))),
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Child => "child",
            Self::SameSpace => "sameSpace",
            Self::Block => "block",
        }
    }
}

/// Per-space F36 policies, visible in `status.policies`.
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PagePolicies {
    pub dialogs: DialogPolicy,
    pub dialog_timeout_ms: u64,
    pub popups: PopupPolicy,
    /// F35: page downloads (`deny` by default) and their byte limits.
    pub downloads: DownloadPolicy,
    pub download_max_bytes: u64,
    pub download_quota_bytes: u64,
    /// Spec 026: network interception (`route`), `deny` by default.
    pub routes: RoutePolicy,
    /// Spec 027: restricted `evaluate`, `deny` by default (also needs the process switch).
    pub evaluate: EvaluatePolicy,
    /// Spec 027: `state save/load`, `allow` by default (lease-gated).
    pub state: StatePolicy,
    /// Spec 051 (H04): `heap snapshot`, `deny` by default (a snapshot holds every string
    /// of the page); lease-gated, never settable over MCP.
    pub heap: HeapPolicy,
    /// Spec 052 (C10): `login`/`fill {credential}`, `deny` by default; lease-gated, never
    /// settable over MCP.
    pub credentials: CredentialsPolicy,
}
impl Default for PagePolicies {
    fn default() -> Self {
        Self {
            dialogs: DialogPolicy::Manual,
            dialog_timeout_ms: DEFAULT_DIALOG_TIMEOUT_MS,
            popups: PopupPolicy::Child,
            downloads: DownloadPolicy::Deny,
            download_max_bytes: DEFAULT_DOWNLOAD_MAX_BYTES,
            download_quota_bytes: DEFAULT_DOWNLOAD_QUOTA_BYTES,
            routes: RoutePolicy::Deny,
            evaluate: EvaluatePolicy::Deny,
            state: StatePolicy::Allow,
            heap: HeapPolicy::Deny,
            credentials: CredentialsPolicy::Deny,
        }
    }
}

/// Validate a `policy` command patch. At least one field is required.
pub fn validate_policy_patch(
    dialogs: Option<&str>,
    dialog_timeout_ms: Option<u64>,
    popups: Option<&str>,
    downloads: Option<&str>,
    download_max_bytes: Option<u64>,
    download_quota_bytes: Option<u64>,
) -> Result<(), CommandError> {
    if dialogs.is_none()
        && dialog_timeout_ms.is_none()
        && popups.is_none()
        && downloads.is_none()
        && download_max_bytes.is_none()
        && download_quota_bytes.is_none()
    {
        return Err(CommandError::invalid_argument(
            "policy requires dialogs, dialogTimeoutMs, popups, downloads, downloadMaxBytes or downloadQuotaBytes",
        ));
    }
    validate_download_limits(downloads, download_max_bytes, download_quota_bytes)?;
    if let Some(dialogs) = dialogs {
        DialogPolicy::parse(dialogs)?;
    }
    if let Some(timeout) = dialog_timeout_ms
        && !(1..=MAX_DIALOG_TIMEOUT_MS).contains(&timeout)
    {
        return Err(CommandError::invalid_argument(format!(
            "dialogTimeoutMs must be 1..={MAX_DIALOG_TIMEOUT_MS}"
        )));
    }
    if let Some(popups) = popups {
        PopupPolicy::parse(popups)?;
    }
    Ok(())
}

/// Validate a `dialog` answer. `promptText` is only meaningful when accepting.
pub fn validate_dialog_answer(
    action: &str,
    prompt_text: Option<&str>,
) -> Result<bool, CommandError> {
    let accept = match action {
        "accept" => true,
        "dismiss" => false,
        other => {
            return Err(CommandError::invalid_argument(format!(
                "dialog action must be accept or dismiss, got {other:?}"
            )));
        }
    };
    if let Some(text) = prompt_text {
        if !accept {
            return Err(CommandError::invalid_argument(
                "promptText is only valid with action accept",
            ));
        }
        if text.len() > MAX_TEXT_BYTES {
            return Err(CommandError::invalid_argument(format!(
                "promptText exceeds {MAX_TEXT_BYTES} bytes"
            )));
        }
    }
    Ok(accept)
}

/// Immediate decision for a dialog under a policy. `None` = hold for the agent.
pub fn decide_dialog(policy: DialogPolicy) -> Option<bool> {
    match policy {
        DialogPolicy::Manual => None,
        DialogPolicy::Accept => Some(true),
        DialogPolicy::Dismiss => Some(false),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PopupDecision {
    Child,
    SameSpace,
    Blocked(String),
}

/// Decide a popup request. `live_spaces` counts live + closing spaces, exactly as the
/// `space.create` limit does.
pub fn decide_popup(
    policy: PopupPolicy,
    url: &str,
    live_spaces: usize,
    max_spaces: usize,
) -> PopupDecision {
    if policy == PopupPolicy::Block {
        return PopupDecision::Blocked("POLICY_BLOCK".into());
    }
    if url.is_empty() || url == "about:blank" {
        return PopupDecision::Blocked("BLANK_POPUP".into());
    }
    if validate_navigation_url(url).is_err() {
        return PopupDecision::Blocked("UNSUPPORTED_URL".into());
    }
    match policy {
        PopupPolicy::SameSpace => PopupDecision::SameSpace,
        PopupPolicy::Child if live_spaces >= max_spaces => {
            PopupDecision::Blocked("SPACE_LIMIT".into())
        }
        _ => PopupDecision::Child,
    }
}

/// Truncate untrusted page text to `MAX_DIALOG_MESSAGE_BYTES` on a char boundary.
pub fn bounded_dialog_text(text: &str) -> String {
    if text.len() <= MAX_DIALOG_MESSAGE_BYTES {
        return text.to_string();
    }
    let mut end = MAX_DIALOG_MESSAGE_BYTES;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_string()
}

/// The dialog currently blocking the page, if any (`status.dialog`).
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PendingDialog {
    #[serde(rename = "type")]
    pub kind: String,
    pub message: String,
    pub default_prompt: Option<String>,
    pub url: String,
    pub opened_at: u64,
    pub timeout_at: u64,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DialogEvent {
    pub timestamp_ms: u64,
    /// `dialog.opened` or `dialog.closed`.
    pub event: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub message: String,
    pub url: String,
    pub policy: String,
    /// Closed only: `accepted`, `dismissed`, `timeout` or `reset`.
    pub outcome: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PopupEvent {
    pub timestamp_ms: u64,
    pub url: String,
    pub disposition: String,
    pub target_name: Option<String>,
    pub user_gesture: bool,
    pub policy: String,
    /// `child`, `sameSpace` or `blocked`.
    pub result: String,
    pub child_space: Option<String>,
    pub reason: Option<String>,
}

/// Newest-last bounded event list with a dropped counter.
#[derive(Debug, Clone)]
pub struct EventTimeline<T> {
    events: Vec<T>,
    dropped: u64,
}
impl<T> Default for EventTimeline<T> {
    fn default() -> Self {
        Self {
            events: Vec::new(),
            dropped: 0,
        }
    }
}
impl<T: Clone> EventTimeline<T> {
    pub fn events(&self) -> &[T] {
        &self.events
    }
    pub fn dropped(&self) -> u64 {
        self.dropped
    }
    pub fn push(&mut self, event: T) {
        if self.events.len() >= MAX_PAGE_EVENTS {
            self.events.remove(0);
            self.dropped += 1;
        }
        self.events.push(event);
    }
}
